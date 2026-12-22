//! Runs the real program: hook starts the watcher, the watcher finds a process by its chat id,
//! and the next hook call hands the note to that chat only.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let p = std::env::temp_dir().join(format!("featherload-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(p.join("rules")).unwrap();
        Home(p)
    }
    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_featherload"));
        c.args(args)
            .env("FEATHERLOAD_HOME", self.0.join("state"))
            .env("USERPROFILE", &self.0)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME");
        c
    }
    fn hook(&self, agent: &str, input: &str) -> String {
        let mut c = self
            .cmd(&["hook", agent])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        // Returns only when every copy of the output pipe is closed, so it also proves the
        // watcher did not inherit it.
        String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap()
    }
    fn watcher_running(&self) -> bool {
        let lock = self.0.join("state").join("watcher.lock");
        lock.exists() && std::fs::OpenOptions::new().write(true).open(lock).is_err()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.cmd(&["off"]).stdout(Stdio::null()).status();
        wait(|| !self.watcher_running(), 10);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait(mut f: impl FnMut() -> bool, seconds: u64) -> bool {
    let end = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    f()
}

fn ping(var: &str, id: &str) -> Child {
    let mut c = Command::new("ping");
    c.args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null());
    for v in [
        "CLAUDE_CODE_SESSION_ID",
        "CODEX_SESSION_ID",
        "CODEX_THREAD_ID",
        "ANTIGRAVITY_CONVERSATION_ID",
    ] {
        c.env_remove(v);
    }
    c.env(var, id).spawn().unwrap()
}

fn write_rule(home: &Path) {
    let dir = home.join("state").join("rules");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("test-ping.toml"),
        "title='Long ping'\nprograms=['ping.exe']\nargs_all=['127.0.0.1']\nmin_minutes=0.02\nadvice='Stop it.'",
    )
    .unwrap();
}

#[test]
fn each_agent_gets_its_own_note_once() {
    let home = Home::new("notes");
    write_rule(&home.0);
    let mut pings = [
        ping("CLAUDE_CODE_SESSION_ID", "chat-a"),
        ping("CODEX_THREAD_ID", "chat-b"),
        ping("ANTIGRAVITY_CONVERSATION_ID", "chat-c"),
    ];
    let a = r#"{"session_id":"chat-a","hook_event_name":"PostToolUse"}"#;
    let started = Instant::now();
    assert_eq!(home.hook("claude", a), "");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the hook must not wait for the watcher"
    );
    let notes = home.0.join("state").join("notes");
    let ready = wait(
        || {
            ["chat-a", "chat-b", "chat-c"]
                .iter()
                .all(|c| notes.join(format!("{c}.txt")).exists())
        },
        30,
    );
    assert!(ready, "no note written");

    let out: serde_json::Value = serde_json::from_str(&home.hook("claude", a)).unwrap();
    let text = out["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
    assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    assert!(text.contains("Long ping") && text.contains("Stop it."), "{text}");
    assert!(!text.contains("127.0.0.1"), "arguments must not reach the note: {text}");
    // Only this chat's own process, not the two others that look the same.
    assert!(text.contains(&format!("process {};", pings[0].id())), "{text}");
    assert_eq!(text.matches("[featherload]").count(), 1, "{text}");
    assert_eq!(home.hook("claude", a), "", "a note is delivered once");

    let out: serde_json::Value = serde_json::from_str(&home.hook("codex", r#"{"session_id":"chat-b"}"#)).unwrap();
    assert!(out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
        .contains(&format!("process {};", pings[1].id())));
    // Once the process is gone its number must not be handed out, Windows may have reused it.
    for p in &mut pings {
        let _ = p.kill();
        let _ = p.wait();
    }
    let out: serde_json::Value =
        serde_json::from_str(&home.hook("antigravity", r#"{"conversationId":"chat-c"}"#)).unwrap();
    let text = out["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .unwrap();
    assert!(
        text.contains("has ended") && !text.contains(&pings[2].id().to_string()),
        "{text}"
    );

    let log = std::fs::read_to_string(home.0.join("state").join("found.jsonl")).unwrap();
    assert!(
        !log.contains("127.0.0.1") && !log.contains("chat-a"),
        "the log must stay free of commands and chat ids"
    );
}

#[test]
fn off_stops_the_watcher_and_restores_settings() {
    let home = Home::new("off");
    std::fs::create_dir_all(home.0.join(".claude")).unwrap();
    let file = home.0.join(".claude").join("settings.json");
    std::fs::write(&file, "{\"model\":\"opus\"}").unwrap();
    assert!(home.cmd(&["on"]).stdout(Stdio::null()).status().unwrap().success());
    assert!(std::fs::read_to_string(&file).unwrap().contains("hook claude"));

    home.hook("claude", r#"{"session_id":"x"}"#);
    assert!(wait(|| home.watcher_running(), 10), "watcher did not start");
    assert!(home.cmd(&["off"]).stdout(Stdio::null()).status().unwrap().success());
    assert!(wait(|| !home.watcher_running(), 10), "watcher did not stop");
    let now: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(now, serde_json::json!({"model": "opus"}));

    home.hook("claude", r#"{"session_id":"x"}"#);
    assert!(!wait(|| home.watcher_running(), 1), "off must stay off");
}

#[test]
fn bad_input_is_silent() {
    let home = Home::new("bad");
    let notes = home.0.join("state").join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    let line = |time: u64| format!("{{\"time\":{time},\"pid\":1,\"created\":1,\"text\":\"hello\"}}\n");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let outside = home.0.join("state").join("evil.txt");
    std::fs::write(&outside, line(now)).unwrap();
    std::fs::write(notes.join("old.txt"), line(now - 7200)).unwrap();
    std::fs::write(notes.join("new.txt"), line(now)).unwrap();
    for input in [
        "",
        "not json",
        "{}",
        r#"{"session_id":"../evil"}"#,
        r#"{"session_id":"old"}"#,
    ] {
        assert_eq!(home.hook("claude", input), "", "{input}");
    }
    assert!(outside.exists(), "a chat id must not reach outside the notes folder");
    assert!(
        home.hook("claude", r#"{"session_id":"new"}"#).contains("hello"),
        "the good case must still work"
    );
}

/// Windows locks the working folder of a running program. The watcher must not lock the project.
#[test]
fn the_project_folder_can_be_deleted_while_the_watcher_runs() {
    let home = Home::new("folder");
    let project = home.0.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let mut c = home
        .cmd(&["hook", "claude"])
        .current_dir(&project)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(br#"{"session_id":"x"}"#).unwrap();
    c.wait().unwrap();
    assert!(wait(|| home.watcher_running(), 10), "watcher did not start");
    std::fs::remove_dir(&project).unwrap();
}

/// Git Bash programs lose the chat id on the Windows side. Skipped where Git Bash is not installed.
#[test]
fn git_bash_programs_are_traced_too() {
    let bash = Path::new(r"C:\Program Files\Git\bin\bash.exe");
    if !bash.is_file() {
        assert!(
            std::env::var_os("CI").is_none(),
            "the CI image should have Git Bash, or this test checks nothing"
        );
        eprintln!("skipped: no Git Bash");
        return;
    }
    let home = Home::new("gitbash");
    let dir = home.0.join("state").join("rules");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("test-sleep.toml"),
        "title='Long sleep'\nprograms=['sleep.exe']\nargs_all=['37.25']\nmin_minutes=0.02\nadvice='Stop it.'",
    )
    .unwrap();
    let mut b = Command::new(bash)
        .args(["-c", "sleep 37.25; true"])
        .env("CLAUDE_CODE_SESSION_ID", "chat-bash")
        .spawn()
        .unwrap();
    let hook = r#"{"session_id":"chat-bash"}"#;
    home.hook("claude", hook);
    let note = home.0.join("state").join("notes").join("chat-bash.txt");
    let ready = wait(|| note.exists(), 30);
    let _ = b.kill();
    let _ = b.wait();
    assert!(ready, "no note written");
}

/// Uses the real `node --test`, so a Node version that marks its workers differently fails here.
#[test]
fn a_crowd_of_test_workers_is_told_only_when_the_trial_is_on() {
    if Command::new("node").arg("--version").output().is_err() {
        eprintln!("skipped: no node on this PC");
        return;
    }
    let home = Home::new("crowd");
    let mut files = vec![];
    for i in 0..9 {
        let f = home.0.join(format!("wait-{i}.test.mjs"));
        std::fs::write(&f, "await new Promise(r => setTimeout(r, 60000));").unwrap();
        files.push(f);
    }
    let run = |id: &str| {
        let mut c = Command::new("node");
        c.args(["--test", "--test-concurrency=9"])
            .args(&files)
            .stdout(Stdio::null())
            .env_remove("CODEX_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env("CLAUDE_CODE_SESSION_ID", id);
        c.spawn().unwrap()
    };
    let mut runs = [run("crowd-a"), run("crowd-b")];
    let hook = |id: &str| home.hook("claude", &format!(r#"{{"session_id":"{id}"}}"#));
    assert_eq!(hook("crowd-a"), "");
    let note = home.0.join("state").join("notes").join("crowd-a.txt");
    let early = wait(|| note.exists(), 8);
    std::fs::write(home.0.join("state").join("try-test-crowds"), "").unwrap();
    let told = wait(|| note.exists(), 25);
    let text = hook("crowd-a");
    for r in &mut runs {
        let _ = r.kill();
        let _ = r.wait();
    }
    assert!(!early, "off until asked for");
    assert!(
        told && text.contains("9 test workers") && text.contains("--test-concurrency=4"),
        "{text}"
    );
    assert!(!text.contains("crowd-b"), "{text}");
}
