//! What an agent runs after each command. It must be quick and must never get in the way:
//! any problem means no output and exit code 0.

use crate::store::Store;
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Agent {
    Claude,
    Codex,
    Antigravity,
}

impl Agent {
    pub fn parse(s: &str) -> Option<Agent> {
        match s {
            "claude" => Some(Agent::Claude),
            "codex" => Some(Agent::Codex),
            "antigravity" => Some(Agent::Antigravity),
            _ => None,
        }
    }
}

pub fn chat_id(agent: Agent, input: &Value) -> Option<&str> {
    let keys: &[&str] = match agent {
        Agent::Antigravity => &["conversationId"],
        _ => &["session_id"],
    };
    keys.iter().find_map(|k| input.get(*k)?.as_str())
}

pub fn reply(agent: Agent, input: &Value, note: &str) -> Value {
    match agent {
        Agent::Antigravity => json!({ "injectSteps": [{ "systemMessage": { "systemMessage": note } }] }),
        _ => {
            let event = input
                .get("hook_event_name")
                .and_then(Value::as_str)
                .unwrap_or("PostToolUse");
            json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": note } })
        }
    }
}

pub fn run(agent: Agent, store: &Store, input: &str) -> Option<String> {
    if store.is_off() {
        return None;
    }
    store.beat();
    if let Some(lock) = store.watcher_lock() {
        // Nobody holds the lock, so no watcher is running.
        drop(lock);
        if let Ok(exe) = std::env::current_exe() {
            let _ = crate::sys::spawn_detached(&exe, "watch", &store.root);
        }
    }
    let input: Value = serde_json::from_str(input.trim_start_matches('\u{feff}')).ok()?;
    let note = store.take_notes(chat_id(agent, &input)?)?;
    Some(reply(agent, &input, &note).to_string())
}
