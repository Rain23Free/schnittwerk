//! Main application state, menus, page bar, shortcuts, playback clock, undo, storage.
use crate::actions::{Action, Shortcut};
use crate::audio::{AudioEngine, Mixer, Recorder};
use crate::color::ScopeKind;
use crate::edit_ops::{self, EditMode};
use crate::export::RunningJob;
use crate::imgops::Img;
use crate::media::{AudioCache, FrameService, ThumbService};
use crate::model::*;
use egui::{Color32, Context, Key, RichText};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

pub const ACCENT: Color32 = Color32::from_rgb(240, 138, 36);
pub const PLAYHEAD: Color32 = Color32::from_rgb(232, 66, 63);
pub const BG0: Color32 = Color32::from_rgb(20, 20, 23);
pub const BG1: Color32 = Color32::from_rgb(30, 30, 34);
pub const BG2: Color32 = Color32::from_rgb(40, 40, 45);
pub const BG3: Color32 = Color32::from_rgb(52, 52, 58);
pub const TXT: Color32 = Color32::from_rgb(200, 200, 205);
pub const TXT_DIM: Color32 = Color32::from_rgb(130, 130, 138);

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Hash)]
pub enum Page {
    Media,
    Photo,
    Cut,
    Edit,
    Fx,
    Color,
    Audio,
    Deliver,
}
impl Page {
    pub const ALL: [Page; 8] = [Page::Media, Page::Photo, Page::Cut, Page::Edit, Page::Fx, Page::Color, Page::Audio, Page::Deliver];
    pub fn name(self) -> &'static str {
        match self {
            Page::Media => "Medien",
            Page::Photo => "Foto",
            Page::Cut => "Schnitt",
            Page::Edit => "Edit",
            Page::Fx => "Effekte",
            Page::Color => "Farbe",
            Page::Audio => "Ton",
            Page::Deliver => "Ausgabe",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Trim,
    Dynamic,
    Blade,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub autosave_minutes: u32,
    pub open_last: bool,
    pub ui_scale: f32,
    pub show_thumbs: bool,
    pub show_waveforms: bool,
    pub audio_enabled: bool,
    pub last_project: Option<String>,
    pub favorites: Vec<String>,
    pub keymap: HashMap<String, Option<Shortcut>>,
    pub loop_default: bool,
    pub tooltips: bool,
    pub stop_at_end: bool,
    pub cache_folder: String,
    pub use_proxies: bool,
    pub x: crate::extras::PrefsExt,
}
impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            autosave_minutes: 5,
            open_last: true,
            ui_scale: 1.0,
            show_thumbs: true,
            show_waveforms: true,
            audio_enabled: true,
            last_project: None,
            favorites: vec![],
            keymap: HashMap::new(),
            loop_default: false,
            tooltips: true,
            stop_at_end: true,
            cache_folder: data_dir().join("Cache").to_string_lossy().to_string(),
            use_proxies: true,
            x: crate::extras::PrefsExt::default(),
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var("APPDATA").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    base.join("Schnittwerk")
}
pub fn projects_dir() -> PathBuf {
    data_dir().join("Projekte")
}

pub struct Play {
    pub rate: f64,
    pub start: Instant,
    pub start_pos: f64,
    pub source: bool,
    pub in_out: Option<(i64, i64)>,
    pub audio: bool,
}

#[derive(Default)]
pub struct SourceView {
    pub media: Option<Id>,
    pub pos: f64,
}

#[derive(Clone)]
pub struct TlView {
    pub ppf: f32,
    pub scroll: f32,
    pub vscroll: f32,
}
impl Default for TlView {
    fn default() -> Self {
        TlView { ppf: 4.0, scroll: 0.0, vscroll: 0.0 }
    }
}

#[derive(Clone)]
pub enum Drag {
    None,
    Scrub,
    Move { grab: i64, track_kind: TrackKind, grab_track: usize, orig: Vec<(Id, i64, TrackKind, usize)>, delta: i64, tdelta: i64 },
    Trim { id: Id, left: bool, ripple: bool, orig: Clip, others: Vec<(Id, i64)>, linked: Vec<Clip>, roll: Vec<Clip> },
    Fade { id: Id, left: bool },
    Rubber { origin: egui::Pos2, add: bool },
    TransLen { id: Id, out: bool },
    Volume { id: Id, orig: f32, key: Option<i64> },
}

#[derive(Clone)]
pub enum DragItem {
    Media(Vec<Id>),
    Fx(FxKind),
    Plugin(Box<crate::ofx::PluginInfo>),
    Transition(TransitionKind),
    Title(TitleKind),
    Generator(GeneratorKind),
    Still(Id),
}

pub enum Dialog {
    ProjectManager { selected: Option<String>, search: String, new_name: String, rename: Option<(String, String)> },
    ProjectSettings { tab: usize, draft: ProjectSettings },
    Preferences { tab: usize },
    Keyboard { search: String, capturing: Option<Action> },
    Speed { clip: Id, pct: f64, reverse: bool, freeze: bool, ripple: bool },
    GoTo { text: String },
    NewTimeline { name: String, v: usize, a: usize, from_selection: bool },
    Rename { what: RenameTarget, text: String },
    Marker { frame: i64, clip: Option<Id>, name: String, note: String, color: ClipColor },
    About,
    Manual { section: usize },
    History,
    Normalize { target_db: f32 },
    Console,
    Message { title: String, text: String },
    ConfirmQuit,
    QuickExport { preset: usize, loud: bool },
}

#[derive(Clone)]
pub enum RenameTarget {
    Clip(Id),
    Media(Id),
    Bin(Id),
    Timeline(Id),
    Track(TrackKind, usize),
    GradeNode(Id, usize),
    GradeGroup(Id),
    CompNode(Id, Id),
    Still(Id),
}

pub struct ColorState {
    pub node: usize,
    pub palette: usize,
    pub wheel_mode: usize,
    pub curve_ch: usize,
    pub scope: ScopeKind,
    pub show_scope: bool,
    pub split: bool,
    pub left_tab: usize,
    pub lut_search: String,
    pub sizing_mode: usize,
    pub target: crate::grade_ui::GradeTarget,
    pub hue_curve: usize,
    pub pick: crate::grade_ui::Pick,
    /// animated clips: (clip, grade at the playhead at the start of the frame, frame in the clip)
    pub snaps: Vec<(Id, Grade, i64)>,
}

pub struct FxState {
    pub selected: Option<Id>,
    pub connecting: Option<(Id, bool, usize)>,
    pub view_node: bool,
    pub pan: egui::Vec2,
}

pub struct App {
    pub project: Project,
    pub project_path: Option<PathBuf>,
    pub prefs: Prefs,
    pub page: Page,
    pub frames: Arc<FrameService>,
    pub thumbs: Arc<ThumbService>,
    pub audio_cache: Arc<AudioCache>,
    pub engine: AudioEngine,
    pub play: Option<Play>,
    pub source: SourceView,
    pub sel: HashSet<Id>,
    pub sel_media: HashSet<Id>,
    pub sel_marker: Option<i64>,
    pub current_bin: Id,
    pub tool: Tool,
    pub snapping: bool,
    pub linked_sel: bool,
    pub looping: bool,
    pub safe_area: bool,
    pub cinema: bool,
    pub fullscreen: bool,
    pub play_res: usize,
    pub views: HashMap<String, TlView>,
    pub drag: Drag,
    pub target_v: usize,
    pub target_a: usize,
    // panels
    pub show_pool: bool,
    pub show_fx_lib: bool,
    pub show_edit_index: bool,
    pub show_subtitles: bool,
    pub show_inspector: bool,
    pub show_inspector_audio: bool,
    pub show_mixer: bool,
    pub show_mixer_audio: bool,
    pub show_metadata: bool,
    pub show_source: bool,
    pub show_scopes_win: bool,
    pub pool_list_view: bool,
    pub pool_search: String,
    pub fx_search: String,
    pub cut_left_tab: usize,
    pub edit_left_tab: usize,
    pub inspector_tab: usize,
    // textures
    pub tex: HashMap<String, egui::TextureHandle>,
    pub tex_keys: HashMap<String, u64>,
    pub thumb_tex: HashMap<Id, egui::TextureHandle>,
    pub last_img: Option<Img>,
    pub scope_tick: u64,
    // misc
    pub dialog: Option<Dialog>,
    pub queue: Vec<Action>,
    pub clipboard: Vec<(TrackKind, usize, Clip)>,
    pub grade_clipboard: Option<Grade>,
    pub undo: Vec<(String, Project)>,
    pub redo: Vec<(String, Project)>,
    pub undo_base: Project,
    pub undo_hash: u64,
    pub undo_label: Option<String>,
    pub dirty: bool,
    pub last_save: Instant,
    pub toast: Option<(String, Instant)>,
    pub log: Vec<String>,
    pub color: ColorState,
    pub fx: FxState,
    pub jobs: Vec<RunningJob>,
    pub render_all: bool,
    pub recorder: Option<(Recorder, i64, usize)>,
    pub storage_dir: PathBuf,
    pub storage_sel: Option<PathBuf>,
    pub mixer_built_for: u64,
    pub mixer_audio_ready: usize,
    pub screenshot: Option<(PathBuf, u32, bool)>,
    pub frame_no: u64,
    pub busy: Option<(String, Instant)>,
    pub pending_import: Option<std::sync::mpsc::Receiver<ImportMsg>>,
    pub import_progress: (usize, usize),
    pub sync_job: Option<crate::multicam::SyncJob>,
    pub match_job: Option<crate::color_match::MatchJob>,
    pub proc_job: Option<crate::process::ProcJob>,
    pub clone_ui: Option<crate::tools::CloneUi>,
    pub proxy_job: Option<(crate::tools::ToolJob, std::sync::mpsc::Receiver<(Id, String)>)>,
    pub mc_view: bool,
    pub scene_job: Option<std::sync::mpsc::Receiver<Result<(Id, Vec<f64>), String>>>,
    pub deliver_tab: usize,
    pub edit_index_filter: String,
    pub audio_sel_track: usize,
    pub meter_hold: Vec<f32>,
    pub splits: HashMap<String, f32>,
    pub x: crate::extras::ExtraState,
    pub photo: crate::page_photo::PhotoState,
}

pub enum ImportMsg {
    Item(Result<MediaItem, String>),
    Done,
}

fn hash_bytes(b: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

pub fn project_hash(p: &Project) -> u64 {
    hash_bytes(&serde_json::to_vec(p).unwrap_or_default())
}

impl App {
    pub fn new(ctx: &Context, screenshot: Option<PathBuf>) -> Self {
        setup_style(ctx);
        let prefs: Prefs = std::fs::read_to_string(data_dir().join("einstellungen.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        ctx.set_zoom_factor(prefs.ui_scale.clamp(0.6, 2.0));
        let mut project_path = None;
        let mut project = None;
        if screenshot.is_none() && prefs.open_last {
            if let Some(lp) = &prefs.last_project {
                if let Ok(s) = std::fs::read_to_string(lp) {
                    if let Ok(p) = serde_json::from_str::<Project>(&s) {
                        project = Some(p);
                        project_path = Some(PathBuf::from(lp));
                    }
                }
            }
        }
        let project = project.unwrap_or_else(demo_project);
        let audio_on = prefs.audio_enabled && screenshot.is_none();
        let engine = AudioEngine::with_device(audio_on, &prefs.x.output_device);
        let storage_dir = PathBuf::from(dirs_videos());
        let h = project_hash(&project);
        let mut app = App {
            undo_base: project.clone(),
            project,
            project_path,
            prefs,
            page: Page::Edit,
            frames: FrameService::new(),
            thumbs: ThumbService::new(),
            audio_cache: AudioCache::new(),
            engine,
            play: None,
            source: SourceView::default(),
            sel: HashSet::new(),
            sel_media: HashSet::new(),
            sel_marker: None,
            current_bin: 1,
            tool: Tool::Select,
            snapping: true,
            linked_sel: true,
            looping: false,
            safe_area: false,
            cinema: false,
            fullscreen: false,
            play_res: 1,
            views: HashMap::new(),
            drag: Drag::None,
            target_v: 0,
            target_a: 0,
            show_pool: true,
            show_fx_lib: false,
            show_edit_index: false,
            show_subtitles: false,
            show_inspector: true,
            show_inspector_audio: false,
            show_mixer: false,
            show_mixer_audio: true,
            show_metadata: false,
            show_source: true,
            show_scopes_win: false,
            pool_list_view: false,
            pool_search: String::new(),
            fx_search: String::new(),
            cut_left_tab: 0,
            edit_left_tab: 0,
            inspector_tab: 0,
            tex: HashMap::new(),
            tex_keys: HashMap::new(),
            thumb_tex: HashMap::new(),
            last_img: None,
            scope_tick: 0,
            dialog: None,
            queue: vec![],
            clipboard: vec![],
            grade_clipboard: None,
            undo: vec![],
            redo: vec![],
            undo_hash: h,
            undo_label: None,
            dirty: false,
            last_save: Instant::now(),
            toast: None,
            log: vec![],
            color: ColorState {
                node: 0,
                palette: 0,
                wheel_mode: 0,
                curve_ch: 0,
                scope: ScopeKind::Waveform,
                show_scope: true,
                split: false,
                left_tab: 0,
                lut_search: String::new(),
                sizing_mode: 0,
                target: Default::default(),
                hue_curve: 0,
                pick: Default::default(),
                snaps: vec![],
            },
            fx: FxState { selected: None, connecting: None, view_node: false, pan: egui::Vec2::ZERO },
            jobs: vec![],
            render_all: false,
            recorder: None,
            storage_dir,
            storage_sel: None,
            mixer_built_for: 0,
            mixer_audio_ready: 0,
            screenshot: screenshot.map(|p| (p, 0, false)),
            frame_no: 0,
            busy: None,
            pending_import: None,
            import_progress: (0, 0),
            scene_job: None,
            sync_job: None,
            match_job: None,
            proc_job: None,
            clone_ui: None,
            proxy_job: None,
            mc_view: true,
            deliver_tab: 0,
            edit_index_filter: String::new(),
            audio_sel_track: 0,
            meter_hold: vec![],
            splits: HashMap::new(),
            x: crate::extras::ExtraState::default(),
            photo: crate::page_photo::PhotoState::default(),
        };
        app.looping = app.prefs.loop_default;
        if !crate::ffmpeg_get::works() {
            app.notify("Zum Lesen und Ausgeben von Videos fehlt noch FFmpeg");
            app.x.service.ffmpeg_later = true;
        }
        app
    }

    // ------------------------------------------------------------ helpers
    pub fn notify(&mut self, msg: impl Into<String>) {
        let m = msg.into();
        crate::report::said(&m);
        self.log.push(format!("{}  {}", now_string(), m));
        self.toast = Some((m, Instant::now()));
    }
    pub fn fps(&self) -> f64 {
        self.project.fps()
    }
    pub fn tl(&self) -> &Timeline {
        self.project.timeline().expect("timeline")
    }
    pub fn tlm(&mut self) -> &mut Timeline {
        self.project.timeline_mut().expect("timeline")
    }
    pub fn ensure_timeline(&mut self) {
        if self.project.timeline().is_none() {
            if let Some(t) = self.project.timelines.first() {
                self.project.current_timeline = t.id;
            } else {
                let id = self.project.new_timeline("Timeline 1");
                self.project.current_timeline = id;
            }
        }
    }
    pub fn label(&mut self, l: &str) {
        self.undo_label = Some(l.to_string());
    }
    pub fn view(&mut self, id: &str) -> TlView {
        self.views.entry(id.to_string()).or_default().clone()
    }
    pub fn set_view(&mut self, id: &str, v: TlView) {
        self.views.insert(id.to_string(), v);
    }
    /// the clip the inspector / color page works on
    pub fn current_clip(&self) -> Option<Id> {
        let tl = self.tl();
        let mut sel: Vec<&Clip> = tl.all_clips().filter(|c| self.sel.contains(&c.id)).collect();
        sel.sort_by_key(|c| c.start);
        // prefer video clips
        if let Some(c) = sel.iter().find(|c| tl.find_clip(c.id).map(|x| x.0) == Some(TrackKind::Video)) {
            return Some(c.id);
        }
        if let Some(c) = sel.first() {
            return Some(c.id);
        }
        tl.top_video_clip_at(tl.playhead).map(|c| c.id)
    }
    pub fn color_clip(&self) -> Option<Id> {
        let tl = self.tl();
        if let Some(c) = tl.top_video_clip_at(tl.playhead) {
            if self.sel.is_empty() || self.sel.contains(&c.id) {
                return Some(c.id);
            }
        }
        self.current_clip().filter(|id| tl.find_clip(*id).map(|x| x.0) == Some(TrackKind::Video))
    }
    pub fn select_clip(&mut self, id: Id, add: bool) {
        if !add {
            self.sel.clear();
        }
        let link = self.tl().clip(id).and_then(|c| c.link);
        if add && self.sel.contains(&id) {
            self.sel.remove(&id);
            return;
        }
        self.sel.insert(id);
        if self.linked_sel {
            if let Some(l) = link {
                let ids: Vec<Id> = self.tl().all_clips().filter(|c| c.link == Some(l)).map(|c| c.id).collect();
                self.sel.extend(ids);
            }
        }
    }
    pub fn shortcut_for(&self, a: Action) -> Option<Shortcut> {
        if let Some(o) = self.prefs.keymap.get(&a.id()) {
            return o.clone();
        }
        a.default_shortcut().map(|(m, k)| Shortcut { ctrl: m.contains('c'), shift: m.contains('s'), alt: m.contains('a'), key: k.to_string() })
    }
    pub fn tex_from(&mut self, ctx: &Context, name: &str, key: u64, w: usize, h: usize, rgba: &[u8]) -> egui::TextureId {
        // very large photos: the graphics card has a limit for the size of a picture
        let max = ctx.input(|i| i.max_texture_side).max(256);
        let k = w.max(h).div_ceil(max).max(1);
        let img = if k == 1 {
            egui::ColorImage::from_rgba_unmultiplied([w, h], rgba)
        } else {
            let (sw, sh) = ((w / k).max(1), (h / k).max(1));
            let mut v = Vec::with_capacity(sw * sh * 4);
            for y in 0..sh {
                for x in 0..sw {
                    let i = (y * k * w + x * k) * 4;
                    v.extend_from_slice(&rgba[i..i + 4]);
                }
            }
            egui::ColorImage::from_rgba_unmultiplied([sw, sh], &v)
        };
        if let Some(t) = self.tex.get_mut(name) {
            if self.tex_keys.get(name) != Some(&key) {
                t.set(img, egui::TextureOptions::LINEAR);
                self.tex_keys.insert(name.to_string(), key);
            }
            return t.id();
        }
        let t = ctx.load_texture(name, img, egui::TextureOptions::LINEAR);
        let id = t.id();
        self.tex.insert(name.to_string(), t);
        self.tex_keys.insert(name.to_string(), key);
        id
    }
    pub fn thumb(&mut self, ctx: &Context, m: &MediaItem) -> Option<egui::TextureId> {
        if let Some(t) = self.thumb_tex.get(&m.id) {
            return Some(t.id());
        }
        let f = match m.kind {
            MediaKind::Generator | MediaKind::Title => {
                let img = match m.kind {
                    MediaKind::Generator => crate::imgops::render_generator(m.generator.unwrap_or(GeneratorKind::SolidColor), &GeneratorSettings::default(), 160, 90, 0),
                    _ => {
                        let mut bg = Img::filled(160, 90, [0.1, 0.1, 0.12, 1.0]);
                        let mut ts = TitleSettings::default();
                        ts.text = m.title.map(|t| t.name()).unwrap_or("Titel").to_string();
                        ts.size = 0.16;
                        let t = crate::titles::render_title(TitleKind::Text, &ts, 160, 90, 50, 100);
                        crate::imgops::composite(&mut bg, &t, &Transform::default(), 1.0, 1.0);
                        bg
                    }
                };
                let f = crate::media::Frame { w: 160, h: 90, rgba: img.to_rgba8(), deep: vec![] };
                self.thumbs.set(m.id, f.clone());
                Some(Arc::new(f))
            }
            _ => self.thumbs.get(m),
        };
        let f = f?;
        let t = ctx.load_texture(format!("thumb{}", m.id), egui::ColorImage::from_rgba_unmultiplied([f.w, f.h], &f.rgba), egui::TextureOptions::LINEAR);
        let id = t.id();
        self.thumb_tex.insert(m.id, t);
        Some(id)
    }

    // ------------------------------------------------------------ storage
    pub fn save_prefs(&self) {
        // test pictures (--screenshot) never change the person's settings
        if self.screenshot.is_some() {
            return;
        }
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(s) = serde_json::to_string_pretty(&self.prefs) {
            let _ = std::fs::write(data_dir().join("einstellungen.json"), s);
        }
    }
    pub fn save_project(&mut self) {
        if self.screenshot.is_some() {
            return;
        }
        if self.x.team.as_ref().is_some_and(|t| Some(&t.file) == self.project_path.as_ref()) {
            self.team_save();
            self.last_save = Instant::now();
            self.notify("Wird mit dem gemeinsamen Projekt abgeglichen …");
            return;
        }
        let path = match &self.project_path {
            Some(p) => p.clone(),
            None => {
                let _ = std::fs::create_dir_all(projects_dir());
                let safe: String = self.project.name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
                projects_dir().join(format!("{safe}.swproj"))
            }
        };
        self.project.modified = now_string();
        match serde_json::to_string(&self.project) {
            Ok(s) => match crate::more_ui::write_project(&path, &s, Some(&crate::more_ui::backup_dir(&path))) {
                Ok(_) => {
                    self.project_path = Some(path.clone());
                    self.prefs.last_project = Some(path.to_string_lossy().to_string());
                    self.save_prefs();
                    self.dirty = false;
                    self.last_save = Instant::now();
                    self.notify(format!("Projekt „{}“ gespeichert", self.project.name));
                }
                Err(e) => self.notify(format!("Speichern fehlgeschlagen: {e}")),
            },
            Err(e) => self.notify(format!("Speichern fehlgeschlagen: {e}")),
        }
    }
    pub fn load_project(&mut self, path: PathBuf) {
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|s| serde_json::from_str::<Project>(&s).map_err(|e| e.to_string())) {
            Ok(mut p) => {
                self.team_leave();
                // in a common project the paths of the others stay in the file, see team.rs
                let mut f = crate::places::Finder::new(&self.prefs.x.places);
                let found = if p.ext.collab { 0 } else { f.local(&mut p, Some(&path), None) };
                f.learned.drain(..).for_each(|x| {
                    crate::places::add(&mut self.prefs.x.places, x);
                });
                if self.dirty {
                    self.save_project();
                }
                self.stop();
                self.color.snaps.clear();
                self.project = p;
                self.project_path = Some(path.clone());
                self.after_project_switch();
                self.prefs.last_project = Some(path.to_string_lossy().to_string());
                self.save_prefs();
                self.notify(format!("Projekt „{}“ geöffnet{}", self.project.name, if found > 0 { format!(" – {found} verschobene Mediendatei(en) am neuen Ort gefunden") } else { String::new() }));
            }
            Err(e) => self.notify(format!("Projekt konnte nicht geöffnet werden: {e}")),
        }
    }
    pub fn after_project_switch(&mut self) {
        self.ensure_timeline();
        self.sel.clear();
        self.sel_media.clear();
        self.undo.clear();
        self.redo.clear();
        self.undo_base = self.project.clone();
        self.undo_hash = project_hash(&self.project);
        self.current_bin = 1;
        self.source = SourceView::default();
        self.dirty = false;
        self.color.node = 0;
        self.fx.selected = None;
    }
    pub fn new_project(&mut self, name: &str) {
        self.team_leave();
        if self.dirty {
            self.save_project();
        }
        self.stop();
        self.color.snaps.clear();
        self.project = Project::new(name);
        self.project_path = None;
        self.after_project_switch();
        self.save_project();
    }

    // ------------------------------------------------------------ media import
    pub fn import_files(&mut self, files: Vec<PathBuf>) {
        let files: Vec<PathBuf> = files
            .into_iter()
            .flat_map(|f| {
                if f.is_dir() {
                    walk(&f)
                } else {
                    vec![f]
                }
            })
            .filter(|f| crate::media::is_media_file(&f.to_string_lossy()))
            .collect();
        // a RAW recording is one file per picture: only its first one is imported
        let raw: std::collections::HashSet<PathBuf> = files.iter().filter(|f| crate::media::ext_of(&f.to_string_lossy()) == "dng").cloned().collect();
        let single = |f: &PathBuf| crate::dng::head(&f.to_string_lossy()).is_ok_and(|h| h.fps.is_none());
        let files: Vec<PathBuf> = files.into_iter().filter(|f| !raw.contains(f) || !crate::dng::is_follower(f, &raw) || single(f)).collect();
        if files.is_empty() {
            self.notify("Keine unterstützten Mediendateien gefunden");
            return;
        }
        if !crate::ffmpeg_get::works() {
            self.x.service.show_ffmpeg = true;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.import_progress = (0, files.len());
        self.busy = Some((format!("{} Datei(en) werden importiert …", files.len()), Instant::now()));
        std::thread::spawn(move || {
            for f in files {
                let r = crate::media::probe(&f.to_string_lossy());
                let _ = tx.send(ImportMsg::Item(r));
            }
            let _ = tx.send(ImportMsg::Done);
        });
        self.pending_import = Some(rx);
    }
    fn poll_import(&mut self) {
        let Some(rx) = &self.pending_import else { return };
        let mut done = false;
        let mut items = vec![];
        while let Ok(m) = rx.try_recv() {
            match m {
                ImportMsg::Item(r) => items.push(r),
                ImportMsg::Done => done = true,
            }
        }
        for r in items {
            self.import_progress.0 += 1;
            match r {
                Ok(mut m) => {
                    if self.project.media.iter().any(|x| x.path == m.path) {
                        continue;
                    }
                    m.id = self.project.id();
                    m.bin = self.current_bin;
                    // set project fps from the first video
                    if self.project.media.iter().all(|x| x.kind != MediaKind::Video) && m.kind == MediaKind::Video && self.tl().end() == 0 {
                        let fps = (m.fps * 1000.0).round() / 1000.0;
                        if (fps - self.project.settings.fps).abs() > 0.01 && fps > 1.0 {
                            self.project.settings.fps = fps;
                            self.project.settings.playback_fps = fps;
                            self.project.render.fps = fps;
                            self.notify(format!("Projekt-Bildrate an erstes Video angepasst: {} fps", fps));
                        }
                    }
                    self.sel_media.clear();
                    self.sel_media.insert(m.id);
                    if self.source.media.is_none() {
                        self.source.media = Some(m.id);
                    }
                    self.project.media.push(m);
                }
                Err(e) => self.notify(format!("Import fehlgeschlagen: {e}")),
            }
        }
        if done {
            self.pending_import = None;
            self.busy = None;
            self.label("Medien importieren");
            self.notify(format!("{} Datei(en) importiert", self.import_progress.0));
        } else if let Some(b) = &mut self.busy {
            b.0 = format!("Import: {} von {} …", self.import_progress.0, self.import_progress.1);
        }
    }

    pub fn add_generated_media(&mut self, kind: MediaKind, g: Option<GeneratorKind>, t: Option<TitleKind>) -> Id {
        let id = self.project.id();
        let name = match (g, t) {
            (Some(g), _) => g.name().to_string(),
            (_, Some(t)) => t.name().to_string(),
            _ => "Clip".into(),
        };
        let fps = self.fps();
        let mut m = (|| MediaItem {
            id,
            name: name.clone(),
            path: String::new(),
            kind,
            bin: self.current_bin,
            duration: 5.0,
            fps,
            width: self.project.settings.width,
            height: self.project.settings.height,
            has_video: true,
            has_audio: false,
            audio_channels: 0,
            sample_rate: 0,
            codec: "Intern".into(),
            audio_codec: String::new(),
            file_size: 0,
            color: ClipColor::None,
            generator: g,
            title: t,
            mark_in: None,
            mark_out: None,
            markers: vec![],
            scene: String::new(),
            take: String::new(),
            comments: String::new(),
            keywords: String::new(),
            flagged: false,
            rating: 0,
            offline: false,
            ext: Default::default(),
            compound_timeline: None,
            multicam: false,
            proxy: None,
        })();
        m.id = id;
        m.kind = kind;
        m.generator = g;
        m.title = t;
        m.color = if kind == MediaKind::Title { ClipColor::Purple } else { ClipColor::Teal };
        self.project.media.push(m);
        id
    }

    // ------------------------------------------------------------ playback
    pub fn is_playing(&self) -> bool {
        self.play.is_some()
    }
    pub fn start_play(&mut self, rate: f64, source: bool) {
        let fps = self.fps();
        let start_pos = if source { self.source.pos } else { self.tl().playhead as f64 };
        let in_out = None;
        let mut audio = false;
        if self.engine.ok && rate.abs() <= 4.0 {
            let mixer = if source {
                self.source.media.and_then(|id| self.project.media(id).cloned()).and_then(|m| self.audio_cache.get(&m)).map(|b| Mixer::single(b, 0.0))
            } else {
                Some(Mixer::from_timeline(&self.project, self.tl(), &self.audio_cache))
            };
            if let Some(mx) = mixer {
                let mut s = self.engine.shared.lock().unwrap();
                s.mixer = mx;
                s.pos = if source { self.source.pos * crate::media::SR as f64 } else { start_pos / fps * crate::media::SR as f64 };
                s.rate = rate;
                s.playing = true;
                s.loop_range = None;
                audio = true;
            }
        }
        self.mixer_built_for = project_hash(&self.project);
        self.mixer_audio_ready = self.audio_cache.ready_count();
        if !source {
            self.x.last_play_start = Some(start_pos as i64);
        }
        self.play = Some(Play { rate, start: Instant::now(), start_pos, source, in_out, audio });
    }
    pub fn stop(&mut self) {
        if let Some(p) = &self.play {
            if !p.source {
                let f = self.tl().playhead;
                self.tlm().playhead = f;
            }
        }
        self.play = None;
        self.engine.shared.lock().unwrap().playing = false;
    }
    pub fn toggle_play(&mut self, source: bool) {
        if self.is_playing() {
            self.stop();
        } else {
            let tl = self.tl();
            if !source && tl.playhead >= tl.end() && tl.end() > 0 {
                let s = tl.mark_in.unwrap_or(0);
                self.tlm().playhead = s;
            }
            self.start_play(1.0, source);
        }
    }
    pub fn shuttle(&mut self, dir: f64) {
        let source = self.page == Page::Media || (self.page == Page::Cut && self.show_source && self.source.media.is_some()) || (self.play.as_ref().is_some_and(|p| p.source));
        let cur = self.play.as_ref().map(|p| p.rate).unwrap_or(0.0);
        let rate = if cur == 0.0 || cur.signum() != dir.signum() {
            dir
        } else {
            (cur * 2.0).clamp(-16.0, 16.0)
        };
        self.stop();
        self.start_play(rate, source);
    }
    fn tick_play(&mut self, ctx: &Context) {
        let Some(pl) = &self.play else { return };
        struct P {
            audio: bool,
            source: bool,
            start_pos: f64,
            in_out: Option<(i64, i64)>,
        }
        let p = P { audio: pl.audio, source: pl.source, start_pos: pl.start_pos, in_out: pl.in_out };
        let fps = self.fps();
        let el = pl.start.elapsed().as_secs_f64();
        let rate = pl.rate;
        let audio_pos = if p.audio && rate.abs() <= 4.0 {
            Some(self.engine.shared.lock().unwrap().pos / crate::media::SR as f64)
        } else {
            None
        };
        if p.source {
            let Some(m) = self.source.media.and_then(|id| self.project.media(id).cloned()) else {
                self.stop();
                return;
            };
            let mut pos = audio_pos.unwrap_or(p.start_pos + el * rate);
            if audio_pos.is_none() {
                pos = p.start_pos + el * rate;
            }
            let end = m.mark_out.unwrap_or(m.duration);
            if pos >= end || pos < 0.0 {
                if self.looping {
                    self.source.pos = m.mark_in.unwrap_or(0.0);
                    self.stop();
                    self.start_play(rate, true);
                    return;
                }
                self.source.pos = pos.clamp(0.0, m.duration);
                self.stop();
                return;
            }
            self.source.pos = pos;
        } else {
            let mut f = match audio_pos {
                Some(a) => a * fps,
                None => p.start_pos + el * fps * rate,
            };
            let tl = self.tl();
            let (lo, hi) = match p.in_out {
                Some(r) => r,
                None => {
                    if self.looping {
                        (tl.mark_in.unwrap_or(0), tl.mark_out.unwrap_or(tl.end()))
                    } else {
                        (0, tl.end().max(1))
                    }
                }
            };
            if f >= hi as f64 || f < 0.0 {
                if self.looping || p.in_out.is_some() && self.looping {
                    self.tlm().playhead = lo;
                    self.stop();
                    self.start_play(rate, false);
                    return;
                }
                f = f.clamp(0.0, hi as f64);
                self.tlm().playhead = f as i64;
                self.stop();
                return;
            }
            self.tlm().playhead = f.floor() as i64;
            // keep the mixer in sync with edits
            if p.audio && self.frame_no % 15 == 0 {
                let ready = self.audio_cache.ready_count();
                if ready != self.mixer_audio_ready {
                    let mx = Mixer::from_timeline(&self.project, self.tl(), &self.audio_cache);
                    let mut s = self.engine.shared.lock().unwrap();
                    let meters = s.mixer.meters.clone();
                    s.mixer = mx;
                    s.mixer.meters = meters;
                    self.mixer_audio_ready = ready;
                } else {
                    let tl = self.tl().clone();
                    self.engine.shared.lock().unwrap().mixer.update_params(&tl);
                }
            }
        }
        ctx.request_repaint();
    }

    pub fn seek(&mut self, f: i64) {
        let playing = self.play.as_ref().map(|p| (p.rate, p.source));
        let f = f.max(0);
        self.tlm().playhead = f;
        if let Some((r, false)) = playing {
            self.stop();
            self.tlm().playhead = f;
            self.start_play(r, false);
        }
    }
    pub fn seek_source(&mut self, t: f64) {
        let playing = self.play.as_ref().map(|p| (p.rate, p.source));
        self.source.pos = t.max(0.0);
        if let Some((r, true)) = playing {
            self.stop();
            self.start_play(r, true);
        }
    }

    // ------------------------------------------------------------ undo
    fn track_undo(&mut self, ctx: &Context) {
        let (pointer_down, had_events) = ctx.input(|i| (i.pointer.any_down(), !i.events.is_empty() || i.pointer.any_released()));
        if pointer_down || !(had_events || self.undo_label.is_some()) {
            return;
        }
        if matches!(self.drag, Drag::None) {
            let h = project_hash(&self.project);
            if h != self.undo_hash && self.team_guard() {
                self.undo_label = None;
                self.undo_hash = project_hash(&self.project);
                self.undo_base = self.project.clone();
                return;
            }
            if h != self.undo_hash {
                let label = self.undo_label.take().unwrap_or_else(|| "Bearbeitung".into());
                let prev = std::mem::replace(&mut self.undo_base, self.project.clone());
                self.undo.push((label, prev));
                if self.undo.len() > 200 {
                    self.undo.remove(0);
                }
                self.redo.clear();
                self.undo_hash = h;
                self.dirty = true;
            } else {
                self.undo_label = None;
            }
        }
    }
    pub fn do_undo(&mut self) {
        if let Some((label, p)) = self.undo.pop() {
            self.color.snaps.clear();
            let cur = std::mem::replace(&mut self.project, p);
            self.redo.push((label.clone(), cur));
            self.undo_base = self.project.clone();
            self.undo_hash = project_hash(&self.project);
            self.ensure_timeline();
            self.notify(format!("Rückgängig: {label}"));
            self.dirty = true;
        } else {
            self.notify("Nichts zum Rückgängigmachen");
        }
    }
    pub fn do_redo(&mut self) {
        if let Some((label, p)) = self.redo.pop() {
            self.color.snaps.clear();
            let cur = std::mem::replace(&mut self.project, p);
            self.undo.push((label.clone(), cur));
            self.undo_base = self.project.clone();
            self.undo_hash = project_hash(&self.project);
            self.ensure_timeline();
            self.notify(format!("Wiederhergestellt: {label}"));
            self.dirty = true;
        } else {
            self.notify("Nichts zum Wiederholen");
        }
    }

    // ------------------------------------------------------------ keyboard
    fn handle_keys(&mut self, ctx: &Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        if let Some(Dialog::Keyboard { capturing: Some(a), .. }) = &self.dialog {
            let a = *a;
            let ev = ctx.input(|i| i.events.clone());
            for e in ev {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = e {
                    if key == Key::Escape {
                        if let Some(Dialog::Keyboard { capturing, .. }) = &mut self.dialog {
                            *capturing = None;
                        }
                        return;
                    }
                    let sc = Shortcut { ctrl: modifiers.command, shift: modifiers.shift, alt: modifiers.alt, key: key.name().to_string() };
                    // remove from others
                    for other in Action::ALL {
                        if *other != a && self.shortcut_for(*other).as_ref() == Some(&sc) {
                            self.prefs.keymap.insert(other.id(), None);
                        }
                    }
                    self.prefs.keymap.insert(a.id(), Some(sc));
                    self.save_prefs();
                    if let Some(Dialog::Keyboard { capturing, .. }) = &mut self.dialog {
                        *capturing = None;
                    }
                    return;
                }
            }
            return;
        }
        if self.dialog.is_some() {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.dialog = None;
            }
            return;
        }
        if self.cinema && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.cinema = false;
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            if let egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } = e {
                let matches = |sc: &Shortcut| -> bool {
                    let Some(k) = sc.key() else { return false };
                    (k == key || physical_key == Some(k)) && sc.ctrl == modifiers.command && sc.shift == modifiers.shift && sc.alt == modifiers.alt
                };
                // printer lights: number keys nudge the offset on the colour page
                if self.x.printer_lights && self.page == Page::Color && !modifiers.any() {
                    let pl = match key {
                        Key::Num7 => Some((0, 1.0)),
                        Key::Num4 => Some((0, -1.0)),
                        Key::Num8 => Some((1, 1.0)),
                        Key::Num5 => Some((1, -1.0)),
                        Key::Num9 => Some((2, 1.0)),
                        Key::Num6 => Some((2, -1.0)),
                        Key::Plus | Key::Equals => Some((3, 1.0)),
                        Key::Minus => Some((3, -1.0)),
                        _ => None,
                    };
                    if let Some((ch, d)) = pl {
                        self.printer_light(ch, d, 1.0);
                        continue;
                    }
                }
                let mut hits = vec![];
                for a in Action::ALL {
                    if let Some(sc) = self.shortcut_for(*a) {
                        if matches(&sc) {
                            hits.push(*a);
                        }
                    }
                }
                // the same key can mean different things on different pages
                let hit = if hits.len() > 1 {
                    let col = crate::menus::is_color_action;
                    hits.iter().find(|a| (self.page == Page::Color) == col(**a)).or(hits.first()).cloned()
                } else {
                    hits.first().cloned()
                };
                if let Some(a) = hit {
                    self.queue.push(a);
                } else if key == Key::Delete && !modifiers.any() {
                    self.queue.push(Action::RippleDelete);
                }
            }
        }
    }

    // ------------------------------------------------------------ menus
    pub fn mi(&mut self, ui: &mut egui::Ui, a: Action) {
        let sc = self.shortcut_for(a).map(|s| s.label()).unwrap_or_default();
        if ui.add(egui::Button::new(a.name()).shortcut_text(sc)).clicked() {
            self.queue.push(a);
            ui.close();
        }
    }
    pub fn mi_check(&mut self, ui: &mut egui::Ui, a: Action, on: bool) {
        let sc = self.shortcut_for(a).map(|s| s.label()).unwrap_or_default();
        let text = format!("{} {}", if on { "✔" } else { "   " }, a.name());
        if ui.add(egui::Button::new(text).shortcut_text(sc)).clicked() {
            self.queue.push(a);
            ui.close();
        }
    }

    fn page_bar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.available_rect_before_wrap();
        let h = 44.0;
        let full = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), h));
        ui.allocate_rect(full, egui::Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(full, 0.0, BG0);
        // logo / name
        p.text(full.left_center() + egui::vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, "◈ Schnittwerk", egui::FontId::proportional(14.0), TXT);
        // page buttons
        let pages: Vec<Page> = Page::ALL.iter().cloned().filter(|p| !self.prefs.x.hidden_pages.contains(p)).collect();
        let bw = ((full.width() - 560.0) / pages.len().max(1) as f32).clamp(64.0, 104.0);
        let total = bw * pages.len() as f32;
        let x0 = full.center().x - total / 2.0;
        for (i, pg) in pages.iter().enumerate() {
            let r = egui::Rect::from_min_size(egui::pos2(x0 + i as f32 * bw, full.top()), egui::vec2(bw, h));
            let resp = ui.interact(r, ui.id().with(("page", i)), egui::Sense::click());
            let on = self.page == *pg;
            if on {
                p.rect_filled(r.shrink(3.0), 6.0, BG3);
            } else if resp.hovered() {
                p.rect_filled(r, 0.0, Color32::from_rgb(28, 28, 32));
            }
            let col = if on { ACCENT } else if resp.hovered() { TXT } else { TXT_DIM };
            draw_page_icon(&p, *pg, egui::pos2(r.center().x, r.top() + 15.0), col);
            p.text(egui::pos2(r.center().x, r.bottom() - 10.0), egui::Align2::CENTER_CENTER, pg.name(), egui::FontId::proportional(12.0), col);
            if resp.clicked() {
                self.page = *pg;
            }
            let sc = self.shortcut_for(page_action(*pg)).map(|s| format!(" ({})", s.label())).unwrap_or_default();
            resp.on_hover_text(format!("{}{}", pg.name(), sc));
        }
        // right: progress / home / settings
        let mut x = full.right() - 14.0;
        let gear = egui::Rect::from_center_size(egui::pos2(x - 10.0, full.center().y), egui::vec2(26.0, 26.0));
        let gr = ui.interact(gear, ui.id().with("gear"), egui::Sense::click());
        p.text(gear.center(), egui::Align2::CENTER_CENTER, "⚙", egui::FontId::proportional(18.0), if gr.hovered() { TXT } else { TXT_DIM });
        if gr.on_hover_text("Projekteinstellungen").clicked() {
            self.queue.push(Action::ProjectSettings);
        }
        x -= 34.0;
        let home = egui::Rect::from_center_size(egui::pos2(x - 10.0, full.center().y), egui::vec2(26.0, 26.0));
        let hr = ui.interact(home, ui.id().with("home"), egui::Sense::click());
        p.text(home.center(), egui::Align2::CENTER_CENTER, "🏠", egui::FontId::proportional(16.0), if hr.hovered() { TXT } else { TXT_DIM });
        if hr.on_hover_text("Projektmanager").clicked() {
            self.queue.push(Action::ProjectManager);
        }
        x -= 34.0;
        // status (busy / render / toast)
        let mut status: Option<(String, Option<f32>)> = None;
        if let Some((b, t)) = &self.busy {
            status = Some((b.clone(), None));
            let _ = t;
        }
        if let Some(j) = self.jobs.first() {
            let pr = j.progress.lock().unwrap();
            status = Some((format!("Rendern {:.0} %", pr.frac * 100.0), Some(pr.frac)));
        }
        if let Some((r, _, _)) = &self.recorder {
            status = Some((format!("● Aufnahme läuft  Pegel {:.0} dB", crate::audio::gain_to_db(*r.level.lock().unwrap()).max(-60.0)), None));
        }
        if let Some((txt, frac)) = status {
            let sr = egui::Rect::from_min_max(egui::pos2(x - 260.0, full.top() + 10.0), egui::pos2(x, full.bottom() - 10.0));
            p.rect_filled(sr, 3.0, BG2);
            match frac {
                Some(f) => {
                    let mut fr = sr;
                    fr.set_width(sr.width() * f);
                    p.rect_filled(fr, 3.0, ACCENT.gamma_multiply(0.6));
                }
                None => {
                    // moving bar
                    let t = ui.input(|i| i.time) as f32;
                    let w = sr.width() * 0.25;
                    let px = sr.left() + ((t * 0.8).fract()) * (sr.width() - w);
                    p.rect_filled(egui::Rect::from_min_size(egui::pos2(px, sr.top()), egui::vec2(w, sr.height())), 3.0, ACCENT.gamma_multiply(0.5));
                    ui.ctx().request_repaint();
                }
            }
            p.text(sr.center(), egui::Align2::CENTER_CENTER, txt, egui::FontId::proportional(11.0), Color32::WHITE);
            let resp = ui.interact(sr, ui.id().with("statusclick"), egui::Sense::click());
            if resp.clicked() && !self.jobs.is_empty() {
                self.page = Page::Deliver;
            }
        } else if let Some((t, at)) = &self.toast {
            if at.elapsed().as_secs_f32() < 5.0 {
                let gal = p.layout_no_wrap(t.clone(), egui::FontId::proportional(12.0), TXT);
                let r = egui::Rect::from_min_max(egui::pos2((x - gal.size().x - 16.0).max(full.center().x + total / 2.0 + 10.0), full.top() + 10.0), egui::pos2(x, full.bottom() - 10.0));
                p.rect_filled(r, 3.0, BG2);
                p.text(r.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, t, egui::FontId::proportional(12.0), TXT);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
    }

    /// toolbar under the menu: panel toggles left/right and the project name centred
    fn header_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let tog = |ui: &mut egui::Ui, on: &mut bool, label: &str| {
                let r = ui.add(egui::Button::new(RichText::new(label).size(12.0).color(if *on { ACCENT } else { TXT_DIM })).frame(false));
                if r.clicked() {
                    *on = !*on;
                }
            };
            match self.page {
                Page::Media => {
                    tog(ui, &mut self.show_pool, "▤ Medienspeicher");
                    tog(ui, &mut self.show_metadata, "ⓘ Metadaten");
                    if ui.add(egui::Button::new(RichText::new("⧉ Klonen").size(12.0).color(if self.clone_ui.is_some() { ACCENT } else { TXT_DIM })).frame(false)).on_hover_text("Kamerakarten sicher kopieren (mit Prüfung)").clicked() {
                        self.queue.push(Action::CloneMedia);
                    }
                }
                Page::Cut => {
                    for (i, t) in ["▤ Media Pool", "⇄ Übergänge", "T Titel", "✦ Effekte"].iter().enumerate() {
                        let on = self.cut_left_tab == i;
                        if ui.add(egui::Button::new(RichText::new(*t).size(12.0).color(if on { ACCENT } else { TXT_DIM })).frame(false)).clicked() {
                            self.cut_left_tab = i;
                        }
                    }
                }
                Page::Edit => {
                    tog(ui, &mut self.show_pool, "▤ Media Pool");
                    tog(ui, &mut self.show_fx_lib, "✦ Effekte");
                    tog(ui, &mut self.show_edit_index, "☰ Schnittliste");
                    if self.page == Page::Edit {
                        tog(ui, &mut self.show_subtitles, "▭ Untertitel");
                    }
                    tog(ui, &mut self.show_source, "▣ Quelle");
                }
                Page::Fx => {
                    tog(ui, &mut self.show_fx_lib, "✦ Werkzeuge");
                    tog(ui, &mut self.fx.view_node, "◉ Viewer zeigt ausgewählten Knoten");
                }
                Page::Color => {
                    for (i, t) in ["▦ Galerie", "◧ LUTs", "▤ Media Pool"].iter().enumerate() {
                        let on = self.color.left_tab == i;
                        if ui.add(egui::Button::new(RichText::new(*t).size(12.0).color(if on { ACCENT } else { TXT_DIM })).frame(false)).clicked() {
                            self.color.left_tab = i;
                        }
                    }
                }
                Page::Audio => {
                    tog(ui, &mut self.show_pool, "▤ Media Pool");
                    tog(ui, &mut self.show_mixer_audio, "≡ Mischpult");
                }
                Page::Photo => {
                    tog(ui, &mut self.photo.show_album, "▤ Album");
                    tog(ui, &mut self.photo.show_info, "ⓘ Info");
                }
                Page::Deliver => {}
            }
            let name = format!("{}{}", self.project.name, if self.dirty { " •" } else { "" });
            let tlname = self.tl().name.clone();
            self.team_badge(ui);
            self.update_badge(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                match self.page {
                    Page::Edit | Page::Cut | Page::Fx => {
                        tog(ui, &mut self.show_inspector, "Inspektor ☷");
                        if self.page == Page::Edit {
                            tog(ui, &mut self.show_metadata, "Metadaten ⓘ");
                            tog(ui, &mut self.show_mixer, "Mischpult ≡");
                        }
                    }
                    Page::Color => {
                        tog(ui, &mut self.color.show_scope, "Scopes ◫");
                    }
                    Page::Audio => {
                        tog(ui, &mut self.show_inspector_audio, "Inspektor ☷");
                    }
                    _ => {}
                }
                let avail = ui.available_width();
                ui.add_space((avail / 2.0 - 120.0).max(0.0));
                ui.label(RichText::new(format!("{name}   –   {tlname}")).size(12.5).color(TXT));
            });
        });
    }

    /// Bottom panel with a height the user can drag; `frac` of the available height by default
    pub fn bottom_split(&mut self, ui: &mut egui::Ui, id: &str, frac: f32, min: f32, fill: Color32, add: impl FnOnce(&mut App, &mut egui::Ui)) {
        let avail = ui.available_height();
        let h = *self.splits.entry(id.to_string()).or_insert((avail * frac).max(min));
        let h = h.clamp(min.min(avail - 60.0).max(40.0), (avail - 80.0).max(min.min(avail)));
        egui::TopBottomPanel::bottom(id.to_string()).exact_height(h).frame(egui::Frame::new().fill(fill)).show_inside(ui, |ui| {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.0), egui::Sense::drag());
            ui.painter().rect_filled(r, 0.0, if resp.hovered() || resp.dragged() { ACCENT.gamma_multiply(0.6) } else { BG0 });
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if resp.dragged() {
                let nh = (h - resp.drag_delta().y).clamp(min.min(avail), avail - 80.0);
                self.splits.insert(id.to_string(), nh);
            }
            add(self, ui);
        });
    }

    pub fn set_lut(&mut self, lut: Option<String>) {
        let ni = self.color.node;
        let Some(g) = self.grade_mut() else {
            self.notify(self.grade_missing());
            return;
        };
        let n = ni.min(g.nodes.len().saturating_sub(1));
        if let Some(node) = g.nodes.get_mut(n) {
            node.lut = lut;
        }
        self.label("LUT");
    }

    // ------------------------------------------------------------ edits used by buttons and actions
    pub fn do_edit(&mut self, mode: EditMode) {
        let ids: Vec<Id> = if let Some(m) = self.source.media.filter(|_| self.page != Page::Cut || self.sel_media.is_empty()) {
            vec![m]
        } else {
            let mut v: Vec<Id> = self.sel_media.iter().cloned().collect();
            v.sort();
            v
        };
        if ids.is_empty() {
            self.notify("Bitte zuerst einen Clip im Media Pool oder Quell-Viewer auswählen");
            return;
        }
        self.stop();
        let mut n = 0;
        for id in ids {
            match edit_ops::edit_media(&mut self.project, id, mode, self.target_v, self.target_a, None) {
                Ok(c) => {
                    self.sel = c.into_iter().collect();
                    n += 1;
                }
                Err(e) => {
                    self.notify(e);
                    break;
                }
            }
        }
        if n > 0 {
            self.label(mode.name());
        }
    }
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                v.extend(walk(&p));
            } else {
                v.push(p);
            }
        }
    }
    v
}

pub fn page_action(p: Page) -> Action {
    match p {
        Page::Media => Action::PageMedia,
        Page::Photo => Action::PagePhoto,
        Page::Cut => Action::PageCut,
        Page::Edit => Action::PageEdit,
        Page::Fx => Action::PageFx,
        Page::Color => Action::PageColor,
        Page::Audio => Action::PageAudio,
        Page::Deliver => Action::PageDeliver,
    }
}

pub fn draw_page_icon(p: &egui::Painter, pg: Page, c: egui::Pos2, col: Color32) {
    let s = egui::Stroke::new(1.5, col);
    use egui::{vec2, Rect};
    let frame = |w: f32, h: f32, r: f32| {
        p.rect_stroke(Rect::from_center_size(c, vec2(w, h)), r, s, egui::StrokeKind::Middle);
    };
    match pg {
        // folder
        Page::Media => {
            let pts = [(-8.0, -6.0), (-3.0, -6.0), (-1.0, -3.5), (8.0, -3.5), (8.0, 6.0), (-8.0, 6.0)];
            p.add(egui::Shape::closed_line(pts.iter().map(|q| c + vec2(q.0, q.1)).collect(), s));
        }
        // picture frame with sun and horizon
        Page::Photo => {
            frame(16.0, 13.0, 0.0);
            p.circle_filled(c + vec2(3.5, -2.5), 1.6, col);
            p.line_segment([c + vec2(-8.0, 3.0), c + vec2(8.0, 3.0)], s);
        }
        // blade line between two blocks
        Page::Cut => {
            p.rect_filled(Rect::from_center_size(c + vec2(-5.5, 0.0), vec2(6.0, 7.0)), 1.0, col);
            p.rect_filled(Rect::from_center_size(c + vec2(5.5, 0.0), vec2(6.0, 7.0)), 1.0, col);
            p.line_segment([c + vec2(0.0, -7.0), c + vec2(0.0, 7.0)], s);
        }
        // staggered clips on two tracks
        Page::Edit => {
            for (x, y, w) in [(-3.0, -3.5, 10.0), (3.0, 3.5, 10.0)] {
                p.rect_stroke(Rect::from_center_size(c + vec2(x, y), vec2(w, 5.0)), 1.0, s, egui::StrokeKind::Middle);
            }
        }
        // two overlapping layers
        Page::Fx => {
            for d in [-3.0, 3.0] {
                p.rect_stroke(Rect::from_center_size(c + vec2(d, d * 0.7), vec2(10.0, 8.0)), 2.0, s, egui::StrokeKind::Middle);
            }
        }
        // half filled disc
        Page::Color => {
            p.circle_stroke(c, 6.5, s);
            let pts = (0..=12).map(|i| {
                let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 12.0;
                c + vec2(a.cos(), a.sin()) * 6.5
            });
            p.add(egui::Shape::convex_polygon(pts.collect(), col, egui::Stroke::NONE));
        }
        // fader pair
        Page::Audio => {
            for (x, y) in [(-4.0, 2.5), (4.0, -2.5)] {
                p.line_segment([c + vec2(x, -7.0), c + vec2(x, 7.0)], s);
                p.rect_filled(Rect::from_center_size(c + vec2(x, y), vec2(6.0, 3.0)), 1.0, col);
            }
        }
        // arrow leaving a tray
        Page::Deliver => {
            p.line_segment([c + vec2(0.0, 2.0), c + vec2(0.0, -7.0)], s);
            p.line_segment([c + vec2(-3.5, -3.5), c + vec2(0.0, -7.0)], s);
            p.line_segment([c + vec2(3.5, -3.5), c + vec2(0.0, -7.0)], s);
            p.add(egui::Shape::line([(-7.0, 1.0), (-7.0, 6.0), (7.0, 6.0), (7.0, 1.0)].iter().map(|q| c + vec2(q.0, q.1)).collect(), s));
        }
    }
}

pub fn setup_style(ctx: &Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, file) in [("segoe", "C:\\Windows\\Fonts\\segoeui.ttf"), ("segoesym", "C:\\Windows\\Fonts\\seguisym.ttf")] {
        if let Ok(b) = std::fs::read(file) {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(b)));
            let fam = fonts.families.entry(egui::FontFamily::Proportional).or_default();
            if name == "segoe" {
                fam.insert(0, name.into());
            } else {
                fam.push(name.into());
            }
        }
    }
    ctx.set_fonts(fonts);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG1;
    v.window_fill = BG2;
    v.extreme_bg_color = BG0;
    v.faint_bg_color = Color32::from_rgb(34, 34, 38);
    v.widgets.noninteractive.bg_fill = BG1;
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TXT);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(48, 48, 54));
    v.widgets.inactive.bg_fill = BG3;
    v.widgets.inactive.weak_bg_fill = BG3;
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TXT);
    v.widgets.hovered.bg_fill = Color32::from_rgb(66, 66, 74);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(66, 66, 74);
    v.widgets.active.bg_fill = Color32::from_rgb(80, 80, 90);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.55);
    v.selection.stroke = egui::Stroke::new(1.0, ACCENT);
    v.hyperlink_color = ACCENT;
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(6.0, 2.0);
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(13.0));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(13.0));
        s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(11.0));
    });
}

/// A sample project with generated clips so the app is never empty.
/// Writes (once) a short generated piece of music for the example project.
fn demo_music() -> Option<String> {
    let dir = data_dir().join("Beispiel");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("beispielmusik.wav");
    if !path.exists() {
        let sr = 48000u32;
        let secs = 13.0f32;
        let n = (sr as f32 * secs) as usize;
        // C – Am – F – G, two beats per chord at 100 bpm
        let chords: [[f32; 3]; 4] = [[261.63, 329.63, 392.0], [220.0, 261.63, 329.63], [174.61, 220.0, 261.63], [196.0, 246.94, 293.66]];
        let beat = 60.0 / 100.0;
        let mut out = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f32 / sr as f32;
            let bar = (t / (beat * 4.0)) as usize;
            let ch = chords[bar % 4];
            let tb = t % beat;
            let env = (1.0 - tb / beat).powf(1.5) * 0.6 + 0.25;
            let mut l = 0.0f32;
            let mut r = 0.0f32;
            for (k, f) in ch.iter().enumerate() {
                let s = (std::f32::consts::TAU * f * t).sin() + 0.3 * (std::f32::consts::TAU * f * 2.0 * t).sin();
                let pan = k as f32 / 2.0;
                l += s * (1.0 - pan * 0.6);
                r += s * (0.4 + pan * 0.6);
            }
            // bass on the root
            let bass = (std::f32::consts::TAU * ch[0] / 2.0 * t).sin() * (1.0 - tb / beat);
            // little click on every beat
            let click = if tb < 0.01 { ((i as f32 * 12.9898).sin() * 43758.545).fract() * (1.0 - tb / 0.01) } else { 0.0 };
            l = (l * env * 0.12 + bass * 0.18 + click * 0.15).clamp(-1.0, 1.0);
            r = (r * env * 0.12 + bass * 0.18 + click * 0.15).clamp(-1.0, 1.0);
            out.push((l * 30000.0) as i16);
            out.push((r * 30000.0) as i16);
        }
        crate::media::write_wav(&path.to_string_lossy(), &out, sr).ok()?;
    }
    Some(path.to_string_lossy().to_string())
}

pub fn demo_project() -> Project {
    let mut p = Project::new("Beispielprojekt");
    let mk = |p: &mut Project, kind: MediaKind, g: Option<GeneratorKind>, t: Option<TitleKind>, name: &str, color: ClipColor| -> Id {
        let id = p.id();
        p.media.push(MediaItem {
            id,
            name: name.into(),
            path: String::new(),
            kind,
            bin: 1,
            duration: 5.0,
            fps: 25.0,
            width: 1920,
            height: 1080,
            has_video: true,
            has_audio: false,
            audio_channels: 0,
            sample_rate: 0,
            codec: "Intern".into(),
            audio_codec: String::new(),
            file_size: 0,
            color,
            generator: g,
            title: t,
            mark_in: None,
            mark_out: None,
            markers: vec![],
            scene: String::new(),
            take: String::new(),
            comments: String::new(),
            keywords: String::new(),
            flagged: false,
            rating: 0,
            offline: false,
            ext: Default::default(),
            compound_timeline: None,
            multicam: false,
            proxy: None,
        });
        id
    };
    let bars = mk(&mut p, MediaKind::Generator, Some(GeneratorKind::ColorBars), None, "Farbbalken", ClipColor::Teal);
    let grad = mk(&mut p, MediaKind::Generator, Some(GeneratorKind::Gradient), None, "Verlauf", ClipColor::Blue);
    let four = mk(&mut p, MediaKind::Generator, Some(GeneratorKind::FourColor), None, "Vierfarb-Verlauf", ClipColor::Navy);
    let title = mk(&mut p, MediaKind::Title, None, Some(TitleKind::Centered), "Titel mittig", ClipColor::Purple);
    let lower = mk(&mut p, MediaKind::Title, None, Some(TitleKind::LowerThird), "Bauchbinde", ClipColor::Violet);
    let fps = p.fps();
    let _ = fps;
    for (m, dur) in [(bars, 75), (grad, 125), (four, 125)] {
        let mi = p.media(m).cloned().unwrap();
        let start = p.timeline().unwrap().video[0].clips.iter().map(|c| c.end()).max().unwrap_or(0);
        let mut c = edit_ops::new_clip(&mut p, &mi, start, dur, 0.0);
        if m == grad {
            c.transition_in = Some(Transition { kind: TransitionKind::CrossDissolve, frames: 25 });
            c.grade.nodes[0].saturation = 1.2;
        }
        p.timeline_mut().unwrap().video[0].clips.push(c);
    }
    let id = p.id();
    p.timeline_mut().unwrap().video.push(Track::new(id, TrackKind::Video, 1));
    let tm = p.media(title).cloned().unwrap();
    let mut c = edit_ops::new_clip(&mut p, &tm, 10, 60, 0.0);
    c.fade_in = 10;
    c.fade_out = 10;
    p.timeline_mut().unwrap().video[1].clips.push(c);
    let lm = p.media(lower).cloned().unwrap();
    let c = edit_ops::new_clip(&mut p, &lm, 110, 120, 0.0);
    p.timeline_mut().unwrap().video[1].clips.push(c);
    // demo music: soft chord progression, generated once into the data folder
    if let Some(path) = demo_music() {
        let id = p.id();
        let mut mi = MediaItem::blank("Beispielmusik", MediaKind::Audio);
        mi.id = id;
        mi.path = path;
        mi.bin = 1;
        mi.duration = 13.0;
        mi.fps = 25.0;
        mi.has_video = false;
        mi.has_audio = true;
        mi.audio_channels = 2;
        mi.sample_rate = 48000;
        mi.codec = String::new();
        mi.audio_codec = "PCM".into();
        mi.color = ClipColor::Green;
        p.media.push(mi.clone());
        let mut c = edit_ops::new_clip(&mut p, &mi, 0, 325, 0.0);
        c.fade_in = 25;
        c.fade_out = 50;
        c.volume_db = -6.0;
        p.timeline_mut().unwrap().audio[0].clips.push(c);
    }
    p.timeline_mut().unwrap().markers.push(Marker { frame: 75, name: "Übergang".into(), note: String::new(), color: ClipColor::Blue, duration: 0 });
    p.timeline_mut().unwrap().playhead = 140;
    p
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
    }
}

impl App {
    /// one frame of the whole program
    pub fn tick(&mut self, ctx: &Context) {
        self.frame_no += 1;
        // screenshot mode
        if let Some((path, n, sent)) = &mut self.screenshot {
            *n += 1;
            ctx.request_repaint();
            let events = ctx.input(|i| i.events.clone());
            for e in events {
                if let egui::Event::Screenshot { image, .. } = e {
                    let img = image::RgbaImage::from_raw(image.size[0] as u32, image.size[1] as u32, image.as_raw().to_vec());
                    if let Some(img) = img {
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        let _ = img.save(&*path);
                    }
                    std::process::exit(0);
                }
            }
            if *n >= 120 && !*sent {
                *sent = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            if *n > 400 {
                std::process::exit(1);
            }
        }
        self.grade_keys_begin();
        self.poll_import();
        self.poll_jobs();
        self.poll_scenes();
        self.poll_sync();
        self.poll_match();
        self.poll_process();
        self.poll_proxies();
        self.poll_extras(ctx);
        self.tick_play(ctx);
        self.handle_keys(ctx);
        // dropped files
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.import_files(dropped);
        }
        // autosave
        if self.dirty && self.prefs.autosave_minutes > 0 && self.last_save.elapsed().as_secs() > self.prefs.autosave_minutes as u64 * 60 && self.screenshot.is_none() {
            self.save_project();
        }
        if self.frame_no % 300 == 0 {
            self.frames.gc();
        }
        if self.cinema {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ctx, |ui| {
                let r = ui.available_rect_before_wrap();
                self.timeline_viewer(ui, r, "cinema", false);
            });
        } else {
            egui::TopBottomPanel::top("menu").frame(egui::Frame::new().fill(BG0).inner_margin(egui::Margin::symmetric(6, 2))).show(ctx, |ui| self.menu_bar(ui));
            egui::TopBottomPanel::top("header").frame(egui::Frame::new().fill(BG1).inner_margin(egui::Margin::symmetric(8, 4))).show(ctx, |ui| self.header_bar(ui));
            if !self.prefs.x.hide_page_bar {
                egui::TopBottomPanel::bottom("pages").exact_height(44.0).frame(egui::Frame::new().fill(BG0)).show(ctx, |ui| self.page_bar(ui));
            }
            egui::CentralPanel::default().frame(egui::Frame::new().fill(BG0).inner_margin(egui::Margin::same(2))).show(ctx, |ui| match self.page {
                Page::Media => self.page_media(ui),
                Page::Photo => self.page_photo(ui),
                Page::Cut => self.page_cut(ui),
                Page::Edit => self.page_edit(ui),
                Page::Fx => self.page_fx(ui),
                Page::Color => self.page_color(ui),
                Page::Audio => self.page_audio(ui),
                Page::Deliver => self.page_deliver(ui),
            });
        }
        if self.show_scopes_win {
            self.scopes_window(ctx);
        }
        self.clone_window(ctx);
        self.proxy_window(ctx);
        self.proc_window(ctx);
        self.render_window(ctx);
        self.extra_windows(ctx);
        self.strip_window(ctx);
        self.dialogs(ctx);
        self.xdialogs(ctx);
        self.debug_menu(ctx);
        // dragged item ghost
        if let Some(item) = egui::DragAndDrop::payload::<DragItem>(ctx) {
            if let Some(pos) = ctx.pointer_interact_pos() {
                let txt = match &*item {
                    DragItem::Media(v) => format!("{} Clip(s)", v.len()),
                    DragItem::Fx(k) => k.name().to_string(),
                    DragItem::Plugin(p) => p.label.clone(),
                    DragItem::Transition(k) => k.name().to_string(),
                    DragItem::Title(k) => k.name().to_string(),
                    DragItem::Generator(k) => k.name().to_string(),
                    DragItem::Still(_) => "Standbild-Grade".into(),
                };
                egui::Area::new(egui::Id::new("dragghost")).fixed_pos(pos + egui::vec2(12.0, 8.0)).order(egui::Order::Tooltip).show(ctx, |ui| {
                    egui::Frame::new().fill(BG3).corner_radius(3.0).inner_margin(6.0).show(ui, |ui| {
                        ui.label(RichText::new(txt).color(Color32::WHITE));
                    });
                });
            }
            if ctx.input(|i| i.pointer.any_released()) {
                // released somewhere that did not take it
                let _ = egui::DragAndDrop::take_payload::<DragItem>(ctx);
            }
        }
        let q = std::mem::take(&mut self.queue);
        for a in q {
            self.do_action(ctx, a);
        }
        self.grade_keys_end();
        self.track_undo(ctx);
        // title
        if self.frame_no % 30 == 1 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("Schnittwerk – {}{}", self.project.name, if self.dirty { " *" } else { "" })));
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.screenshot.is_none() {
            self.team_leave();
            if self.dirty {
                self.save_project();
            }
        }
        if self.recorder.is_some() || !self.jobs.is_empty() || self.pending_import.is_some() || self.audio_cache.is_loading() > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}
