//! Everything lives in one folder: `%USERPROFILE%\.featherload` (or `FEATHERLOAD_HOME`).
//! Not `%LOCALAPPDATA%`: packaged desktop apps get a private copy of that, so two agents would not share it.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

/// An old note is worse than none.
const NOTE_LIFE_SECONDS: u64 = 1800;
/// About five notes. Every one costs the agent tokens.
const MOST_WAITING_BYTES: u64 = 4000;

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Serialize, Deserialize)]
pub struct Note {
    pub time: u64,
    pub pid: u32,
    pub created: u64,
    pub text: String,
}

impl Note {
    /// The process may have ended since, and its number may belong to something else by now.
    fn speak(&self) -> String {
        if crate::sys::is_running(self.pid, self.created) {
            format!(
                "{} It is still running as process {}; stop it only if you started it.",
                self.text, self.pid
            )
        } else {
            format!("{} That process has ended.", self.text)
        }
    }
}

pub struct Store {
    pub root: PathBuf,
}

impl Store {
    pub fn open() -> Store {
        let root = std::env::var_os("FEATHERLOAD_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".featherload"));
        Store { root }
    }

    pub fn rules_dir(&self) -> PathBuf {
        self.root.join("rules")
    }

    fn off_file(&self) -> PathBuf {
        self.root.join("off")
    }

    pub fn is_off(&self) -> bool {
        self.off_file().exists()
    }

    /// Notes about crowds of test workers are a trial, so they are off until this file exists.
    pub fn tries_test_crowds(&self) -> bool {
        self.root.join("try-test-crowds").exists()
    }

    pub fn set_off(&self, off: bool) -> std::io::Result<()> {
        fs::create_dir_all(&self.root)?;
        if off {
            fs::write(self.off_file(), "")
        } else {
            match fs::remove_file(self.off_file()) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        }
    }

    /// A chat id becomes a file name, so only plain characters are allowed.
    fn note_file(&self, chat: &str) -> Option<PathBuf> {
        let ok = !chat.is_empty()
            && chat.len() <= 128
            && chat
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        ok.then(|| self.root.join("notes").join(format!("{chat}.txt")))
    }

    pub fn add_note(&self, chat: &str, note: &Note) -> std::io::Result<bool> {
        let Some(file) = self.note_file(chat) else {
            return Ok(false);
        };
        fs::create_dir_all(self.root.join("notes"))?;
        if fs::metadata(&file).is_ok_and(|m| m.len() > MOST_WAITING_BYTES) {
            return Ok(false);
        }
        let mut f = fs::OpenOptions::new().create(true).append(true).open(file)?;
        f.write_all(format!("{}\n", serde_json::to_string(note)?).as_bytes())?;
        Ok(true)
    }

    /// Hands over the waiting notes once. The rename makes sure two hooks never deliver the same note.
    pub fn take_notes(&self, chat: &str) -> Option<String> {
        let file = self.note_file(chat)?;
        let mine = file.with_extension(format!("taken-{}", std::process::id()));
        fs::rename(&file, &mine).ok()?;
        let text = fs::read_to_string(&mine).ok();
        let _ = fs::remove_file(&mine);
        let lines: Vec<String> = text?
            .lines()
            .filter_map(|l| serde_json::from_str::<Note>(l).ok())
            .filter(|n| unix_now().saturating_sub(n.time) < NOTE_LIFE_SECONDS)
            .map(|n| n.speak())
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// Notes nobody collected belong to chats that ended.
    pub fn drop_old_notes(&self) {
        let Ok(dir) = fs::read_dir(self.root.join("notes")) else {
            return;
        };
        for e in dir.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok());
            if old.is_some_and(|d| d.as_secs() > NOTE_LIFE_SECONDS) {
                let _ = fs::remove_file(e.path());
            }
        }
    }

    pub fn log_file(&self) -> PathBuf {
        self.root.join("found.jsonl")
    }

    /// One line per finding. No command lines, folders or chat ids, so the file is safe to share in an issue.
    pub fn log(&self, line: &serde_json::Value) {
        let _ = fs::create_dir_all(&self.root);
        let path = self.log_file();
        if fs::metadata(&path).is_ok_and(|m| m.len() > 5_000_000) {
            let _ = fs::rename(&path, path.with_extension("old.jsonl"));
        }
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }

    pub fn beat(&self) {
        let _ = fs::create_dir_all(&self.root);
        let _ = fs::write(self.root.join("last-hook"), "");
    }

    pub fn seconds_since_beat(&self) -> f64 {
        fs::metadata(self.root.join("last-hook"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map_or(f64::MAX, |d| d.as_secs_f64())
    }

    /// Only one watcher per user: the file stays open, unshared, while it runs.
    pub fn watcher_lock(&self) -> Option<fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        let _ = fs::create_dir_all(&self.root);
        fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .share_mode(0)
            .open(self.root.join("watcher.lock"))
            .ok()
    }
}
