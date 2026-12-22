#[cfg(not(windows))]
compile_error!("Featherload runs on Windows for now. Linux and macOS support is a listed first issue.");

mod crowd;
mod git_bash;
mod hook;
mod rules;
mod setup;
mod store;
mod sys;
mod watch;

use std::io::{Read, Write};
use store::Store;

const HELP: &str = "featherload - shows coding agents what their commands cost, so they fix the waste

  featherload on        add the hook to Claude Code, Codex and Antigravity (those that are installed)
  featherload off       take the hooks out and stop the watcher
  featherload status    what agent-started work costs right now (--here: only the chat that runs it)
  featherload rules     list the rules and check your own ones

It never stops, delays or changes a command.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let store = Store::open();
    let code = match args.first().map(String::as_str) {
        Some("hook") => {
            if let Some(agent) = args.get(1).and_then(|a| hook::Agent::parse(a)) {
                let mut input = String::new();
                let _ = std::io::stdin().take(8 << 20).read_to_string(&mut input);
                if let Some(out) = hook::run(agent, &store, &input) {
                    let _ = std::io::stdout().write_all(out.as_bytes());
                }
            }
            0
        }
        Some("watch") => {
            watch::run(&store);
            0
        }
        Some("on") => switch(&store, true),
        Some("off") => switch(&store, false),
        Some("status") => {
            status(&store, args.iter().any(|a| a == "--here"));
            0
        }
        Some("rules") => list_rules(&store),
        Some("--version") => {
            println!("featherload {}", env!("CARGO_PKG_VERSION"));
            0
        }
        _ => {
            println!("{HELP}");
            0
        }
    };
    std::process::exit(code);
}

fn switch(store: &Store, on: bool) -> i32 {
    let home = std::path::PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default());
    let exe = std::env::current_exe()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if let Err(e) = store.set_off(!on) {
        eprintln!("cannot write {}: {e}", store.root.display());
        return 1;
    }
    let targets = setup::targets(&home);
    if targets.is_empty() {
        println!("No Claude Code, Codex or Antigravity settings folder found.");
    }
    let mut failed = 0;
    for t in &targets {
        match setup::apply(t, on.then_some(exe.as_str())) {
            Ok(changed) => {
                let word = match (on, changed) {
                    (true, true) => "on",
                    (true, false) => "already on",
                    (false, true) => "off",
                    (false, false) => "was not on",
                };
                println!("{:<12} {word:<11} {}", t.agent, t.file.display());
            }
            Err(e) => {
                failed = 1;
                eprintln!("{:<12} not changed: {e}", t.agent);
            }
        }
    }
    if on {
        println!("New chats pick this up. Codex asks once whether it may run the hook.");
    }
    failed
}

fn list_rules(store: &Store) -> i32 {
    let (rules, errors) = rules::load(&store.rules_dir());
    for r in &rules {
        println!("{:<28} {}", r.id, r.title);
    }
    println!("\nYour own rules go in {}", store.rules_dir().display());
    for e in &errors {
        eprintln!("not loaded: {e}");
    }
    i32::from(!errors.is_empty())
}

fn status(store: &Store, here: bool) {
    let mine: Vec<String> = watch::CHAT_VARS
        .iter()
        .filter_map(|(v, _)| std::env::var(v).ok())
        .collect();
    let wanted = |chats: &[(String, String)]| !here || chats.iter().any(|(_, id)| mine.contains(id));
    let (rules, _) = rules::load(&store.rules_dir());
    let mut w = watch::Watcher::default();
    let mut found = w.look(&rules);
    let before = w.all.clone();
    println!("Measuring for 3 seconds...");
    std::thread::sleep(std::time::Duration::from_secs(3));
    found.extend(w.look(&rules));
    found.retain(|f| wanted(&f.chats));
    let secs = w.seconds;

    let mut busy: Vec<(f64, &sys::Proc)> = w
        .all
        .values()
        .map(|p| {
            let old = before
                .get(&p.pid)
                .filter(|o| o.created == p.created)
                .map_or(0, |o| o.cpu);
            (p.cpu.saturating_sub(old) as f64 / 1e7 / secs, p)
        })
        .collect();
    let total: f64 = busy.iter().map(|b| b.0).sum();
    busy.sort_by(|a, b| b.0.total_cmp(&a.0));
    let threads = std::thread::available_parallelism().map_or(0, |n| n.get());

    println!("\n{total:.1} of {threads} threads busy. Largest started by coding agents:\n");
    println!(
        "{:>8} {:>10}  {:<12} {:<28} script",
        "threads", "CPU-sec", "agent", "program"
    );
    let mut shown = 0;
    for (t, p) in busy.iter().take(if here { usize::MAX } else { 60 }) {
        if shown == 10 || *t < 0.05 {
            break;
        }
        let chats = watch::chats(p, &w.all);
        let Some((agent, _)) = chats.first().filter(|_| wanted(&chats)) else {
            continue;
        };
        // Browsers and the like say little themselves, so name the script that started them.
        let script = |c: Option<String>| c.and_then(|c| watch::short(&c).split_once(' ').map(|x| x.1.to_string()));
        let what = script(sys::command_line(p.pid))
            .or_else(|| watch::launcher(p, &w.all).map(|c| format!("from {}", watch::short(&c))))
            .unwrap_or_default();
        println!("{t:>8.1} {:>10.0}  {agent:<12} {:<28} {what}", p.cpu_seconds(), p.name);
        shown += 1;
    }
    let workers = crowd::Crowds::default().count(&w.all);
    if !here && !workers.is_empty() {
        let n: usize = workers.values().sum();
        println!(
            "\nNode test workers: {n} in {} runs, largest {}.",
            workers.len(),
            workers.values().max().unwrap_or(&0)
        );
    }
    println!("\nKnown waste:");
    if found.is_empty() {
        println!("  none");
    }
    for f in &found {
        println!(
            "  {}: {} ({:.0} CPU-seconds)",
            rules[f.rule].title,
            f.what,
            f.proc.cpu_seconds()
        );
    }
    let running = store.watcher_lock().is_none();
    let notes = std::fs::read_to_string(store.log_file()).map_or(0, |s| s.lines().count());
    println!(
        "\nWatcher {}. Findings logged: {notes}.",
        if running { "running" } else { "not running" }
    );
}
