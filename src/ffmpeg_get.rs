//! FFmpeg: where it is, and how it comes onto a computer that does not have it yet. It is not part of
//! Schnittwerk; on a click its own finished build is fetched from GitHub, checked and put aside for
//! Schnittwerk alone.

use crate::update::{curl, download, why};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

const ASK: &str = "https://api.github.com/repos/GyanD/codexffmpeg/releases/latest";
const FILES_AT: &str = "https://github.com/GyanD/codexffmpeg/releases/download/";
/// what is shown before the click
pub const ABOUT: &str = "Kostenloses Programm unter der Lizenz GPL 3. Es kommt als fertiger Windows-Bau von gyan.dev über GitHub (etwa 75 MB zu laden, danach etwa 450 MB auf der Festplatte) und wird nur für Schnittwerk abgelegt. Am übrigen Windows ändert sich nichts.";

static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);
static WORKS: AtomicBool = AtomicBool::new(false);

fn exe(n: &str) -> String {
    format!("{n}{}", std::env::consts::EXE_SUFFIX)
}
fn local() -> PathBuf {
    std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir())
}
/// our own copy
pub fn folder() -> PathBuf {
    local().join("Schnittwerk").join("ffmpeg")
}
fn places() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    v.extend(std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)));
    v.push(folder());
    // installed with winget while this program runs or by a Windows that does not tell the path
    let w = local().join("Microsoft").join("WinGet");
    v.push(w.join("Links"));
    let under = |d: &Path, name: &str| -> Vec<PathBuf> { std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with(name)).map(|e| e.path()).collect() };
    for p in under(&w.join("Packages"), "gyan.ffmpeg") {
        v.extend(under(&p, "ffmpeg").into_iter().map(|d| d.join("bin")));
    }
    if cfg!(windows) {
        v.push("C:\\ffmpeg\\bin".into());
        v.push("C:\\Program Files\\ffmpeg\\bin".into());
    }
    v
}
/// full path of ffmpeg or ffprobe; the bare name when it is nowhere
pub fn path(name: &str) -> PathBuf {
    if let Some(d) = &*DIR.read().unwrap() {
        return d.join(exe(name));
    }
    let Some(d) = places().into_iter().find(|d| d.join(exe("ffmpeg")).is_file() && d.join(exe("ffprobe")).is_file()) else { return name.into() };
    let p = d.join(exe(name));
    *DIR.write().unwrap() = Some(d);
    p
}
/// true once FFmpeg has been seen running
pub fn works() -> bool {
    WORKS.load(Ordering::Relaxed)
}
pub fn look() -> bool {
    let ok = crate::media::ffmpeg_available();
    if !ok {
        *DIR.write().unwrap() = None;
    }
    WORKS.store(ok, Ordering::Relaxed);
    ok
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum State {
    #[default]
    Idle,
    /// what happens, how far (None = unknown)
    Work(String, Option<f32>, Instant),
    Ready,
    Failed(String),
}
#[derive(Default, Clone)]
pub struct Getter {
    pub state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}
impl Getter {
    pub fn get(&self) -> State {
        self.state.lock().unwrap().clone()
    }
    pub fn busy(&self) -> bool {
        matches!(*self.state.lock().unwrap(), State::Work(..))
    }
    pub fn stopping(&self) -> bool {
        self.busy() && self.stop.load(Ordering::Relaxed)
    }
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn start(&self) {
        if self.busy() {
            return;
        }
        self.stop.store(false, Ordering::Relaxed);
        let begin = Instant::now();
        *self.state.lock().unwrap() = State::Work("Fragt bei GitHub nach …".into(), None, begin);
        let me = self.clone();
        std::thread::spawn(move || {
            let say = |t: String, k: Option<f32>| *me.state.lock().unwrap() = State::Work(t, k, begin);
            let r = get(&me.stop, &say);
            *me.state.lock().unwrap() = match r {
                Ok(()) => State::Ready,
                Err(_) if me.stop.load(Ordering::Relaxed) => State::Idle,
                Err(e) => State::Failed(e),
            };
        });
    }
}

struct Pack {
    name: String,
    url: String,
    size: u64,
    sha: String,
}
/// the small archive first; the other one for an old Windows that cannot open it
fn packs(json: &[u8], at: &str) -> Vec<Pack> {
    let v: serde_json::Value = serde_json::from_slice(json).unwrap_or_default();
    let mut l: Vec<Pack> = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            let (name, url, size) = (a["name"].as_str()?, a["browser_download_url"].as_str()?, a["size"].as_u64()?);
            let sha = a["digest"].as_str()?.strip_prefix("sha256:")?;
            let fits = name.ends_with("-full_build.7z") || name.ends_with("-full_build.zip");
            // only from that page, a size that makes sense, a name without a path
            (fits && url.starts_with(at) && size < 600_000_000 && !name.contains(['/', '\\', ':'])).then(|| Pack { name: name.into(), url: url.into(), size, sha: sha.to_lowercase() })
        })
        .collect();
    l.sort_by_key(|p| p.size);
    l
}

/// asks, loads, unpacks, tries
pub fn get(stop: &AtomicBool, say: &dyn Fn(String, Option<f32>)) -> Result<(), String> {
    let test = std::env::var("SCHNITTWERK_FFMPEG_URL").ok().filter(|u| u.starts_with("http://127.0.0.1:"));
    let o = curl(test.as_deref().unwrap_or(ASK)).args(["--max-time", "20"]).output().map_err(|e| format!("Der Abruf ist nicht möglich: {e}"))?;
    if !o.status.success() {
        return Err(why(o.status.code()));
    }
    let list = packs(&o.stdout, test.as_deref().unwrap_or(FILES_AT));
    if list.is_empty() {
        return Err("Auf der Seite von FFmpeg liegt gerade kein passendes Archiv. Bitte später noch einmal versuchen.".into());
    }
    let dir = folder();
    let work = dir.with_file_name("ffmpeg.neu");
    let wipe = || drop(std::fs::remove_dir_all(&work));
    let mut last = String::new();
    for p in &list {
        wipe();
        std::fs::create_dir_all(&work).map_err(|e| format!("Der Ordner {} lässt sich nicht anlegen: {e}", work.display()))?;
        let r = one(p, &work, stop, say);
        match r {
            Ok(()) => {
                // files in use (a film is being read with an older copy) stay where they are
                let _ = std::fs::remove_dir_all(&dir);
                let r = std::fs::rename(&work, &dir).map_err(|e| format!("FFmpeg ließ sich nicht einsetzen: {e}"));
                wipe();
                r?;
                *DIR.write().unwrap() = None;
                return if look() { Ok(()) } else { Err("FFmpeg ist geladen, startet auf diesem Rechner aber nicht. Möglicherweise blockiert es ein Virenschutz.".into()) };
            }
            Err(e) => {
                wipe();
                if stop.load(Ordering::Relaxed) {
                    return Err(e);
                }
                last = e;
            }
        }
    }
    Err(last)
}
fn one(p: &Pack, work: &Path, stop: &AtomicBool, say: &dyn Fn(String, Option<f32>)) -> Result<(), String> {
    let file = work.join(&p.name);
    let mb = |n: u64| n as f64 / 1e6;
    download(&p.url, p.size, &p.sha, &file, stop, &|n| say(format!("FFmpeg wird geladen: {:.0} von {:.0} MB", mb(n), mb(p.size)), Some(n as f32 / p.size.max(1) as f32)))?;
    say("FFmpeg wird ausgepackt …".into(), None);
    // Windows' own tar opens both kinds; only what is needed comes out
    let tar = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())).join("System32").join("tar.exe");
    let mut c = crate::media::hidden(&tar);
    c.arg("-xf").arg(&file).args(["--strip-components", "1", "*/bin/ffmpeg.exe", "*/bin/ffprobe.exe", "*/LICENSE"]).current_dir(work);
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let mut c = c.spawn().map_err(|e| format!("Das Auspacken ist nicht möglich: {e}"))?;
    crate::tie::tie(&c);
    let ok = loop {
        if let Some(s) = c.try_wait().map_err(|e| e.to_string())? {
            break s.success();
        }
        if stop.load(Ordering::Relaxed) {
            let _ = c.kill();
            let _ = c.wait();
            return Err("Abgebrochen.".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let _ = std::fs::remove_file(&file);
    for n in ["ffmpeg", "ffprobe"] {
        std::fs::rename(work.join("bin").join(exe(n)), work.join(exe(n))).map_err(|_| if ok { "Im Archiv fehlen Dateien.".to_string() } else { "Das Archiv ließ sich nicht auspacken. Ist noch Platz auf dem Laufwerk?".into() })?;
    }
    let _ = std::fs::remove_dir(work.join("bin"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picks_the_right_archives() {
        let a = |n: &str, at: &str, s: u64| format!(r#"{{"name":"{n}","size":{s},"digest":"sha256:AB","browser_download_url":"{at}9.1/{n}"}}"#);
        let j = format!(r#"{{"assets":[{},{},{},{},{}]}}"#, a("ffmpeg-9.1-full_build.zip", FILES_AT, 264), a("ffmpeg-9.1-full_build.7z", FILES_AT, 75), a("ffmpeg-9.1-full_build-shared.7z", FILES_AT, 62), a("x-full_build.7z", "https://example.org/", 1), a("ffmpeg-9.1-essentials_build.7z", FILES_AT, 36));
        let l = packs(j.as_bytes(), FILES_AT);
        assert_eq!(l.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["ffmpeg-9.1-full_build.7z", "ffmpeg-9.1-full_build.zip"]);
        assert_eq!(l[0].sha, "ab");
        assert!(packs(b"<html>", FILES_AT).is_empty());
    }
    /// needs the stand-in for GitHub and an empty LOCALAPPDATA (see tools)
    #[test]
    #[ignore]
    fn fetches_and_starts() {
        assert!(!look());
        let r = get(&AtomicBool::new(false), &|t, k| println!("{t} {k:?}"));
        println!("Ergebnis {r:?} {}", path("ffmpeg").display());
        assert!(r.is_ok() && works() && path("ffmpeg").starts_with(folder()));
        let left: Vec<_> = std::fs::read_dir(folder()).unwrap().flatten().map(|e| e.file_name()).collect();
        println!("{left:?}");
    }
    #[test]
    fn finds_what_is_installed() {
        let p = path("ffprobe");
        assert!(p.is_absolute() && p.is_file(), "{}", p.display());
    }
}
