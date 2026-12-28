//! Looks for a newer version on GitHub, downloads its setup program and checks it.
//! Nothing is ever installed without a click.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PAGE: &str = "https://github.com/Rain23Free/schnittwerk/releases/latest";
const FILES_AT: &str = "https://github.com/Rain23Free/schnittwerk/releases/download/";
const ASK: &str = "https://api.github.com/repos/Rain23Free/schnittwerk/releases/latest";

const NONE: &str = "Auf GitHub ist noch keine fertige Fassung veröffentlicht. Sie haben also nichts verpasst.";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    /// The setup program; empty = this version only comes as an archive.
    pub url: String,
    pub size: u64,
    pub sha: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum State {
    #[default]
    Idle,
    Asking,
    Newest,
    Found(Release),
    /// Bytes loaded so far.
    Loading(Release, u64, Instant),
    Ready(Release, PathBuf),
    Failed(String),
}

#[derive(Default, Clone)]
pub struct Updater {
    pub state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

/// A stand-in for GitHub on this computer (tests only).
fn test_server() -> Option<String> {
    std::env::var("SCHNITTWERK_UPDATE_URL").ok().filter(|u| u.starts_with("http://127.0.0.1:"))
}

pub fn folder() -> PathBuf {
    crate::app::data_dir().join("update")
}

/// Windows' own curl: checks certificates with the system's list, goes through proxies.
pub fn curl(url: &str) -> std::process::Command {
    let dir = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let mut c = std::process::Command::new(PathBuf::from(dir).join("System32").join("curl.exe"));
    let proto = if url.starts_with("http://127.0.0.1:") { "=http" } else { "=https" };
    c.args(["-sSL", "--fail", "--connect-timeout", "10", "--proto", proto, "--proto-redir", proto, "-A", "Schnittwerk"]).arg(url);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.stdin(std::process::Stdio::null());
    c
}

pub fn why(code: Option<i32>) -> String {
    match code {
        Some(6 | 7) => "Keine Verbindung zum Internet.",
        Some(22) => "GitHub antwortet gerade nicht wie erwartet. Bitte später noch einmal versuchen.",
        Some(28) => "Die Verbindung ist zu langsam oder abgebrochen.",
        Some(35 | 51 | 60) => "Die sichere Verbindung zu GitHub kam nicht zustande. Stimmen Datum und Uhrzeit des Rechners?",
        Some(23) => "Die Datei ließ sich nicht speichern. Ist noch Platz auf dem Laufwerk?",
        _ => "Der Abruf ist fehlgeschlagen.",
    }
    .into()
}

/// 0.10.0 is newer than 0.9.3.
pub fn newer(a: &str, b: &str) -> bool {
    let n = |v: &str| -> Vec<u32> { v.trim_start_matches('v').split(['.', '-']).map_while(|p| p.parse().ok()).collect() };
    n(a) > n(b)
}

fn read(json: &[u8], files_at: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|_| "Die Antwort von GitHub ist nicht lesbar.")?;
    let version = v["tag_name"].as_str().ok_or(NONE)?.trim_start_matches('v').to_string();
    let mut r = Release { version, notes: v["body"].as_str().unwrap_or("").replace('\r', ""), url: String::new(), size: 0, sha: String::new() };
    for a in v["assets"].as_array().into_iter().flatten() {
        let (name, url, sha) = (a["name"].as_str().unwrap_or(""), a["browser_download_url"].as_str().unwrap_or(""), a["digest"].as_str().unwrap_or(""));
        // only from our own page, only with a checksum
        if name.to_lowercase().ends_with("setup.exe") && url.starts_with(files_at) {
            if let Some(s) = sha.strip_prefix("sha256:") {
                (r.url, r.size, r.sha) = (url.into(), a["size"].as_u64().unwrap_or(0), s.to_lowercase());
            }
        }
    }
    Ok(r)
}

/// SHA-256 as published in FIPS 180-4
struct Sha {
    h: [u32; 8],
    k: [u32; 64],
    rest: Vec<u8>,
    len: u64,
}
impl Sha {
    fn new() -> Sha {
        // the constants are the first bits behind the point of the roots of the first primes
        let mut p: Vec<u64> = vec![];
        let mut n = 2;
        while p.len() < 64 {
            if p.iter().all(|q| n % q != 0) {
                p.push(n);
            }
            n += 1;
        }
        // whole-number root of n << (32 * e)
        let root = |n: u64, e: u32| -> u32 {
            let want = (n as u128) << (32 * e);
            let (mut lo, mut hi) = (0u128, 1u128 << 37);
            while hi - lo > 1 {
                let m = (lo + hi) / 2;
                if m.pow(e) <= want {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            lo as u32
        };
        Sha { h: std::array::from_fn(|i| root(p[i], 2)), k: std::array::from_fn(|i| root(p[i], 3)), rest: vec![], len: 0 }
    }
    fn block(&mut self, b: &[u8]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
        }
        for i in 16..64 {
            let (a, e) = (w[i - 15], w[i - 2]);
            let s0 = a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3);
            let s1 = e.rotate_right(17) ^ e.rotate_right(19) ^ (e >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = self.h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let t1 = v[7].wrapping_add(s1).wrapping_add((v[4] & v[5]) ^ (!v[4] & v[6])).wrapping_add(self.k[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let t2 = s0.wrapping_add((v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]));
            v.copy_within(0..7, 1);
            v[4] = v[4].wrapping_add(t1);
            v[0] = t1.wrapping_add(t2);
        }
        for (h, v) in self.h.iter_mut().zip(v) {
            *h = h.wrapping_add(v);
        }
    }
    fn update(&mut self, d: &[u8]) {
        self.len += d.len() as u64;
        let mut all = std::mem::take(&mut self.rest);
        all.extend(d);
        let c = all.chunks_exact(64);
        let rest = c.remainder().to_vec();
        for b in c {
            self.block(b);
        }
        self.rest = rest;
    }
    fn finish(mut self) -> String {
        let bits = self.len * 8;
        let pad = (119 - self.rest.len()) % 64 + 1;
        let mut e = vec![0u8; pad];
        e[0] = 0x80;
        e.extend(bits.to_be_bytes());
        self.update(&e);
        self.h.iter().map(|v| format!("{v:08x}")).collect()
    }
}

fn sha256(file: &std::path::Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(file)?;
    let mut c = Sha::new();
    let mut b = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            return Ok(c.finish());
        }
        c.update(&b[..n]);
    }
}

impl Updater {
    pub fn get(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    pub fn busy(&self) -> bool {
        matches!(*self.state.lock().unwrap(), State::Asking | State::Loading(..))
    }

    /// `quiet`: at the start of the program; trouble with the network is then no news.
    pub fn ask(&self, quiet: bool) {
        if self.busy() {
            return;
        }
        *self.state.lock().unwrap() = State::Asking;
        let state = self.state.clone();
        std::thread::spawn(move || {
            let own = test_server();
            let r = curl(own.as_deref().unwrap_or(ASK)).args(["--max-time", "20"]).output().map_err(|e| format!("Der Abruf ist nicht möglich: {e}")).and_then(|o| {
                if o.status.success() {
                    read(&o.stdout, own.as_deref().unwrap_or(FILES_AT))
                } else {
                    // no version has been published yet
                    Err(if String::from_utf8_lossy(&o.stderr).contains(" 404") { NONE.into() } else { why(o.status.code()) })
                }
            });
            *state.lock().unwrap() = match r {
                Ok(r) if newer(&r.version, env!("CARGO_PKG_VERSION")) => State::Found(r),
                Ok(_) => {
                    // the setup of the last update has done its work
                    let _ = std::fs::remove_dir_all(folder());
                    State::Newest
                }
                Err(_) if quiet => State::Idle,
                Err(e) => State::Failed(e),
            };
        });
    }

    pub fn load(&self, r: Release) {
        if self.busy() {
            return;
        }
        self.stop.store(false, Ordering::Relaxed);
        *self.state.lock().unwrap() = State::Loading(r.clone(), 0, Instant::now());
        let (state, stop) = (self.state.clone(), self.stop.clone());
        std::thread::spawn(move || {
            let end = match fetch(&r, &state, &stop) {
                Ok(p) => State::Ready(r, p),
                Err(_) if stop.load(Ordering::Relaxed) => State::Found(r),
                Err(e) => State::Failed(e),
            };
            *state.lock().unwrap() = end;
        });
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn fetch(r: &Release, state: &Mutex<State>, stop: &AtomicBool) -> Result<PathBuf, String> {
    let dir = folder();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Der Ordner für das Update lässt sich nicht anlegen: {e}"))?;
    let (part, file) = (dir.join("laden.tmp"), dir.join("Schnittwerk-Setup.exe"));
    let begin = Instant::now();
    download(&r.url, r.size, &r.sha, &part, stop, &|n| *state.lock().unwrap() = State::Loading(r.clone(), n, begin))?;
    std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
    Ok(file)
}

/// loads `url` into `part` and checks it; `tell` gets the bytes so far
pub fn download(url: &str, size: u64, sha: &str, part: &std::path::Path, stop: &AtomicBool, tell: &dyn Fn(u64)) -> Result<(), String> {
    // less than 1 KB/s for 30 s: given up
    let mut c = curl(url).args(["--speed-limit", "1000", "--speed-time", "30", "-o"]).arg(part).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map_err(|e| e.to_string())?;
    crate::tie::tie(&c);
    let end = loop {
        if let Some(s) = c.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        let n = std::fs::metadata(part).map_or(0, |m| m.len());
        if stop.load(Ordering::Relaxed) || n > size + 1_000_000 {
            let _ = c.kill();
            let _ = c.wait();
            let _ = std::fs::remove_file(part);
            return Err("Der Abruf wurde abgebrochen.".into());
        }
        tell(n);
        std::thread::sleep(Duration::from_millis(100));
    };
    if !end.success() {
        return Err(why(end.code()));
    }
    if sha256(part).map_err(|e| e.to_string())? != sha {
        let _ = std::fs::remove_file(part);
        return Err("Die geladene Datei ist beschädigt oder verändert (Prüfsumme falsch). Sie wurde gelöscht. Bitte noch einmal versuchen.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_the_standard() {
        let h = |d: &[u8]| {
            let mut s = Sha::new();
            d.chunks(37).for_each(|c| s.update(c));
            s.finish()
        };
        assert_eq!(h(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(h(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(h(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        assert_eq!(h(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }
    #[test]
    fn versions_and_answers() {
        assert!(newer("0.10.0", "0.9.3") && newer("v1.0", "0.9.9") && !newer("0.3.0", "0.3.0") && !newer("0.2.9", "0.3.0") && !newer("unsinn", "0.1"));
        let j = |url: &str, digest: &str| format!(r#"{{"tag_name":"v9.1.0","body":"Neu\r\nmehr","assets":[{{"name":"a.zip","browser_download_url":"x"}},{{"name":"Schnittwerk-9.1.0-Setup.exe","browser_download_url":"{url}","digest":"{digest}","size":5}}]}}"#);
        let good = format!("{FILES_AT}v9.1.0/Schnittwerk-9.1.0-Setup.exe");
        let r = read(j(&good, "sha256:AB").as_bytes(), FILES_AT).unwrap();
        assert_eq!((r.version.as_str(), r.sha.as_str(), r.size, r.notes.as_str()), ("9.1.0", "ab", 5, "Neu\nmehr"));
        assert_eq!(r.url, good);
        // foreign address, no checksum: only the page is offered
        assert!(read(j("https://example.org/Setup.exe", "sha256:AB").as_bytes(), FILES_AT).unwrap().url.is_empty());
        assert!(read(j(&good, "").as_bytes(), FILES_AT).unwrap().url.is_empty());
        assert!(read(br#"{"message":"Not Found"}"#, FILES_AT).is_err());
        assert!(read(b"<html>", FILES_AT).is_err());
    }
}
