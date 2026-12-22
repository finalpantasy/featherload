//! Programs that ship with Git Bash (grep, find, sleep...) get a cut-down Windows environment, and the
//! process that started them is gone by the time anyone looks. Git Bash's own process table still knows
//! both, so ask it. This starts two tiny programs, and only for a process a rule already matched.

use std::collections::HashMap;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PATIENCE: Duration = Duration::from_secs(3);

fn output(exe: PathBuf, args: &[&str]) -> Option<Vec<u8>> {
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = vec![];
        let _ = pipe.read_to_end(&mut b);
        let _ = send.send(b);
    });
    let out = receive.recv_timeout(PATIENCE);
    if out.is_err() {
        // Our own child, stuck. The watcher must keep going.
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    out.ok().filter(|_| status.success())
}

/// Where Git for Windows installs itself. We start programs from this folder, and a command line is only what
/// another program says about itself, so any other place is ignored.
fn trusted(low: &str) -> bool {
    [("ProgramFiles", "\\git\\"), ("LOCALAPPDATA", "\\programs\\git\\")]
        .iter()
        .filter_map(|(var, rest)| Some(std::env::var(var).ok()?.to_lowercase() + rest))
        .any(|root| low.starts_with(&root))
        && !low.contains("..")
}

/// Folder of the running program, if it is a Git Bash tool folder.
fn tool_folder(command: &str) -> Option<&Path> {
    let exe = match command.strip_prefix('"') {
        Some(q) => q.split('"').next()?,
        None => command.split(' ').next()?,
    };
    let dir = Path::new(exe).parent()?;
    let low = dir.to_string_lossy().to_lowercase().replace('/', "\\");
    (low.ends_with("\\usr\\bin") && trusted(&low) && dir.join("ps.exe").is_file() && dir.join("cat.exe").is_file())
        .then_some(dir)
}

fn unix_pid(table: &str, windows_pid: u32) -> Option<u64> {
    let want = windows_pid.to_string();
    table.lines().skip(1).find_map(|l| {
        // A status letter may stand before the first number.
        let w: Vec<&str> = l.split_whitespace().skip_while(|x| x.parse::<u64>().is_err()).collect();
        (w.get(3) == Some(&want.as_str())).then(|| w[0].parse().ok())?
    })
}

pub fn env_vars(pid: u32, command: &str, wanted: &[&str]) -> HashMap<String, String> {
    let find = || {
        let dir = tool_folder(command)?;
        let table = output(dir.join("ps.exe"), &["-l"])?;
        let id = unix_pid(&String::from_utf8_lossy(&table), pid)?;
        output(dir.join("cat.exe"), &[&format!("/proc/{id}/environ")])
    };
    let block = find().unwrap_or_default();
    block
        .split(|b| *b == 0)
        .filter_map(|e| std::str::from_utf8(e).ok()?.split_once('='))
        .filter(|(k, _)| wanted.contains(k))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_unix_number() {
        let t = "      PID    PPID    PGID     WINPID   TTY         UID    STIME COMMAND\n\
                 I    3578     778     775     124640  ?         1001 15:31:44 /usr/bin/grep\n\
                 \x20    3505     039     039     107772  ?         1001 14:42:15 /usr/bin/grep\n";
        assert_eq!(unix_pid(t, 124640), Some(3578));
        assert_eq!(unix_pid(t, 107772), Some(3505));
        assert_eq!(unix_pid(t, 3578), None);
    }

    #[test]
    fn other_programs_are_ignored() {
        assert!(tool_folder(r"C:\Windows\System32\PING.EXE -n 1").is_none());
        assert!(tool_folder("grep").is_none());
        let git = std::env::var("ProgramFiles").unwrap().to_lowercase() + r"\git\";
        assert!(trusted(&format!(r"{git}usr\bin")));
        assert!(!trusted(&format!(r"{git}..\evil\usr\bin")));
        assert!(!trusted(r"c:\users\me\evil\usr\bin"));
    }
}
