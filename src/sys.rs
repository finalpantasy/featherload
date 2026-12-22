//! The few Windows calls this tool needs. It only reads other processes; it never changes or stops them.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, MaybeUninit};
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, FILETIME, HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::*;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
    fn NtQueryInformationProcess(h: HANDLE, class: u32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
}

const TICKS: f64 = 1e7;
const TOO_SMALL: i32 = 0xC000_0004u32 as i32;

#[derive(Clone, Debug, Default)]
pub struct Proc {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
    /// Windows file time. Together with the pid it names one process for good.
    pub created: u64,
    pub cpu: u64,
    pub read_bytes: u64,
}

impl Proc {
    pub fn cpu_seconds(&self) -> f64 {
        self.cpu as f64 / TICKS
    }
    pub fn age_seconds(&self, now: u64) -> f64 {
        now.saturating_sub(self.created) as f64 / TICKS
    }
}

pub fn now() -> u64 {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    unix.as_nanos() as u64 / 100 + 116_444_736_000_000_000
}

/// Every running process with its counters, in one call.
pub fn snapshot(buf: &mut Vec<u64>) -> HashMap<u32, Proc> {
    let mut out = HashMap::new();
    if buf.is_empty() {
        buf.resize(1 << 18, 0);
    }
    loop {
        let mut need = 0u32;
        let r = unsafe { NtQuerySystemInformation(5, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut need) };
        if r == TOO_SMALL {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        if r < 0 {
            return out;
        }
        break;
    }
    let base = buf.as_ptr().cast::<u8>();
    let mut at = 0usize;
    loop {
        // SAFETY: Windows filled the buffer with a chain of SYSTEM_PROCESS_INFORMATION records (64-bit layout).
        // Names point into the same buffer.
        unsafe {
            let e = base.add(at);
            let u64_at = |o: usize| e.add(o).cast::<u64>().read_unaligned();
            let pid = u64_at(0x50) as u32;
            let len = e.add(0x38).cast::<u16>().read_unaligned() as usize / 2;
            let ptr = u64_at(0x40) as *const u16;
            if pid != 0 {
                let name = if ptr.is_null() {
                    "System".to_string()
                } else {
                    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
                };
                out.insert(
                    pid,
                    Proc {
                        pid,
                        parent: u64_at(0x58) as u32,
                        name,
                        created: u64_at(0x20),
                        cpu: u64_at(0x28) + u64_at(0x30),
                        read_bytes: u64_at(0xE8),
                    },
                );
            }
            let next = e.cast::<u32>().read_unaligned() as usize;
            if next == 0 {
                return out;
            }
            at += next;
        }
    }
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn read<T: Copy>(h: &Handle, addr: usize) -> Option<T> {
    let mut v = MaybeUninit::<T>::uninit();
    let mut got = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            h.0,
            addr as *const c_void,
            v.as_mut_ptr().cast(),
            size_of::<T>(),
            &mut got,
        )
    };
    (ok != 0 && got == size_of::<T>()).then(|| unsafe { v.assume_init() })
}

fn read_wide(h: &Handle, addr: usize, bytes: usize) -> Option<Vec<u16>> {
    let mut b = vec![0u16; bytes / 2];
    let mut got = 0usize;
    let ok = unsafe { ReadProcessMemory(h.0, addr as *const c_void, b.as_mut_ptr().cast(), b.len() * 2, &mut got) };
    (ok != 0).then(|| {
        b.truncate(got / 2);
        b
    })
}

/// Opens the process and finds its parameter block. `None` for system, 32-bit or finished processes.
fn params(pid: u32) -> Option<(Handle, usize)> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid) };
    if h.is_null() {
        return None;
    }
    let h = Handle(h);
    let mut basic = [0usize; 6];
    let mut ret = 0u32;
    if unsafe { NtQueryInformationProcess(h.0, 0, basic.as_mut_ptr().cast(), 48, &mut ret) } < 0 || basic[1] == 0 {
        return None;
    }
    let p: usize = read(&h, basic[1] + 0x20)?;
    (p != 0).then_some((h, p))
}

pub fn command_line(pid: u32) -> Option<String> {
    let (h, p) = params(pid)?;
    let len: u16 = read(&h, p + 0x70)?;
    let ptr: usize = read(&h, p + 0x78)?;
    Some(String::from_utf16_lossy(&read_wide(
        &h,
        ptr,
        (len as usize).min(16_000),
    )?))
}

/// Reads only the named environment variables. Everything else in the block is dropped here,
/// because environments hold keys and personal data.
pub fn env_vars(pid: u32, wanted: &[&str]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some((h, p)) = params(pid) else { return out };
    let (Some(ptr), Some(size)) = (read::<usize>(&h, p + 0x80), read::<usize>(&h, p + 0x3F0)) else {
        return out;
    };
    let Some(block) = read_wide(&h, ptr, size.min(1 << 20)) else {
        return out;
    };
    for entry in block.split(|c| *c == 0).filter(|e| !e.is_empty()) {
        let Some(eq) = entry.iter().position(|c| *c == b'=' as u16) else {
            continue;
        };
        if eq == 0 || eq > 64 {
            continue;
        }
        let name = String::from_utf16_lossy(&entry[..eq]);
        if let Some(w) = wanted.iter().find(|w| w.eq_ignore_ascii_case(&name)) {
            out.insert(w.to_string(), String::from_utf16_lossy(&entry[eq + 1..]));
        }
    }
    out
}

/// True while exactly this process runs. A pid alone is not enough, Windows reuses them.
pub fn is_running(pid: u32, created: u64) -> bool {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return false;
    }
    let h = Handle(h);
    let mut t: [FILETIME; 4] = unsafe { std::mem::zeroed() };
    let [c, e, k, u] = &mut t;
    let ok = unsafe { GetProcessTimes(h.0, c, e, k, u) } != 0;
    let ticks = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    ok && ticks(&t[0]) == created && ticks(&t[1]) == 0
}

/// Starts `exe args` with no window and no inherited handles. An inherited pipe would keep the
/// agent waiting for the hook to finish. `folder` becomes its working folder: Windows locks that folder,
/// so it must never be the project the hook ran in.
pub fn spawn_detached(exe: &std::path::Path, args: &str, folder: &std::path::Path) -> Result<(), u32> {
    let mut line: Vec<u16> = format!("\"{}\" {args}\0", exe.display()).encode_utf16().collect();
    let folder: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessW(
            std::ptr::null(),
            line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
            std::ptr::null(),
            folder.as_ptr(),
            &si,
            &mut pi,
        );
        if ok == 0 {
            return Err(GetLastError());
        }
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_itself() {
        let all = snapshot(&mut Vec::new());
        let me = &all[&std::process::id()];
        assert!(me.name.to_lowercase().starts_with("featherload"), "{}", me.name);
        assert!(me.age_seconds(now()) < 600.0);
        assert!(is_running(me.pid, me.created));
        assert!(!is_running(me.pid, me.created - 1));
    }

    #[test]
    fn reads_command_line_and_only_the_named_variables() {
        let mut c = std::process::Command::new("ping")
            .args(["-n", "3", "127.0.0.1"])
            .env("FL_TEST_ID", "abc-1")
            .env("FL_TEST_SECRET", "hidden")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(400));
        let line = command_line(c.id()).unwrap();
        let vars = env_vars(c.id(), &["FL_TEST_ID"]);
        let _ = c.kill();
        let _ = c.wait();
        assert!(line.contains("127.0.0.1"), "{line}");
        assert_eq!(vars.len(), 1);
        assert_eq!(vars["FL_TEST_ID"], "abc-1");
    }
}
