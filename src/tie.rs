//! Helper programs that must never outlive Schnittwerk – not even when it crashes.

use std::process::{Child, Command};

/// This same program once more as a helper (see `main`), without a console window.
pub fn own_exe(args: &[&str]) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap_or_else(|_| "Schnittwerk".into()));
    // the test program passes its helpers through a "test" of its own
    #[cfg(test)]
    c.args(["helper_program", "--ignored", "--nocapture", "--quiet"]).env("SCHNITTWERK_HELPER", args.join("\u{1}"));
    #[cfg(not(test))]
    c.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000 | 0x8000);
    }
    c
}

/// Sound must not wait for other work: this thread goes first from now on.
pub fn urgent() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(t: isize, p: i32) -> i32;
        }
        // SAFETY: changes only the calling thread.
        unsafe { SetThreadPriority(GetCurrentThread(), 15) };
    }
}

/// Ties `c` (and everything it starts) to this program: Windows ends it together with Schnittwerk.
#[cfg(windows)]
pub fn tie(c: &Child) {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(sec: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, len: u32) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    }
    static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    // SAFETY: plain system calls; the job stays open as long as this program runs.
    unsafe {
        let job = *JOB.get_or_init(|| {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            // JOBOBJECT_EXTENDED_LIMIT_INFORMATION, only the flags (at byte 16) are set:
            // "end everything when the last handle is closed"
            let mut info = [0u64; 18];
            info[2] = 0x2000;
            SetInformationJobObject(job, 9, info.as_ptr() as *const c_void, 144);
            job as usize
        });
        AssignProcessToJobObject(job as *mut c_void, c.as_raw_handle() as *mut c_void);
    }
}

#[cfg(not(windows))]
pub fn tie(_: &Child) {}
pub fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len() / 3 * 4 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            s.push(if k <= c.len() { A[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

pub fn unbase64(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut n, mut k) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        n = n << 6 | v as u32;
        k += 6;
        if k >= 8 {
            k -= 8;
            out.push((n >> k) as u8);
        }
    }
    out
}

#[cfg(windows)]
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The test program becomes a helper through this "test" (see `own_exe`).
#[cfg(test)]
#[test]
#[ignore]
fn helper_program() {
    let Ok(a) = std::env::var("SCHNITTWERK_HELPER") else { return };
    let a: Vec<&str> = a.split('\u{1}').collect();
    match a[..] {
        ["--vst", f, c] => crate::vst::host(f, Some(c)),
        ["--vst-list", f] => crate::vst::host(f, None),
        _ => {}
    }
}
