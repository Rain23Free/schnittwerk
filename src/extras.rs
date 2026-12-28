//! State for the extended menus: view options, edit points, memories, background tasks,
//! render cache, remote monitoring, watch folder.
use crate::app::Page;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// persistent extra preferences (stored inside einstellungen.json)
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PrefsExt {
    /// name shown to others in a common project
    pub team_name: String,
    /// where media lie on this computer (beginning of the path in the project, here)
    pub places: Vec<crate::places::Place>,
    /// compute pictures without the graphics card
    pub gpu_off: bool,
    /// ask GitHub for a newer version at the start
    pub update_check: bool,
    pub hidden_pages: Vec<Page>,
    pub hide_page_bar: bool,
    pub layouts: Vec<(String, Layout)>,
    pub keywords: Vec<String>,
    pub mixer_presets: Vec<(String, Vec<MixPreset>)>,
    pub zoom_at_mouse_off: bool,
    pub ripple_delete: bool,
    pub sync_range_secs: f32,
    pub sync_min_conf: f32,
    pub watch_folder: Option<String>,
    pub display_lut: Option<String>,
    pub input_device: String,
    pub output_device: String,
    /// 0 none, 1 smart, 2 user
    pub cache_mode: u8,
    pub photo_res: u8,
    pub fx_toolbar_off: bool,
    pub scene_threshold: f32,
    pub macros: Vec<(String, Vec<CompNode>)>,
    pub grade_presets: Vec<(String, GradeNode)>,
    pub input_monitor: u8,
    pub fx_preview_half: bool,
    pub fx_auto_connect_off: bool,
    /// Whisper model file and language for subtitles from speech
    pub speech_model: String,
    pub speech_lang: String,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Layout {
    pub panels: Vec<bool>,
    pub splits: Vec<(String, f32)>,
    pub page: Option<Page>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct MixPreset {
    pub volume_db: f32,
    pub pan: f32,
    pub eq: Eq3,
    pub dynamics: Dynamics,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EditPoint {
    pub frame: i64,
    /// 0 = out of the left clip, 1 = both (roll), 2 = in of the right clip
    pub side: u8,
}

/// a long running job with progress, text and cancel
pub struct BgTask {
    pub title: String,
    pub progress: Arc<Mutex<(f32, String)>>,
    pub cancel: Arc<AtomicBool>,
    pub done: Arc<Mutex<Option<BgResult>>>,
    pub page: Page,
}

pub enum BgResult {
    Message(String),
    Imported(Vec<std::path::PathBuf>),
    Relinked(Vec<(Id, String)>),
    Cache(Vec<(u64, usize, usize, Vec<u8>)>),
    Track(Id, usize, Vec<[f32; 3]>),
    Silence(Vec<(i64, i64)>),
    /// clip, node, file, medium
    Mask(Id, usize, String, Id),
    Exchange(crate::interchange::Import, Vec<MediaItem>),
    Subtitles(Id, Vec<(f64, f64, String)>),
    Failed(String),
}

impl BgTask {
    pub fn spawn(title: &str, page: Page, f: impl FnOnce(&dyn Fn(f32, &str), &dyn Fn() -> bool) -> BgResult + Send + 'static) -> BgTask {
        let progress = Arc::new(Mutex::new((0.0f32, String::new())));
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(Mutex::new(None));
        let (p2, c2, d2) = (progress.clone(), cancel.clone(), done.clone());
        std::thread::spawn(move || {
            let set = |f: f32, t: &str| {
                *p2.lock().unwrap() = (f, t.to_string());
            };
            let cancelled = || c2.load(Ordering::Relaxed);
            let r = f(&set, &cancelled);
            *d2.lock().unwrap() = Some(r);
        });
        BgTask { title: title.into(), progress, cancel, done, page }
    }
}

pub struct Remote {
    pub stop: Arc<AtomicBool>,
    pub frame: Arc<Mutex<Vec<u8>>>,
    pub cmds: Arc<Mutex<Vec<String>>>,
    pub addr: String,
}

pub struct ExtraState {
    pub plugins_checked: bool,
    pub vst_running: bool,
    pub ai: crate::ai_ui::AiPreview,
    pub team: Option<crate::team::Team>,
    pub service: crate::service_ui::Service,
    // view
    pub single_viewer: bool,
    pub viewer_source: bool,
    pub source_tape: bool,
    pub enhanced_viewer: bool,
    pub broadcast_safe: bool,
    pub safe_mode: u8,
    pub grid: u8,
    pub guides: u8,
    pub viewer_zoom: f32,
    pub wave_zoom: f32,
    pub show_filenames: bool,
    pub show_sync_names: bool,
    pub show_dup_frames: bool,
    pub show_handles: bool,
    pub hide_gain_line: bool,
    pub hide_sub_lane: bool,
    pub thumb_mode: u8,
    pub thumb_info: u8,
    pub thumb_size: u8,
    pub marker_hide: HashSet<ClipColor>,
    pub flag_hide: HashSet<ClipColor>,
    pub scroll_mode: u8,
    pub preview_marks: bool,
    pub spell_check: bool,
    pub eye: u8,
    pub overlay_off: bool,
    pub bypass_fx: bool,
    pub tc_mode: u8,
    pub kf_mode: u8,
    pub audio_layers: bool,
    // edit
    pub slide: bool,
    pub focus_tool: bool,
    pub range_tool: bool,
    pub edit_point: Option<EditPoint>,
    pub last_edit_point: Option<EditPoint>,
    pub ep_av: u8,
    pub sel_transitions: Option<HashSet<Id>>,
    pub mc_mode: u8,
    pub comp_clipboard: Option<CompGraph>,
    // play
    pub last_play_start: Option<i64>,
    pub stop_at: Option<i64>,
    pub return_to: Option<i64>,
    // color
    pub playheads: [i64; 4],
    pub active_ph: usize,
    pub printer_lights: bool,
    pub mem: HashMap<char, Grade>,
    pub orig_grades: HashMap<Id, Grade>,
    pub sel_still: Option<Id>,
    pub wipe: Option<i8>,
    // windows
    pub show_tc_window: bool,
    pub show_pool_window: bool,
    pub show_audio_viewer: bool,
    pub automation: u8,
    pub immersive: u8,
    // background
    pub task: Option<BgTask>,
    pub cache: HashMap<u64, (usize, usize, Arc<Vec<u8>>)>,
    pub cache_order: Vec<u64>,
    pub remote: Option<Remote>,
    pub watch_seen: HashSet<String>,
    pub watch_tick: u64,
    pub dlg: Option<XDialog>,
    pub pending: Vec<crate::actions::Action>,
    /// split edit marks: video in, video out, audio in, audio out
    pub split_marks: [Option<i64>; 4],
    pub last_vols: Vec<(Id, f32)>,
    pub burn_view: (bool, bool),
    /// open channel strip: track number, usize::MAX = sum
    pub strip: Option<usize>,
    pub last_color_clip: Option<Id>,
    /// (w, h, opts, base hash) of the last main viewer render
    pub view_params: Option<(usize, usize, crate::render::RenderOpts, u64)>,
    /// test aid: show the contents of top menu N (--menu N)
    pub show_menu: Option<usize>,
}

impl Default for ExtraState {
    fn default() -> Self {
        ExtraState {
            plugins_checked: false,
            vst_running: false,
            ai: Default::default(),
            team: None,
            service: Default::default(),
            single_viewer: false,
            viewer_source: false,
            source_tape: false,
            enhanced_viewer: false,
            broadcast_safe: false,
            safe_mode: 0,
            grid: 0,
            guides: 0,
            viewer_zoom: 0.0,
            wave_zoom: 1.0,
            show_filenames: false,
            show_sync_names: false,
            show_dup_frames: false,
            show_handles: false,
            hide_gain_line: false,
            hide_sub_lane: false,
            thumb_mode: 2,
            thumb_info: 0,
            thumb_size: 1,
            marker_hide: HashSet::new(),
            flag_hide: HashSet::new(),
            scroll_mode: 0,
            preview_marks: false,
            spell_check: true,
            eye: 0,
            overlay_off: false,
            bypass_fx: false,
            tc_mode: 0,
            kf_mode: 0,
            audio_layers: false,
            slide: false,
            focus_tool: false,
            range_tool: false,
            edit_point: None,
            last_edit_point: None,
            ep_av: 0,
            sel_transitions: None,
            mc_mode: 0,
            comp_clipboard: None,
            last_play_start: None,
            stop_at: None,
            return_to: None,
            playheads: [0; 4],
            active_ph: 0,
            printer_lights: false,
            mem: HashMap::new(),
            orig_grades: HashMap::new(),
            sel_still: None,
            wipe: None,
            show_tc_window: false,
            show_pool_window: false,
            show_audio_viewer: false,
            automation: 0,
            immersive: 0,
            task: None,
            cache: HashMap::new(),
            cache_order: vec![],
            remote: None,
            watch_seen: HashSet::new(),
            watch_tick: 0,
            dlg: None,
            pending: vec![],
            split_marks: [None; 4],
            last_vols: vec![],
            burn_view: (false, false),
            strip: None,
            last_color_clip: None,
            view_params: None,
            show_menu: None,
        }
    }
}

/// dialogs of the extended menus
pub enum XDialog {
    SmartBin { name: String, field: u8, text: String },
    Notes { text: String },
    Collab { folder: String },
    MediaManage { dest: String, mode: u8, used_only: bool },
    ConfirmRevert,
    Attributes { paste: bool, transform: bool, grade: bool, fx: bool, audio: bool, speed: bool, keys: bool },
    Duration { text: String, ripple: bool },
    TrimEditor,
    Takes,
    Voiceover { track: usize, pre: u32 },
    Silence { db: f32, min_secs: f32, pad_frames: i64 },
    Scene { threshold: f32 },
    BurnIn { tc: bool, name: bool },
    Keywords { new_kw: String },
    People { new_name: String },
    BusFormat,
    BusAssign,
    MixPresets { name: String },
    Groups,
    Patch { outputs: Vec<String>, inputs: Vec<String> },
    TestTone { freq: f32, db: f32 },
    SyncSettings,
    BatchFade,
    ClipInfo,
    FxSettings,
    Macro { name: String },
    ExtrasManager,
    CacheManager,
    Layout { name: String },
    Remote,
    RemoteRender { folder: String },
    Watch { folder: String },
    GradePreset { name: String },
    Version { name: String },
    SpeedPreset,
    Speech,
}

pub fn ext_hash(b: &[u8], salt: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    salt.hash(&mut h);
    h.finish()
}

/// Serve the latest viewer frame as JPEG to browsers on the local network.
pub fn start_remote(port: u16) -> Result<Remote, String> {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind((if crate::dlg::headless() { "127.0.0.1" } else { "0.0.0.0" }, if crate::dlg::headless() { 0 } else { port })).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let frame: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(vec![]));
    let cmds: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec![]));
    let (s2, f2, c2) = (stop.clone(), frame.clone(), cmds.clone());
    std::thread::spawn(move || {
        while !s2.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    if let Some(cmd) = path.strip_prefix("/cmd?") {
                        c2.lock().unwrap().push(cmd.to_string());
                        let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                    } else if path.starts_with("/bild") {
                        let jpg = f2.lock().unwrap().clone();
                        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", jpg.len());
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&jpg);
                    } else {
                        let page = "<!doctype html><html><head><meta charset=utf-8><title>Schnittwerk – Vorschau</title><style>body{margin:0;background:#111;color:#ccc;font-family:sans-serif;text-align:center}img{max-width:100vw;max-height:94vh}</style></head><body><img id=b src=/bild><div>Schnittwerk Vorschau im Netz &middot; Farbe: <button onclick=c('heller')>Heller</button><button onclick=c('dunkler')>Dunkler</button><button onclick=c('waermer')>W&auml;rmer</button><button onclick=c('kaelter')>K&auml;lter</button><button onclick=c('satt')>Mehr S&auml;ttigung</button><button onclick=c('blass')>Weniger S&auml;ttigung</button> &middot; <button onclick=c('zurueck')>&#9664; Clip</button><button onclick=c('play')>&#9654;/&#10074;&#10074;</button><button onclick=c('vor')>Clip &#9654;</button></div><script>function c(x){fetch('/cmd?'+x)}setInterval(function(){document.getElementById('b').src='/bild?'+Date.now()},200)</script></body></html>";
                        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", page.len());
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(page.as_bytes());
                    }
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(30)),
            }
        }
    });
    let ip = local_ip().unwrap_or_else(|| "127.0.0.1".into());
    Ok(Remote { stop, frame, cmds, addr: format!("http://{ip}:{port}") })
}

fn local_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.168.255.255:9").ok()?;
    s.local_addr().ok().map(|a| a.ip().to_string())
}

/// subtitle text checks for "Rechtschreibfehler im Viewer zeigen"
pub fn text_issues(t: &str) -> Vec<String> {
    let mut v = vec![];
    if t.contains("  ") {
        v.push("doppeltes Leerzeichen".into());
    }
    let words: Vec<String> = t.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).collect();
    for w in words.windows(2) {
        if !w[0].is_empty() && w[0] == w[1] {
            v.push(format!("Wort doppelt: „{}“", w[0]));
        }
    }
    let trimmed = t.trim();
    if let Some(c) = trimmed.chars().next() {
        if c.is_lowercase() {
            v.push("Satzanfang klein".into());
        }
    }
    for p in [" ,", " .", " !", " ?"] {
        if t.contains(p) {
            v.push("Leerzeichen vor Satzzeichen".into());
            break;
        }
    }
    v
}
