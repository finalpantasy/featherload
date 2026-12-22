//! Looks at all processes every two seconds, tests them against the rules, and leaves a note for the
//! chat that started a wasteful one.

use crate::crowd::{self, Crowds};
use crate::rules::{self, Rule};
use crate::store::{unix_now, Note, Store};
use crate::sys::{self, Proc};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Variables the agents set in every command they start, holding the chat id.
pub const CHAT_VARS: [(&str, &str); 4] = [
    ("CLAUDE_CODE_SESSION_ID", "claude"),
    ("CODEX_SESSION_ID", "codex"),
    // Older Codex versions only set this one. In a main chat both hold the same id.
    ("CODEX_THREAD_ID", "codex"),
    ("ANTIGRAVITY_CONVERSATION_ID", "antigravity"),
];
const SCRIPTS: [&str; 14] = [
    "js", "mjs", "cjs", "ts", "mts", "tsx", "py", "ps1", "sh", "rb", "pl", "lua", "bat", "cmd",
];
const EVERY: Duration = Duration::from_secs(2);
const QUIET_EXIT_SECONDS: f64 = 1800.0;
const SAY_AGAIN: Duration = Duration::from_secs(1800);

pub struct Finding {
    pub rule: usize,
    pub proc: Proc,
    pub threads: f64,
    /// (agent, chat id). More than one when an agent was started by another agent.
    pub chats: Vec<(String, String)>,
    pub what: String,
}

#[derive(Default)]
pub struct Watcher {
    buf: Vec<u64>,
    last: HashMap<u32, (u64, u64)>,
    at: Option<Instant>,
    /// Time between the last two looks.
    pub seconds: f64,
    /// Processes already reported. The first rule that fits is the only one that speaks.
    reported: HashSet<(u32, u64)>,
    /// Process and rule pairs whose command line did not fit, so each command line is read once per rule.
    ruled_out: HashSet<(u32, u64, String)>,
    /// The latest look, for `status`.
    pub all: HashMap<u32, Proc>,
}

impl Watcher {
    pub fn look(&mut self, rules: &[Rule]) -> Vec<Finding> {
        let all = sys::snapshot(&mut self.buf);
        let secs = self.at.map_or(0.0, |t| t.elapsed().as_secs_f64());
        self.at = Some(Instant::now());
        self.seconds = secs;
        let now = sys::now();
        let mut found = vec![];
        for p in all.values() {
            let before = self
                .last
                .get(&p.pid)
                .filter(|(c, _)| *c == p.created)
                .map(|(_, cpu)| *cpu);
            let threads = match before {
                Some(cpu) if secs > 0.0 => p.cpu.saturating_sub(cpu) as f64 / 1e7 / secs,
                _ => 0.0,
            };
            if self.reported.contains(&(p.pid, p.created)) {
                continue;
            }
            for (i, r) in rules.iter().enumerate() {
                if !r.numbers_match(p, threads, now) {
                    continue;
                }
                let key = (p.pid, p.created, r.id.clone());
                if self.ruled_out.contains(&key) {
                    continue;
                }
                let Some(command) = sys::command_line(p.pid).filter(|c| r.args_match(c)) else {
                    self.ruled_out.insert(key);
                    continue;
                };
                let what = if r.show_launcher {
                    launcher(p, &all).unwrap_or(command)
                } else {
                    command
                };
                found.push(Finding {
                    rule: i,
                    proc: p.clone(),
                    threads,
                    chats: chats(p, &all),
                    what: short(&what),
                });
                self.reported.insert((p.pid, p.created));
                break;
            }
        }
        self.last = all.values().map(|p| (p.pid, (p.created, p.cpu))).collect();
        let lives = |pid: &u32, created: &u64| all.get(pid).is_some_and(|p| p.created == *created);
        self.reported.retain(|(pid, created)| lives(pid, created));
        self.ruled_out.retain(|(pid, created, _)| lives(pid, created));
        self.all = all;
        found
    }
}

/// The parent, unless its number was reused by a younger process.
pub fn parent<'a>(p: &Proc, all: &'a HashMap<u32, Proc>) -> Option<&'a Proc> {
    all.get(&p.parent).filter(|q| q.created <= p.created && q.pid != p.pid)
}

pub fn launcher(p: &Proc, all: &HashMap<u32, Proc>) -> Option<String> {
    let mut at = p;
    for _ in 0..8 {
        at = parent(at, all)?;
        if !at.name.eq_ignore_ascii_case(&p.name) {
            return sys::command_line(at.pid);
        }
    }
    None
}

/// Which chats a process belongs to. Children inherit the variable, so this works even when the
/// shell that started them is gone.
pub fn chats(p: &Proc, all: &HashMap<u32, Proc>) -> Vec<(String, String)> {
    let names = CHAT_VARS.map(|(v, _)| v);
    let mut at = Some(p);
    for _ in 0..8 {
        let Some(q) = at else { break };
        let mut vars = sys::env_vars(q.pid, &names);
        if vars.is_empty() && q.pid == p.pid {
            if let Some(c) = sys::command_line(q.pid) {
                vars = crate::git_bash::env_vars(q.pid, &c, &names);
            }
        }
        let mut hit: Vec<_> = CHAT_VARS
            .iter()
            .filter_map(|(v, agent)| {
                vars.get(*v)
                    .filter(|id| !id.is_empty())
                    .map(|id| (agent.to_string(), id.clone()))
            })
            .collect();
        // One note per agent: the first variable in the list wins.
        hit.dedup_by(|b, a| a.0 == b.0);
        if !hit.is_empty() {
            return hit;
        }
        at = parent(q, all);
    }
    vec![]
}

/// Program name plus the script it runs, and nothing else. Arguments can hold passwords, and no list of
/// secret-looking words catches them all.
pub fn short(command: &str) -> String {
    let c = command.trim();
    let (exe, rest) = match c.strip_prefix('"') {
        Some(q) => q.split_once('"').unwrap_or((q, "")),
        None => c.split_once(' ').unwrap_or((c, "")),
    };
    let exe = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    let script = rest.split_whitespace().map(|w| w.trim_matches('"')).find(|w| {
        let plain = w.chars().all(|c| c.is_alphanumeric() || "._-/\\:".contains(c)) && !w.contains("://");
        let kind = w.rsplit('.').next().unwrap_or("").to_lowercase();
        plain && w.len() <= 120 && SCRIPTS.contains(&kind.as_str())
    });
    let safe: String = exe.chars().filter(|c| !c.is_control() && *c != '`').take(60).collect();
    // The folders above can hold a person's or a client's name. The last one is enough to find the script.
    let tail = |s: &str| {
        let parts: Vec<&str> = s.split(['/', '\\']).collect();
        let last = parts.len().saturating_sub(1);
        // A script right in the home folder: the folder above it is the user name.
        let home = last >= 2 && parts[last - 2].eq_ignore_ascii_case("users");
        parts[if home { last } else { last.saturating_sub(1) }..].join("/")
    };
    script.map_or(safe.clone(), |s| format!("{safe} {}", tail(s)))
}

pub fn note(rule: &Rule, f: &Finding) -> String {
    let mut cost = format!("{:.0} CPU-seconds so far", f.proc.cpu_seconds());
    if f.threads >= 0.5 {
        cost += &format!(", about {:.1} processor threads right now", f.threads);
    }
    if f.proc.read_bytes >= 5_000_000_000 {
        cost += &format!(", {:.0} GB read", f.proc.read_bytes as f64 / 1e9);
    }
    format!(
        "[featherload] {} in this chat: `{}` ({}): {}. {}",
        rule.title, f.what, f.proc.name, cost, rule.advice
    )
}

pub fn run(store: &Store) {
    let Some(_lock) = store.watcher_lock() else { return };
    let (mut rules, _) = rules::load(&store.rules_dir());
    let mut w = Watcher::default();
    let mut crowds = Crowds::default();
    let mut said: HashMap<String, Instant> = HashMap::new();
    let mut tidied = Instant::now();
    store.drop_old_notes();
    while !store.is_off() && store.seconds_since_beat() < QUIET_EXIT_SECONDS {
        if tidied.elapsed() > Duration::from_secs(60) {
            tidied = Instant::now();
            rules = rules::load(&store.rules_dir()).0;
            said.retain(|_, t| t.elapsed() < SAY_AGAIN);
            store.drop_old_notes();
        }
        for f in w.look(&rules) {
            let r = &rules[f.rule];
            let mut told = 0;
            for (_, chat) in &f.chats {
                let key = format!("{}\n{chat}\n{}", r.id, f.what);
                if said.get(&key).is_some_and(|t| t.elapsed() < SAY_AGAIN) {
                    continue;
                }
                let n = Note {
                    time: unix_now(),
                    pid: f.proc.pid,
                    created: f.proc.created,
                    text: note(r, &f),
                };
                if store.add_note(chat, &n).unwrap_or(false) {
                    said.insert(key, Instant::now());
                    told += 1;
                }
            }
            store.log(&serde_json::json!({
                "time": unix_now(),
                "rule": r.id, "program": f.proc.name, "cpu_seconds": f.proc.cpu_seconds().round(),
                "threads": (f.threads * 10.0).round() / 10.0,
                "agents": f.chats.iter().map(|(a, _)| a).collect::<Vec<_>>(), "notes": told,
            }));
        }
        if store.tries_test_crowds() {
            tell_crowds(store, &mut crowds, &w.all, &mut said);
        }
        std::thread::sleep(EVERY);
    }
}

fn tell_crowds(store: &Store, crowds: &mut Crowds, all: &HashMap<u32, Proc>, said: &mut HashMap<String, Instant>) {
    let counts = crowds.count(all);
    let on_pc = counts.values().sum();
    for run in crowds.over(&counts) {
        let Some(p) = crowds.someone(run, all) else { continue };
        let mut told = 0;
        let chats = chats(p, all);
        for (_, chat) in &chats {
            let key = format!("test-crowds\n{chat}");
            if said.get(&key).is_some_and(|t| t.elapsed() < SAY_AGAIN) {
                continue;
            }
            let n = Note {
                time: unix_now(),
                pid: p.pid,
                created: p.created,
                text: crowd::note(counts[&run], on_pc, counts.len()),
            };
            if store.add_note(chat, &n).unwrap_or(false) {
                said.insert(key, Instant::now());
                told += 1;
            }
        }
        if told > 0 {
            store.log(&serde_json::json!({
                "time": unix_now(), "rule": "test-crowds", "workers": counts[&run], "workers_on_pc": on_pc,
                "agents": chats.iter().map(|(a, _)| a).collect::<Vec<_>>(), "notes": told,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_keeps_the_script_and_drops_everything_else() {
        assert_eq!(
            short(r#""C:\Program Files\nodejs\node.exe" test/play.mjs first"#),
            "node.exe test/play.mjs"
        );
        for secret in [
            "curl.exe -u bob:hunter2 https://u:hunter2@host/a.js?key=hunter2",
            "tool.exe --token hunter2 --x=hunter2.js",
            "a.exe \"two hunter2 words\" sk-ant-hunter2",
        ] {
            assert!(!short(secret).contains("hunter2"), "{}", short(secret));
        }
        assert_eq!(short("node.exe a`b.js"), "node.exe");
        assert_eq!(short(r"node.exe C:\Users\bob\play.mjs"), "node.exe play.mjs");
        assert_eq!(
            short(r"node.exe C:\Users\bob\client\test\play.mjs"),
            "node.exe test/play.mjs"
        );
    }

    #[test]
    fn a_reused_parent_number_is_not_a_parent() {
        let child = Proc {
            pid: 5,
            parent: 9,
            created: 100,
            ..Default::default()
        };
        let mut all = HashMap::new();
        all.insert(
            9,
            Proc {
                pid: 9,
                created: 200,
                ..Default::default()
            },
        );
        assert!(parent(&child, &all).is_none());
        all.insert(
            9,
            Proc {
                pid: 9,
                created: 50,
                ..Default::default()
            },
        );
        assert!(parent(&child, &all).is_some());
    }
}
