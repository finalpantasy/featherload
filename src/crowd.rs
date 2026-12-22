//! Counts Node test workers per test run and across the PC. `node --test` starts one worker per processor
//! thread unless told otherwise, so a few agents testing at once can start a hundred. No single worker is
//! expensive, so the ordinary rules never see them.

use crate::sys::{self, Proc};
use std::collections::HashMap;
use std::hash::Hash;

/// A pid and when it started. The pid alone is reused.
pub type Id = (u32, u64);

/// Workers on the whole PC before anyone is told. They must come from at least two runs.
const MANY_ON_PC: usize = 16;
/// Workers in the run that is told.
const MANY_IN_RUN: usize = 8;

/// Node options that take their value as the next word.
const WITH_VALUE: [&str; 16] = [
    "-r",
    "--require",
    "--import",
    "--loader",
    "--experimental-loader",
    "-C",
    "--conditions",
    "--env-file",
    "--env-file-if-exists",
    "--test-concurrency",
    "--test-name-pattern",
    "--test-skip-pattern",
    "--test-reporter",
    "--test-reporter-destination",
    "--test-shard",
    "--test-timeout",
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Run,
    Worker,
    Other,
}

/// Tells a test run and its workers from every other use of Node.
fn kind(command: &str) -> Kind {
    let mut words = words(command).into_iter().skip(1);
    let (mut test, mut watch, mut child) = (false, false, false);
    while let Some(w) = words.next() {
        if !w.starts_with('-') || w == "--" {
            break;
        }
        match w.as_str() {
            "--test" => test = true,
            "--watch" => watch = true,
            // Node hands these to the workers it starts. A person may type them too, but only next to --test.
            _ if w.starts_with("--test-isolation=") || w.starts_with("--test-concurrency=") => child = true,
            _ if WITH_VALUE.contains(&w.as_str()) => {
                words.next();
            }
            _ => {}
        }
    }
    match (test, watch, child) {
        (true, false, _) => Kind::Run,
        (false, _, true) => Kind::Worker,
        _ => Kind::Other,
    }
}

/// Splits a Windows command line. Good enough for finding options.
fn words(command: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted, mut any) = (vec![], String::new(), false, false);
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'"') => word.extend(chars.next()),
            '"' => (quoted, any) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if any || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => word.push(c),
        }
    }
    if any || !word.is_empty() {
        out.push(word);
    }
    out
}

/// Which runs to tell. A run counts only when it and the PC are over the limit in two looks in a row.
pub struct Limit<K> {
    before: HashMap<K, usize>,
    pub on_pc: usize,
}

impl<K: Copy + Eq + Hash> Limit<K> {
    pub fn new(on_pc: usize) -> Self {
        Limit {
            before: HashMap::new(),
            on_pc,
        }
    }

    pub fn over(&mut self, now: &HashMap<K, usize>) -> Vec<K> {
        let busy = |m: &HashMap<K, usize>| m.len() >= 2 && m.values().sum::<usize>() >= self.on_pc;
        let mut over = vec![];
        if busy(now) && busy(&self.before) {
            let was = |k| self.before.get(k).is_some_and(|n| *n >= MANY_IN_RUN);
            over.extend(
                now.iter()
                    .filter(|(k, n)| **n >= MANY_IN_RUN && was(k))
                    .map(|(k, _)| *k),
            );
        }
        self.before = now.clone();
        over
    }
}

pub struct Crowds {
    kinds: HashMap<Id, Kind>,
    /// Worker to run. Kept after the run itself has ended, because its workers can outlive it.
    run_of: HashMap<Id, Id>,
    limit: Limit<Id>,
}

impl Default for Crowds {
    fn default() -> Self {
        Crowds {
            kinds: HashMap::new(),
            run_of: HashMap::new(),
            limit: Limit::new(MANY_ON_PC),
        }
    }
}

impl Crowds {
    /// Live workers per run.
    pub fn count(&mut self, all: &HashMap<u32, Proc>) -> HashMap<Id, usize> {
        self.count_with(all, sys::command_line)
    }

    fn count_with(&mut self, all: &HashMap<u32, Proc>, command: impl Fn(u32) -> Option<String>) -> HashMap<Id, usize> {
        let lives = |id: &Id| all.get(&id.0).is_some_and(|p| p.created == id.1);
        self.kinds.retain(|id, _| lives(id));
        self.run_of.retain(|id, _| lives(id));
        let mut fresh = vec![];
        for p in all.values().filter(|p| p.name.eq_ignore_ascii_case("node.exe")) {
            let id = (p.pid, p.created);
            if self.kinds.contains_key(&id) {
                continue;
            }
            // A process that is just starting may not show its command line yet. It gets another look.
            if let Some(c) = command(p.pid) {
                self.kinds.insert(id, kind(&c));
                fresh.push(p);
            }
        }
        for p in fresh {
            let id = (p.pid, p.created);
            let run = crate::watch::parent(p, all).map(|q| (q.pid, q.created));
            if let Some(run) = run.filter(|r| self.kinds[&id] == Kind::Worker && self.kinds.get(r) == Some(&Kind::Run))
            {
                self.run_of.insert(id, run);
            }
        }
        let mut counts = HashMap::new();
        for run in self.run_of.values() {
            *counts.entry(*run).or_insert(0) += 1;
        }
        counts
    }

    pub fn over(&mut self, counts: &HashMap<Id, usize>) -> Vec<Id> {
        self.limit.over(counts)
    }

    /// A live process of this run: the run itself, or a worker when it has ended.
    pub fn someone<'a>(&self, run: Id, all: &'a HashMap<u32, Proc>) -> Option<&'a Proc> {
        let lives = |id: Id| all.get(&id.0).filter(|p| p.created == id.1);
        lives(run).or_else(|| {
            self.run_of
                .iter()
                .filter(|(_, r)| **r == run)
                .find_map(|(w, _)| lives(*w))
        })
    }
}

pub fn note(in_run: usize, on_pc: usize, runs: usize) -> String {
    format!(
        "[featherload] A `node --test` run in this chat has {in_run} test workers. This PC has {on_pc} in {runs} runs. \
         Node starts one per processor thread by default. For the next run, test only what your change affects, or add \
         --test-concurrency=4 right after --test. Keep the full suite for the final check."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORKER: &str = "node.exe --stack-trace-limit=10 --test-isolation=process --test-concurrency=0 --watch-kill-signal=SIGTERM a.test.mjs";

    #[test]
    fn tells_runs_and_workers_from_other_node() {
        for (command, want) in [
            (r#""C:\Program Files\nodejs\node.exe" --test a.test.mjs"#, Kind::Run),
            ("node --import tsx --test --test-concurrency=4 a.test.ts", Kind::Run),
            (r#"node --test-name-pattern "a --watch b" --test a.mjs"#, Kind::Run),
            (WORKER, Kind::Worker),
            ("node --test --watch a.test.mjs", Kind::Other),
            ("node server.mjs --test", Kind::Other),
            ("node -- --test", Kind::Other),
            ("node --test-reporter=tap tool.mjs", Kind::Other),
            ("node", Kind::Other),
        ] {
            assert_eq!(kind(command), want, "{command}");
        }
    }

    fn node(pid: u32, parent: u32, created: u64) -> Proc {
        Proc {
            pid,
            parent,
            created,
            name: "node.exe".into(),
            ..Default::default()
        }
    }

    #[test]
    fn workers_stay_with_their_run() {
        let command = |pid: u32| {
            Some(if pid < 10 {
                "node --test".into()
            } else {
                WORKER.to_string()
            })
        };
        let table = |v: Vec<Proc>| v.into_iter().map(|p| (p.pid, p)).collect::<HashMap<_, _>>();
        let mut c = Crowds::default();
        // Worker 12 names a parent that is younger than itself, so that number was reused.
        let all = table(vec![
            node(1, 0, 5),
            node(2, 0, 50),
            node(10, 1, 6),
            node(11, 1, 7),
            node(12, 2, 8),
        ]);
        assert_eq!(c.count_with(&all, command), HashMap::from([((1, 5), 2)]));
        // The run ends and a stranger gets its number. The workers are still counted under the old run.
        let all = table(vec![node(1, 0, 99), node(10, 1, 6), node(11, 1, 7)]);
        assert_eq!(c.count_with(&all, command), HashMap::from([((1, 5), 2)]));
        assert!([10, 11].contains(&c.someone((1, 5), &all).unwrap().pid));
        assert!(c.count_with(&table(vec![node(1, 0, 99)]), command).is_empty());
    }

    #[test]
    fn speaks_only_when_two_looks_in_a_row_are_over() {
        let mut l = Limit::new(16);
        let look = |v: &[(char, usize)]| v.iter().copied().collect::<HashMap<_, _>>();
        assert!(l.over(&look(&[('a', 12), ('b', 4)])).is_empty(), "first look");
        assert_eq!(l.over(&look(&[('a', 12), ('b', 4)])), ['a']);
        assert!(l.over(&look(&[('a', 40)])).is_empty(), "one run alone");
        assert!(
            l.over(&look(&[('a', 12), ('b', 9)])).is_empty(),
            "the look before was one run"
        );
        assert!(l.over(&look(&[('a', 7), ('b', 9)])).contains(&'b'));
        assert!(l.over(&look(&[('a', 7), ('b', 8)])).is_empty(), "15 on the PC");
    }
}
