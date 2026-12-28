//! OpenFX plugins in the editor: finds them, runs each one in its own process (see ofx_host.rs)
//! and hands pictures and settings over. In the viewer nothing waits for a plugin: the picture
//! appears without the effect first and is replaced as soon as the plugin is done.
use crate::imgops::{par_rows, Img};
use crate::ofx_host::Shared;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// plugin and its settings, saved with the effect
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OfxFx {
    pub file: String,
    pub id: String,
    pub label: String,
    /// only what differs from the plugin's own defaults
    pub vals: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginInfo {
    pub file: String,
    pub id: String,
    pub label: String,
    pub group: String,
    pub about: String,
    pub cuda: bool,
    pub cpu: bool,
    pub temporal: bool,
    /// why it cannot be used
    pub error: String,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ParamDesc {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub label: String,
    pub hint: String,
    pub parent: String,
    pub secret: bool,
    pub enabled: bool,
    pub min: Vec<f64>,
    pub max: Vec<f64>,
    pub dmin: Vec<f64>,
    pub dmax: Vec<f64>,
    pub digits: f64,
    pub choices: Vec<String>,
    pub enums: Vec<String>,
    pub open: bool,
    pub mode: String,
    pub value: Value,
    pub changed: bool,
}

// ---------------------------------------------------------------- finding plugins

pub fn folders() -> Vec<PathBuf> {
    // for tests: only this folder
    if let Ok(p) = std::env::var("SW_OFX_DIR") {
        return vec![p.into()];
    }
    let mut v: Vec<PathBuf> = std::env::var("OFX_PLUGIN_PATH").map(|p| p.split(';').filter(|s| !s.is_empty()).map(PathBuf::from).collect()).unwrap_or_default();
    v.push(std::env::var("CommonProgramFiles").map(PathBuf::from).unwrap_or_else(|_| "C:\\Program Files\\Common Files".into()).join("OFX").join("Plugins"));
    v
}
static LOOKING: Mutex<Option<String>> = Mutex::new(None);
/// what the search is doing right now
pub fn looking() -> Option<String> {
    LOOKING.lock().unwrap().clone()
}
/// searches in the background; without `all` only new and changed plugins are asked
pub fn look_for_plugins(all: bool) {
    {
        let mut l = LOOKING.lock().unwrap();
        if l.is_some() {
            return;
        }
        *l = Some("Plugins werden gesucht …".into());
    }
    std::thread::spawn(move || {
        if all || needs_scan() {
            let r = scan(all, &|f, t| *LOOKING.lock().unwrap() = Some(format!("{:.0} % · {t}", f * 100.0)), &|| false);
            if let Ok((n, bad)) = r {
                say(match (n, bad) {
                    (0, 0) => "Keine OpenFX-Plugins gefunden".into(),
                    (n, 0) => format!("{n} OpenFX-Plugins gefunden (Effektbibliothek)"),
                    (n, b) => format!("{n} OpenFX-Plugins gefunden, {b} nicht nutzbar (Grund: Maus darauf halten)"),
                });
            }
        }
        *LOOKING.lock().unwrap() = None;
    });
}
fn bundles() -> Vec<PathBuf> {
    fn walk(d: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("bundle")) {
                if crate::ofx_host::binary(&p.to_string_lossy()).exists() {
                    out.push(p);
                }
            } else if depth < 4 {
                walk(&p, depth + 1, out);
            }
        }
    }
    let mut o = vec![];
    for f in folders() {
        walk(&f, 0, &mut o);
    }
    o.sort();
    o.dedup();
    o
}
fn stamp(p: &Path) -> String {
    let m = std::fs::metadata(crate::ofx_host::binary(&p.to_string_lossy())).ok();
    let t = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    format!("{}|{}|{t}|{}", p.to_string_lossy(), m.map_or(0, |m| m.len()), env!("CARGO_PKG_VERSION"))
}
fn cache_file() -> PathBuf {
    crate::app::data_dir().join("ofx-plugins.json")
}
static LIST: OnceLock<Mutex<Arc<Vec<PluginInfo>>>> = OnceLock::new();
fn list_cell() -> &'static Mutex<Arc<Vec<PluginInfo>>> {
    LIST.get_or_init(|| {
        let c: HashMap<String, Vec<PluginInfo>> = std::fs::read(cache_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut v: Vec<PluginInfo> = c.into_values().flatten().collect();
        sort(&mut v);
        Mutex::new(Arc::new(v))
    })
}
fn sort(v: &mut [PluginInfo]) {
    v.sort_by_key(|p| (!p.error.is_empty(), p.group.to_lowercase(), p.label.to_lowercase()));
}
pub fn list() -> Arc<Vec<PluginInfo>> {
    list_cell().lock().unwrap().clone()
}
/// plugins that were installed, changed or removed since the last look
pub fn needs_scan() -> bool {
    let c: HashMap<String, Vec<PluginInfo>> = std::fs::read(cache_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let b = bundles();
    b.len() != c.len() || b.iter().any(|p| !c.contains_key(&stamp(p)))
}
/// asks every new plugin what it is; `all` forgets earlier answers
pub fn scan(all: bool, set: &dyn Fn(f32, &str), cancelled: &dyn Fn() -> bool) -> Result<(usize, usize), String> {
    let old: HashMap<String, Vec<PluginInfo>> = if all { HashMap::new() } else { std::fs::read(cache_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() };
    let b = bundles();
    let mut new = HashMap::new();
    for (i, chunk) in b.chunks(4).enumerate() {
        if cancelled() {
            return Err("Abgebrochen".into());
        }
        set((i * 4) as f32 / b.len().max(1) as f32, &format!("Plugins werden befragt: {}", chunk.iter().filter_map(|p| p.file_stem()).map(|s| s.to_string_lossy().trim_end_matches(".ofx").to_string()).collect::<Vec<_>>().join(", ")));
        let r: Vec<(String, Vec<PluginInfo>)> = std::thread::scope(|s| {
            let h: Vec<_> = chunk
                .iter()
                .map(|p| {
                    let old = &old;
                    s.spawn(move || {
                        let k = stamp(p);
                        if let Some(v) = old.get(&k) {
                            return (k, v.clone());
                        }
                        (k, ask_bundle(p))
                    })
                })
                .collect();
            h.into_iter().filter_map(|t| t.join().ok()).collect()
        });
        new.extend(r);
    }
    let _ = std::fs::create_dir_all(crate::app::data_dir());
    let _ = std::fs::write(cache_file(), serde_json::to_vec_pretty(&new).unwrap_or_default());
    let mut v: Vec<PluginInfo> = new.into_values().flatten().collect();
    sort(&mut v);
    let n = v.iter().filter(|p| p.error.is_empty()).count();
    let r = (n, v.len() - n);
    *list_cell().lock().unwrap() = Arc::new(v);
    Ok(r)
}
fn ask_bundle(p: &Path) -> Vec<PluginInfo> {
    let file = p.to_string_lossy().to_string();
    let name = p.file_stem().map(|s| s.to_string_lossy().trim_end_matches(".ofx").to_string()).unwrap_or_default();
    let bad = |label: &str, e: &str| PluginInfo { file: file.clone(), label: label.into(), error: e.into(), ..Default::default() };
    let r = Proc::start(&file).and_then(|mut h| h.ask(json!({ "c": "scan" }), 60));
    match r {
        Err(e) => vec![bad(&name, &e)],
        Ok(v) => {
            let l: Vec<PluginInfo> = v["plugins"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|q| match q["error"].as_str() {
                    Some(e) => bad(&name, e),
                    None => PluginInfo { file: file.clone(), ..serde_json::from_value(q.clone()).unwrap_or_default() },
                })
                .collect();
            if l.is_empty() {
                vec![bad(&name, "Diese Ausgabe des Plugins bietet sich nur bestimmten Programmen an und meldet sich hier nicht. Oft hat der Hersteller auch eine allgemeine OpenFX-Ausgabe, die überall läuft")]
            } else {
                l
            }
        }
    }
}

// ---------------------------------------------------------------- one plugin process

struct Proc {
    child: Child,
    inp: ChildStdin,
    out: Receiver<String>,
    shm: Option<(String, Shared)>,
    made: HashMap<u64, u64>,
    gpu: bool,
}
impl Drop for Proc {
    fn drop(&mut self) {
        // closing the channel ends the process; a hanging one is stopped
        for _ in 0..20 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            if self.made.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
/// the program that contains the plugin host (tests are a different one)
pub fn host_exe() -> PathBuf {
    if let Ok(p) = std::env::var("SW_HOST_EXE") {
        return p.into();
    }
    std::env::current_exe().unwrap_or_else(|_| "Schnittwerk.exe".into())
}
impl Proc {
    fn start(file: &str) -> Result<Proc, String> {
        use std::os::windows::process::CommandExt;
        let mut child = std::process::Command::new(host_exe())
            .args(["--ofx-host", file])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("Hilfsprozess startet nicht: {e}"))?;
        let inp = child.stdin.take().ok_or("keine Verbindung")?;
        let o = child.stdout.take().ok_or("keine Verbindung")?;
        let (tx, out) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for l in std::io::BufReader::new(o).lines() {
                let Ok(l) = l else { break };
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        Ok(Proc { child, inp, out, shm: None, made: HashMap::new(), gpu: false })
    }
    fn ask(&mut self, c: Value, secs: u64) -> Result<Value, String> {
        if self.inp.write_all(format!("{c}\n").as_bytes()).and_then(|_| self.inp.flush()).is_err() {
            return Err("ist abgestürzt".into());
        }
        match self.out.recv_timeout(Duration::from_secs(secs)) {
            Ok(l) => {
                let v: Value = serde_json::from_str(&l).map_err(|_| "antwortet unverständlich")?;
                for n in v["news"].as_array().into_iter().flatten().filter_map(|n| n.as_str()) {
                    say(n.to_string());
                }
                match v["error"].as_str() {
                    Some(e) => Err(e.into()),
                    None => Ok(v),
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let _ = self.child.kill();
                Err(format!("hat {secs} Sekunden nicht geantwortet und wurde beendet"))
            }
            Err(_) => Err("ist abgestürzt".into()),
        }
    }
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

type Slot = Arc<Mutex<Option<Proc>>>;
static PROCS: OnceLock<Mutex<HashMap<(u8, String, String), Slot>>> = OnceLock::new();
fn slot(n: u8, o: &OfxFx) -> Slot {
    PROCS.get_or_init(Default::default).lock().unwrap().entry((n, o.file.clone(), o.id.clone())).or_default().clone()
}
/// ends the plugin processes of finished exports (slot 0 belongs to the viewer)
pub fn close_exports() {
    if let Some(p) = PROCS.get() {
        p.lock().unwrap().retain(|k, _| k.0 == 0);
    }
}
pub fn close_all() {
    if let Some(p) = PROCS.get() {
        p.lock().unwrap().clear();
    }
}
thread_local!(static SLOT: std::cell::Cell<u8> = const { std::cell::Cell::new(1) });
/// exports with several workers use up to two processes per plugin
pub fn set_slot(worker: usize) {
    SLOT.set(1 + (worker % 2) as u8);
}

static NEWS: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn say(t: String) {
    let mut n = NEWS.lock().unwrap();
    if n.len() < 20 && !n.contains(&t) {
        n.push(t);
    }
}
pub fn take_news() -> Vec<String> {
    std::mem::take(&mut NEWS.lock().unwrap())
}
/// problems during an export: a film without its effects must not pass as finished
static ERRORS: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub fn take_errors() -> Vec<String> {
    std::mem::take(&mut ERRORS.lock().unwrap())
}

/// where the effect sits: an instance of the plugin belongs to exactly one place
pub fn place_key(owner: u64, index: usize, o: &OfxFx) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (owner, index, &o.id).hash(&mut h);
    h.finish()
}
#[derive(Clone, Copy)]
pub struct Shot {
    pub key: u64,
    /// picture number inside the clip
    pub time: i64,
    pub len: i64,
    pub fps: f64,
    /// size of the picture compared to the project
    pub scale: f32,
}
static PARAMS: OnceLock<Mutex<HashMap<u64, Arc<Vec<ParamDesc>>>>> = OnceLock::new();
fn keep_params(key: u64, v: &Value) {
    if let Ok(p) = serde_json::from_value::<Vec<ParamDesc>>(v["params"].clone()) {
        PARAMS.get_or_init(Default::default).lock().unwrap().insert(key, Arc::new(p));
    }
}
pub fn params(key: u64) -> Option<Arc<Vec<ParamDesc>>> {
    PARAMS.get_or_init(Default::default).lock().unwrap().get(&key).cloned()
}

fn with_proc<T>(n: u8, o: &OfxFx, f: impl FnOnce(&mut Proc) -> Result<T, String>) -> Result<T, String> {
    let s = slot(n, o);
    let mut g = s.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_mut().is_none_or(|p| !p.alive()) {
        *g = None;
        if !crate::ofx_host::binary(&o.file).exists() {
            return Err("ist auf diesem Rechner nicht installiert".into());
        }
        let mut p = Proc::start(&o.file)?;
        p.ask(json!({ "c": "open", "id": o.id }), 90)?;
        *g = Some(p);
    }
    let r = f(g.as_mut().unwrap());
    if r.is_err() && !g.as_mut().unwrap().alive() {
        *g = None;
    }
    r
}
fn ensure(p: &mut Proc, o: &OfxFx, s: &Shot, w: f64, h: f64) -> Result<(), String> {
    if p.made.contains_key(&s.key) {
        return Ok(());
    }
    if p.made.len() >= 24 {
        // the longest unused instance makes room
        if let Some(k) = p.made.iter().min_by_key(|x| *x.1).map(|x| *x.0) {
            p.made.remove(&k);
            p.ask(json!({ "c": "drop", "i": k }), 30)?;
        }
    }
    let v = p.ask(json!({ "c": "make", "i": s.key, "w": w, "h": h, "fps": s.fps, "len": s.len, "v": o.vals }), 90)?;
    p.made.insert(s.key, 0);
    keep_params(s.key, &v);
    Ok(())
}

/// pictures a plugin wants to see for picture `t`
fn wanted(n: u8, o: &OfxFx, s: &Shot, w: usize, h: usize) -> Result<Vec<i64>, String> {
    let sc = s.scale.min(1.0) as f64;
    with_proc(n, o, |p| {
        ensure(p, o, s, w as f64 / sc, h as f64 / sc)?;
        let r = p.ask(json!({ "c": "frames", "i": s.key, "t": s.time, "v": o.vals }), 60)?;
        let mut v = vec![s.time];
        for c in r["ranges"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect::<Vec<_>>()).unwrap_or_default().chunks(2) {
            if let [a, b] = c {
                let (a, b) = (a.floor().max(s.time as f64 - 15.0) as i64, b.ceil().min(s.time as f64 + 15.0) as i64);
                v.extend(a..=b);
            }
        }
        v.retain(|x| *x >= 0 && *x < s.len.max(1));
        v.sort();
        v.dedup();
        if !v.contains(&s.time) {
            v.push(s.time);
        }
        Ok(v)
    })
}
fn compute(n: u8, o: &OfxFx, s: &Shot, pics: &[(i64, &Img)], live: bool) -> Result<Img, String> {
    let (w, h) = pics.iter().find(|p| p.0 == s.time).or(pics.first()).map(|p| (p.1.w, p.1.h)).ok_or("kein Bild")?;
    let size = w * h * 16;
    let sc = s.scale.min(1.0) as f64;
    with_proc(n, o, |p| {
        ensure(p, o, s, w as f64 / sc, h as f64 / sc)?;
        let need = size * (pics.len() + 1);
        if p.shm.as_ref().is_none_or(|m| m.1.len < need) {
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let name = format!("Local\\schnittwerk_{}_{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            p.shm = Some((name.clone(), Shared::create(&name, need).ok_or("bekommt nicht genug Speicher")?));
        }
        let (name, len) = {
            let m = p.shm.as_ref().unwrap();
            for (i, (_, img)) in pics.iter().enumerate() {
                if (img.w, img.h) != (w, h) {
                    return Err("Bilder verschieden groß".into());
                }
                // OpenFX counts lines from the bottom
                let dst = unsafe { std::slice::from_raw_parts_mut(m.1.ptr.add(size * (i + 1)), size) };
                crate::imgops::par_bytes(dst, w * 16, |y, row| row.copy_from_slice(bytemuck::cast_slice(&img.px[(h - 1 - y) * w..(h - y) * w])));
            }
            (m.0.clone(), m.1.len)
        };
        static TICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        p.made.insert(s.key, TICK.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let times: Vec<i64> = pics.iter().map(|p| p.0).collect();
        let c = json!({ "c": "render", "i": s.key, "w": w, "h": h, "t": s.time, "scale": sc, "times": times, "shm": name, "bytes": len, "v": o.vals, "len": s.len, "live": live });
        let r = p.ask(c, 120)?;
        p.gpu = r["gpu"].as_bool().unwrap_or(false);
        let src = unsafe { std::slice::from_raw_parts(p.shm.as_ref().unwrap().1.ptr as *const [f32; 4], w * h) };
        let mut out = Img::new(w, h);
        par_rows(&mut out, |y, row| {
            for (a, b) in row.iter_mut().zip(&src[(h - 1 - y) * w..(h - y) * w]) {
                *a = b.map(|v| if v.is_finite() { v } else { 0.0 });
            }
        });
        Ok(out)
    })
}

/// export: waits for the plugin. `other` delivers neighbouring pictures.
pub fn apply(o: &OfxFx, s: &Shot, img: &Img, other: &mut dyn FnMut(i64) -> Img) -> Option<Img> {
    let n = SLOT.get();
    let run = |other: &mut dyn FnMut(i64) -> Img| -> Result<Img, String> {
        let want = wanted(n, o, s, img.w, img.h)?;
        let extra: Vec<(i64, Img)> = want.iter().filter(|t| **t != s.time).map(|t| (*t, other(*t))).filter(|p| (p.1.w, p.1.h) == (img.w, img.h)).collect();
        let mut pics = vec![(s.time, img)];
        pics.extend(extra.iter().map(|p| (p.0, &p.1)));
        compute(n, o, s, &pics, false)
    };
    // a crash may be a coincidence: one more try with a fresh process
    let r = run(other).or_else(|e| if e.contains("abgestürzt") { run(other) } else { Err(e) });
    match r {
        Ok(i) => Some(i),
        Err(e) => {
            let t = format!("Plugin „{}“ {e}", o.label);
            let mut l = ERRORS.lock().unwrap();
            if l.len() < 20 {
                l.push(t);
            }
            None
        }
    }
}

#[derive(Default)]
struct Live {
    done: u64,
    busy: Option<std::time::Instant>,
    img: Option<Arc<Img>>,
    offs: Vec<i64>,
    err: Option<String>,
    /// settings the error belongs to
    failed: u64,
    ms: f32,
}
static LIVE: OnceLock<Mutex<HashMap<u64, Live>>> = OnceLock::new();
fn live() -> &'static Mutex<HashMap<u64, Live>> {
    LIVE.get_or_init(Default::default)
}
fn hash_img(i: &Img) -> u64 {
    let n = i.px.len().div_ceil(8).max(1);
    std::thread::scope(|s| {
        let h: Vec<_> = i
            .px
            .chunks(n)
            .map(|c| {
                s.spawn(move || {
                    let mut h = 0xcbf29ce484222325u64;
                    for p in c {
                        let (a, b) = ((p[0].to_bits() as u64) << 32 | p[1].to_bits() as u64, (p[2].to_bits() as u64) << 32 | p[3].to_bits() as u64);
                        h = (h ^ a).wrapping_mul(0x9E3779B97F4A7C15);
                        h = (h ^ b ^ (h >> 29)).wrapping_mul(0xBF58476D1CE4E5B9);
                    }
                    h
                })
            })
            .collect();
        h.into_iter().fold((i.w as u64) << 20 ^ i.h as u64, |a, t| (a.rotate_left(17) ^ t.join().unwrap_or(0)).wrapping_mul(0x94D049BB133111EB))
    })
}
fn hash_vals(o: &OfxFx) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(&o.vals).unwrap_or_default().hash(&mut h);
    h.finish()
}
/// viewer: result and whether it is final
pub fn apply_live(o: &OfxFx, s: &Shot, img: &Img, playing: bool, other: &mut dyn FnMut(i64) -> Img) -> (Option<Arc<Img>>, bool) {
    let offs = {
        let l = live().lock().unwrap();
        l.get(&s.key).map(|e| e.offs.clone()).unwrap_or_default()
    };
    let extra: Vec<(i64, Img)> = offs.iter().map(|d| s.time + d).filter(|t| *t != s.time && *t >= 0 && *t < s.len).map(|t| (t, other(t))).filter(|p| (p.1.w, p.1.h) == (img.w, img.h)).collect();
    let vals = hash_vals(o);
    let mut want = hash_img(img) ^ vals.rotate_left(9) ^ (s.time as u64).wrapping_mul(0x9E3779B1);
    for (t, i) in &extra {
        want = want.rotate_left(7) ^ hash_img(i) ^ *t as u64;
    }
    want |= 1;
    {
        let mut l = live().lock().unwrap();
        let e = l.entry(s.key).or_default();
        if e.done == want {
            if let Some(i) = &e.img {
                return (Some(i.clone()), true);
            }
        }
        if e.err.is_some() && e.failed == vals {
            return (None, true);
        }
        if e.busy.is_none() {
            e.busy = Some(std::time::Instant::now());
            let (o, s, img) = (o.clone(), *s, img.clone());
            std::thread::spawn(move || {
                let t0 = std::time::Instant::now();
                let r = wanted(0, &o, &s, img.w, img.h).and_then(|w| {
                    let need: Vec<i64> = w.iter().map(|t| t - s.time).filter(|d| *d != 0).collect();
                    let missing = need.iter().any(|d| !offs.contains(d));
                    if missing {
                        return Ok(Err(need));
                    }
                    let mut pics = vec![(s.time, &img)];
                    pics.extend(extra.iter().map(|p| (p.0, &p.1)));
                    compute(0, &o, &s, &pics, true).map(Ok)
                });
                let mut l = live().lock().unwrap();
                let e = l.entry(s.key).or_default();
                e.busy = None;
                match r {
                    Ok(Ok(i)) => {
                        e.img = Some(Arc::new(i));
                        e.done = want;
                        e.err = None;
                        e.ms = t0.elapsed().as_secs_f32() * 1000.0;
                    }
                    Ok(Err(need)) => e.offs = need,
                    Err(t) => {
                        e.failed = vals;
                        say(format!("Plugin „{}“ {t}. Das Bild wird ohne diesen Effekt gezeigt.", o.label));
                        e.err = Some(t);
                    }
                }
            });
        }
        // a few pictures' memory each: forget places that are no longer shown
        if l.len() > 40 {
            l.retain(|k, e| *k == s.key || e.busy.is_some());
        }
    }
    // quick plugins are done in the time of one picture
    let t = std::time::Instant::now();
    while t.elapsed() < Duration::from_millis(30) {
        std::thread::sleep(Duration::from_millis(1));
        let l = live().lock().unwrap();
        if let Some(e) = l.get(&s.key) {
            if e.done == want && e.img.is_some() {
                return (e.img.clone(), true);
            }
            if e.err.is_some() && e.failed == vals {
                return (None, true);
            }
        }
    }
    // while playing the last finished picture is calmer than one without the effect
    let l = live().lock().unwrap();
    let old = l.get(&s.key).and_then(|e| e.img.clone()).filter(|i| playing && (i.w, i.h) == (img.w, img.h));
    (old, false)
}

pub enum State {
    Idle,
    /// seconds since the start
    Busy(f32),
    Ready(f32),
    Error(String),
}
pub fn state(key: u64) -> State {
    let l = live().lock().unwrap();
    match l.get(&key) {
        None => State::Idle,
        Some(e) => match (&e.busy, &e.err) {
            (Some(t), _) => State::Busy(t.elapsed().as_secs_f32()),
            (_, Some(e)) => State::Error(e.clone()),
            _ if e.ms > 0.0 => State::Ready(e.ms),
            _ => State::Idle,
        },
    }
}
pub fn retry(key: u64) {
    if let Some(e) = live().lock().unwrap().get_mut(&key) {
        e.err = None;
        e.done = 0;
    }
}

/// answers to controls: place and the plugin's new settings
#[allow(clippy::type_complexity)]
static EDITS: Mutex<Vec<(u64, BTreeMap<String, Value>)>> = Mutex::new(Vec::new());
static EDITING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn editing() -> bool {
    EDITING.load(std::sync::atomic::Ordering::Relaxed) > 0
}
pub fn take_edits() -> Vec<(u64, BTreeMap<String, Value>)> {
    std::mem::take(&mut EDITS.lock().unwrap())
}
/// tells the plugin about a changed control or a pressed button (some then change other controls);
/// with neither, only the list of controls is fetched
pub fn edit(o: &OfxFx, s: Shot, size: (f64, f64), change: Value, press: &str) {
    let (o, press) = (o.clone(), press.to_string());
    EDITING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::thread::spawn(move || {
        let ask = change.as_object().is_some_and(|m| !m.is_empty()) || !press.is_empty();
        let r = with_proc(0, &o, |p| {
            ensure(p, &o, &s, size.0, size.1)?;
            if !ask {
                return Ok(None);
            }
            // a window of the plugin may stay open for a while
            let v = p.ask(json!({ "c": "edit", "i": s.key, "v": change, "press": press, "t": s.time }), 900)?;
            keep_params(s.key, &v);
            Ok(Some(v))
        });
        match r {
            Ok(Some(v)) => {
                let l: Vec<ParamDesc> = serde_json::from_value(v["params"].clone()).unwrap_or_default();
                let mut m = BTreeMap::new();
                for p in l {
                    if (p.changed || o.vals.contains_key(&p.name)) && !p.value.is_null() {
                        m.insert(p.name, p.value);
                    }
                }
                EDITS.lock().unwrap().push((s.key, m));
            }
            Ok(None) => {}
            Err(e) => {
                let mut l = live().lock().unwrap();
                let x = l.entry(s.key).or_default();
                x.failed = hash_vals(&o);
                say(format!("Plugin „{}“ {e}", o.label));
                x.err = Some(e);
            }
        }
        EDITING.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    });
}
