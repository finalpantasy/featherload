//! `on` adds one hook entry per agent, `off` takes it out again. Everything else in the file stays as it was.

use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

const MARK: &str = "featherload";
/// Last word of every hook command we add, so `off` finds it whatever the program file is called.
const TAG: &str = "added-by-featherload";
const SHELL_TOOLS: &str = "Bash|PowerShell|BashOutput|TaskOutput";

pub struct Target {
    pub agent: &'static str,
    pub file: PathBuf,
}

/// Settings files of the agents found on this PC.
pub fn targets(home: &Path) -> Vec<Target> {
    let dir = |var: &str, default: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(default))
    };
    [
        ("claude", dir("CLAUDE_CONFIG_DIR", ".claude"), "settings.json"),
        ("codex", dir("CODEX_HOME", ".codex"), "hooks.json"),
        ("antigravity", home.join(".gemini").join("config"), "hooks.json"),
    ]
    .into_iter()
    .filter(|(_, d, _)| d.is_dir())
    .map(|(agent, d, f)| Target { agent, file: d.join(f) })
    .collect()
}

/// Agents hand this line to bash, cmd or PowerShell. No way of quoting a path works in all three, so the path
/// must not need any.
fn command(exe: &str, agent: &str) -> Result<String, String> {
    let exe = exe.replace('\\', "/");
    let plain = |c: char| c.is_alphanumeric() || "/:._-~".contains(c);
    if !exe.chars().all(plain) {
        return Err("put featherload.exe in a folder without spaces or special characters".into());
    }
    Ok(format!("{exe} hook {agent} {TAG}"))
}

fn is_ours(hook: &Value) -> bool {
    hook.get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.ends_with(TAG))
}

fn object<'a>(v: &'a mut Value, key: &str) -> Result<&'a mut Value, String> {
    let map = v.as_object_mut().ok_or("the settings file is not a JSON object")?;
    Ok(map.entry(key).or_insert_with(|| Value::Object(Map::new())))
}

pub fn remove(agent: &str, root: &mut Value) {
    if agent == "antigravity" {
        if let Some(m) = root.as_object_mut() {
            m.shift_remove(MARK);
        }
        return;
    }
    let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let mut emptied = vec![];
    for (event, groups) in hooks.iter_mut() {
        let Some(groups) = groups.as_array_mut() else { continue };
        let before = groups.len();
        groups.retain_mut(|g| {
            let Some(list) = g.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let had = list.len();
            list.retain(|h| !is_ours(h));
            had == list.len() || !list.is_empty()
        });
        if groups.is_empty() && before > 0 {
            emptied.push(event.clone());
        }
    }
    let changed = !emptied.is_empty();
    for e in emptied {
        hooks.shift_remove(&e);
    }
    if changed && hooks.is_empty() {
        root.as_object_mut().unwrap().shift_remove("hooks");
    }
}

pub fn add(agent: &str, root: &mut Value, exe: &str) -> Result<(), String> {
    remove(agent, root);
    let hook = json!({ "type": "command", "command": command(exe, agent)?, "timeout": 5 });
    if agent == "antigravity" {
        *object(root, MARK)? = json!({ "PreInvocation": [hook] });
        return Ok(());
    }
    // A command that hits its time limit reports as a failure in Claude Code. A Codex command that keeps
    // running in the background reports nothing, so the next prompt is a second chance to deliver.
    let events: &[(&str, Option<&str>)] = if agent == "claude" {
        &[
            ("PostToolUse", Some(SHELL_TOOLS)),
            ("PostToolUseFailure", Some(SHELL_TOOLS)),
            ("UserPromptSubmit", None),
        ]
    } else {
        &[("PostToolUse", Some("Bash")), ("UserPromptSubmit", None)]
    };
    for (event, matcher) in events {
        let list = object(root, "hooks")?
            .as_object_mut()
            .ok_or("\"hooks\" is not an object")?
            .entry(*event)
            .or_insert_with(|| json!([]));
        let mut group = json!({ "hooks": [hook.clone()] });
        if let Some(m) = matcher {
            group["matcher"] = json!(m);
        }
        list.as_array_mut()
            .ok_or_else(|| format!("\"{event}\" is not a list"))?
            .push(group);
    }
    Ok(())
}

/// The same settings without empty hook lists, which mean nothing.
fn without_empty_lists(mut v: Value) -> Value {
    if let Some(hooks) = v.get_mut("hooks").and_then(Value::as_object_mut) {
        hooks.retain(|_, list| list != &json!([]));
        if hooks.is_empty() {
            v.as_object_mut().unwrap().shift_remove("hooks");
        }
    }
    v
}

/// Changes one settings file. The old version is kept beside it once, as `*.before-featherload`.
pub fn apply(t: &Target, exe: Option<&str>) -> Result<bool, String> {
    // Settings are often links into a dotfiles folder. Write to the real file and keep the link.
    let file = fs::canonicalize(&t.file).unwrap_or_else(|_| t.file.clone());
    let old = match fs::read_to_string(&file) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let text = old.trim_start_matches('\u{feff}').trim();
    let mut root: Value = if text.is_empty() {
        json!({})
    } else {
        serde_json::from_str(text).map_err(|e| format!("not plain JSON, left alone ({e})"))?
    };
    let before = root.clone();
    match exe {
        Some(exe) => add(t.agent, &mut root, exe)?,
        None => remove(t.agent, &mut root),
    }
    if root == before {
        return Ok(false);
    }
    let backup = file.with_extension("json.before-featherload");
    if exe.is_some() && file.exists() && !backup.exists() {
        fs::write(&backup, &old).map_err(|e| e.to_string())?;
    }
    let mut new = serde_json::to_string_pretty(&root).unwrap() + "\n";
    // Nobody changed anything else since `on`: bring back the file exactly as it was. The backup can hold
    // keys, so it goes once it has done its job.
    let mut done = false;
    if exe.is_none() {
        match fs::read_to_string(&backup) {
            Ok(saved) => {
                let text = saved.trim_start_matches('\u{feff}').trim();
                let was = serde_json::from_str(if text.is_empty() { "{}" } else { text }).unwrap_or(Value::Null);
                if without_empty_lists(was) == without_empty_lists(root) {
                    new = saved;
                    done = true;
                }
            }
            // Without a backup there was no file before `on`.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && root == json!({}) => {
                return fs::remove_file(&file).map(|_| true).map_err(|e| e.to_string());
            }
            Err(_) => {}
        }
    }
    let temp = file.with_extension("json.featherload-new");
    if let Err(e) = fs::write(&temp, new).and_then(|_| fs::rename(&temp, &file)) {
        let _ = fs::remove_file(&temp);
        return Err(e.to_string());
    }
    if done {
        let _ = fs::remove_file(&backup);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_brings_back_the_same_bytes() {
        let dir = std::env::temp_dir().join(format!("featherload-setup-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        let t = Target {
            agent: "claude",
            file: file.clone(),
        };
        // The empty file must come back too. Only a file that `on` created is deleted.
        for old in [None, Some(""), Some("{\"a\":1,\n \"hooks\": {\"PostToolUse\": [ ]}}")] {
            match old {
                Some(s) => fs::write(&file, s).unwrap(),
                None => assert!(!file.exists()),
            }
            assert!(apply(&t, Some("C:/t/featherload.exe")).unwrap());
            assert!(fs::read_to_string(&file).unwrap().contains(TAG));
            assert!(apply(&t, None).unwrap());
            assert_eq!(fs::read_to_string(&file).ok().as_deref(), old);
            assert!(!file.with_extension("json.before-featherload").exists());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_path_that_needs_quotes_is_refused() {
        assert!(add("claude", &mut json!({}), r"C:\My Tools\featherload.exe").is_err());
    }

    #[test]
    fn on_then_off_restores_the_settings() {
        for agent in ["claude", "codex", "antigravity"] {
            for text in [
                r#"{}"#,
                r#"{"model":"opus","hooks":{"PostToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"other.exe hook x"}]}],"Stop":[]}}"#,
            ] {
                let start: Value = serde_json::from_str(text).unwrap();
                let mut v = start.clone();
                add(agent, &mut v, r"C:\Tools\renamed.exe").unwrap();
                assert_ne!(v, start);
                let once = v.clone();
                add(agent, &mut v, r"C:\Tools\renamed.exe").unwrap();
                assert_eq!(v, once, "adding twice must not add a second hook");
                remove(agent, &mut v);
                assert_eq!(v, start, "{agent}");
            }
        }
    }
}
