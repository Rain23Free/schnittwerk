//! Runs the whole program without a window: every command on every page, random clicks and keys.
use crate::actions::Action;
use crate::app::*;
use crate::model::*;
use egui::{pos2, vec2, Event, Pos2, RawInput, Rect};
use std::hash::{Hash, Hasher};
use std::sync::Once;

const SIZE: egui::Vec2 = vec2(1500.0, 860.0);

pub struct Rig {
    pub ctx: egui::Context,
    pub app: App,
    pub t: f64,
}
pub fn rig(name: &str) -> Rig {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        crate::dlg::set_headless();
        let d = std::env::temp_dir().join(format!("schnittwerk-selbsttest-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Schnittwerk")).unwrap();
        std::fs::write(d.join("Schnittwerk/einstellungen.json"), r#"{"audio_enabled":false,"open_last":false,"autosave_minutes":0}"#).unwrap();
        std::env::set_var("APPDATA", &d);
    });
    let ctx = egui::Context::default();
    let mut app = App::new(&ctx, None);
    assert!(!app.prefs.audio_enabled, "der Selbsttest darf keine Tongeraete oeffnen");
    app.prefs.autosave_minutes = 0;
    app.play_res = 4;
    app.project = demo_project();
    // every test has its own project file
    app.project_path = Some(projects_dir().join(format!("{name}.swproj")));
    app.after_project_switch();
    app.project_path = Some(projects_dir().join(format!("{name}.swproj")));
    app.project.render.location = data_dir().join(name).to_string_lossy().to_string();
    let mut r = Rig { ctx, app, t: 0.0 };
    r.frame(vec![]);
    r.frame(vec![]);
    r
}
/// text by its content – writing out every glyph would take most of the test's time
fn shape_hash(s: &egui::Shape, h: &mut impl Hasher) {
    match s {
        egui::Shape::Vec(v) => v.iter().for_each(|s| shape_hash(s, h)),
        egui::Shape::Text(t) => (t.galley.text(), format!("{:?}{:?}", t.pos, t.override_text_color)).hash(h),
        egui::Shape::Mesh(m) => (m.vertices.len(), m.vertices.first().map(|v| format!("{v:?}")), m.vertices.last().map(|v| format!("{v:?}")), format!("{:?}", m.texture_id)).hash(h),
        s => format!("{s:?}").hash(h),
    }
}
impl Rig {
    pub fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        self.t += 1.0 / 30.0;
        let modifiers = events.iter().rev().find_map(|e| if let Event::Key { modifiers, .. } | Event::PointerButton { modifiers, .. } = e { Some(*modifiers) } else { None }).unwrap_or_default();
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(self.t), events, modifiers, ..Default::default() };
        let app = &mut self.app;
        self.ctx.run(input, |c| app.tick(c))
    }
    fn look(&mut self) -> u64 {
        let o = self.frame(vec![]);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        o.shapes.iter().for_each(|s| shape_hash(&s.shape, &mut h));
        h.finish()
    }
    pub fn click(&mut self, p: Pos2, button: egui::PointerButton, modifiers: egui::Modifiers) {
        self.frame(vec![Event::PointerMoved(p)]);
        self.frame(vec![Event::PointerButton { pos: p, button, pressed: true, modifiers }]);
        self.frame(vec![Event::PointerButton { pos: p, button, pressed: false, modifiers }]);
    }
    pub fn drag(&mut self, a: Pos2, b: Pos2) {
        let m = egui::Modifiers::default();
        self.frame(vec![Event::PointerMoved(a)]);
        self.frame(vec![Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers: m }]);
        for i in 1..=4 {
            self.frame(vec![Event::PointerMoved(a + (b - a) * (i as f32 / 4.0))]);
        }
        self.frame(vec![Event::PointerButton { pos: b, button: egui::PointerButton::Primary, pressed: false, modifiers: m }]);
    }
    fn close(&mut self) {
        self.app.dialog = None;
        self.app.x.dlg = None;
        self.app.x.strip = None;
        self.app.cinema = false;
        if let Some(t) = self.app.x.task.take() {
            t.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.app.stop();
    }
    /// things that must always hold
    fn check(&self, what: &str) {
        let p = &self.app.project;
        let mut ids = std::collections::HashSet::new();
        for t in &p.timelines {
            for (k, tr) in t.video.iter().chain(&t.audio).enumerate() {
                for c in &tr.clips {
                    assert!(c.duration > 0 && c.start >= 0, "{what}: Clip {} mit Start {} und Laenge {}", c.name, c.start, c.duration);
                    assert!(ids.insert((t.id, c.id)), "{what}: Clipnummer doppelt ({} in {}, Spur {k})", c.name, t.name);
                    assert!(p.media(c.media).is_some(), "{what}: Clip {} ohne Medium", c.name);
                    assert!(!c.grade.nodes.is_empty(), "{what}: Clip ohne Node");
                    assert!(c.speed.is_finite() && c.speed > 0.0, "{what}: Tempo {}", c.speed);
                }
            }
            assert!(t.playhead >= 0, "{what}: Playhead {}", t.playhead);
        }
        assert!(p.timeline().is_some(), "{what}: keine Timeline");
    }
}

/// all commands on one page; returns the ones that did not visibly do anything
fn all_actions(page: Page, state: usize) -> Vec<String> {
    // four independent parts at the same time
    let parts: Vec<_> = (0..4).map(|k| std::thread::spawn(move || action_part(page, state, k))).collect();
    parts.into_iter().flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
}
fn action_part(page: Page, state: usize, part: usize) -> Vec<String> {
    let mut silent = vec![];
    let mut r = rig(&format!("alle-{page:?}-{state}-{part}"));
    for a in Action::ALL.iter().skip(part).step_by(4) {
        if matches!(a, Action::Quit) {
            continue;
        }
        r.close();
        if state < 2 {
            r.app.project = demo_project();
        } else {
            r.app.project = Project::new("Leer");
        }
        r.app.color.snaps.clear();
        r.app.page = page;
        r.app.sel.clear();
        r.app.sel_media = r.app.project.media.iter().take((state == 0) as usize).map(|m| m.id).collect();
        r.app.tex_keys.clear();
        r.app.color.target = Default::default();
        if state == 0 {
            // a clip with sound and one with picture are selected
            let ids: Vec<Id> = r.app.tl().video.iter().take(1).chain(r.app.tl().audio.iter().take(1)).filter_map(|t| t.clips.last().map(|c| c.id)).collect();
            r.app.sel = ids.into_iter().collect();
        }
        r.app.toast = None;
        r.frame(vec![]);
        r.look();
        let before = r.look();
        let hash = project_hash(&r.app.project);
        let n = r.app.log.len();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            r.app.queue.push(*a);
            r.frame(vec![]);
            r.frame(vec![]);
            r.look()
        }));
        match res {
            Err(_) => panic!("{page:?}/{state}: Absturz bei „{}“", a.name()),
            Ok(after) => {
                if after == before && r.app.log.len() == n && project_hash(&r.app.project) == hash {
                    silent.push(a.name().to_string());
                }
            }
        }
        if !matches!(a, Action::CloseProject | Action::CloseTimeline) {
            r.check(a.name());
        }
    }
    r.close();
    silent
}
macro_rules! pages {
    ($($n:ident, $p:ident, $s:expr;)*) => { $(
        #[test]
        fn $n() {
            let s = all_actions(Page::$p, $s);
            assert!(s.is_empty(), "ohne sichtbare Reaktion ({} Befehle): {s:#?}", s.len());
        }
    )* };
}
pages! {
    commands_media, Media, 0; commands_photo, Photo, 0; commands_cut, Cut, 0; commands_edit, Edit, 0;
    commands_fx, Fx, 0; commands_color, Color, 0; commands_audio, Audio, 0; commands_deliver, Deliver, 0;
    commands_edit_nothing_selected, Edit, 1; commands_color_nothing_selected, Color, 1;
    commands_edit_empty, Edit, 2; commands_color_empty, Color, 2; commands_fx_empty, Fx, 2; commands_audio_empty, Audio, 2;
}

/// random clicks, drags, wheels and keys; the same seed always does the same
fn monkey(page: Page, seed: u64) {
    let mut s = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    let mut rnd = move |n: u64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) % n
    };
    let mut r = rig(&format!("affe-{page:?}-{seed}"));
    r.app.page = page;
    let keys = [egui::Key::Space, egui::Key::B, egui::Key::I, egui::Key::O, egui::Key::Delete, egui::Key::Backspace, egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::Escape, egui::Key::Enter, egui::Key::M, egui::Key::N, egui::Key::J, egui::Key::K, egui::Key::L, egui::Key::S, egui::Key::X, egui::Key::V, egui::Key::C, egui::Key::Z, egui::Key::Home, egui::Key::End];
    let mut last = String::new();
    for i in 0..700 {
        let p = pos2(rnd(1500) as f32, rnd(860) as f32);
        let q = pos2(rnd(1500) as f32, rnd(860) as f32);
        let m = egui::Modifiers { ctrl: rnd(6) == 0, command: false, shift: rnd(6) == 0, alt: rnd(10) == 0, mac_cmd: false };
        let m = egui::Modifiers { command: m.ctrl, ..m };
        let k = rnd(12);
        last = format!("{page:?}/{seed} Schritt {i}, Art {k}, {p:?} -> {q:?}, {m:?}, vorher {last}").chars().take(400).collect();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match k {
            0..=4 => r.click(p, egui::PointerButton::Primary, m),
            5 => r.click(p, egui::PointerButton::Secondary, m),
            6 | 7 => r.drag(p, q),
            8 => {
                let key = keys[rnd(keys.len() as u64) as usize];
                r.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: m }]);
                r.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: m }]);
            }
            9 => {
                r.frame(vec![Event::PointerMoved(p), Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: vec2(0.0, rnd(7) as f32 - 3.0), modifiers: m }]);
            }
            10 => {
                r.frame(vec![Event::Text("7ä ".into())]);
            }
            _ => {
                let a = [Action::Undo, Action::Redo][rnd(2) as usize];
                r.app.queue.push(a);
                r.frame(vec![]);
            }
        }));
        assert!(res.is_ok(), "Absturz: {last}");
        r.check(&last);
        if i % 40 == 39 {
            r.close();
            r.app.page = page;
        }
    }
    r.close();
}
macro_rules! monkeys {
    ($($n:ident, $p:ident;)*) => { $(
        #[test]
        fn $n() {
            // SW_AFFE=start value for other sequences
            let s: u64 = std::env::var("SW_AFFE").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
            monkey(Page::$p, s);
        }
    )* };
}
monkeys! { monkey_media, Media; monkey_photo, Photo; monkey_cut, Cut; monkey_edit, Edit; monkey_fx, Fx; monkey_color, Color; monkey_audio, Audio; monkey_deliver, Deliver; }

// ------------------------------------------------------------ export
fn sh(name: &str, args: &[&str]) -> Vec<u8> {
    let o = crate::media::ffmpeg_cmd(name).args(args).output().expect("FFmpeg fehlt");
    assert!(o.status.success(), "{name} {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}
/// writes a file through the real exporter and returns its path
fn export(p: &Project, s: RenderSettings) -> Result<String, String> {
    let _ = std::fs::create_dir_all(&s.location);
    let job = RenderJob { id: 1, timeline: p.current_timeline, settings: s, status: JobStatus::Queued, progress: 0.0, message: String::new(), output: String::new() };
    let cache = crate::media::AudioCache::new();
    let j = crate::export::start_job(p.clone(), job, cache);
    let t = std::time::Instant::now();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let g = j.progress.lock().unwrap();
        if g.done || g.error.is_some() {
            return match &g.error {
                Some(e) => Err(e.clone()),
                None => Ok(g.output.clone()),
            };
        }
        assert!(t.elapsed().as_secs() < 100, "Export haengt bei: {}", g.stage);
    }
}
fn colour_project(dir: &std::path::Path) -> Project {
    crate::dlg::set_headless();
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join("quelle.mp4").to_string_lossy().to_string();
    // left red-orange, right green, with a tone
    sh("ffmpeg", &["-v", "error", "-y", "-f", "lavfi", "-i", "color=0xc83228:s=320x360:r=25:d=2", "-f", "lavfi", "-i", "color=0x28a03c:s=320x360:r=25:d=2", "-f", "lavfi", "-i", "sine=440:r=48000:d=2", "-filter_complex", "[0][1]hstack,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709[v]", "-map", "[v]", "-map", "2", "-c:v", "libx264", "-crf", "4", "-ac", "2", "-shortest", &f]);
    let mut p = Project::new("Export");
    p.settings.width = 640;
    p.settings.height = 360;
    let mut m = crate::media::probe(&f).unwrap();
    m.id = p.id();
    p.media.push(m.clone());
    let v = crate::edit_ops::new_clip(&mut p, &m, 0, 25, 0.2);
    let a = crate::edit_ops::new_clip(&mut p, &m, 0, 25, 0.2);
    let t = p.timeline_mut().unwrap();
    t.video[0].clips.push(v);
    t.audio[0].clips.push(a);
    for (f, n) in [(0, "Anfang"), (12, "Mitte; mit = und # drin")] {
        t.markers.push(Marker { frame: f, name: n.into(), note: String::new(), color: ClipColor::Blue, duration: 0 });
    }
    p
}
fn check_file(f: &str, fmt: RenderFormat) -> Result<(), String> {
    let first = f.replace("%06d", "000000");
    let input = if f.contains("%06d") && !std::path::Path::new(&first).exists() { f.replace("%06d", "000001") } else { first };
    let info: serde_json::Value = serde_json::from_slice(&sh("ffprobe", &["-v", "error", "-show_streams", "-show_format", "-of", "json", &input])).unwrap();
    let has = |k: &str| info["streams"].as_array().unwrap().iter().any(|s| s["codec_type"] == k);
    let sound_only = matches!(fmt, RenderFormat::WavAudio | RenderFormat::Mp3Audio | RenderFormat::FlacAudio | RenderFormat::AacAudio);
    if has("audio") != fmt.has_audio() || has("video") == sound_only {
        return Err(format!("falsche Spuren: {info}"));
    }
    let single = f.contains("%06d");
    if !single {
        let d: f64 = info["format"]["duration"].as_str().unwrap_or("0").parse().unwrap();
        if (d - 1.0).abs() > 0.1 {
            return Err(format!("Dauer {d} statt 1"));
        }
    } else {
        let n = std::fs::read_dir(std::path::Path::new(f).parent().unwrap()).unwrap().count();
        if n != 25 {
            return Err(format!("{n} Einzelbilder statt 25"));
        }
    }
    if has("audio") {
        let b = sh("ffmpeg", &["-v", "error", "-i", f, "-vn", "-ac", "1", "-f", "s16le", "-"]);
        let v: Vec<f64> = b.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f64).collect();
        let rms = (v.iter().map(|x| x * x).sum::<f64>() / v.len().max(1) as f64).sqrt();
        if !(1200.0..4500.0).contains(&rms) {
            return Err(format!("Ton hat Pegel {rms:.0}"));
        }
    }
    if sound_only {
        return Ok(());
    }
    let px = sh("ffmpeg", &["-v", "error", "-i", &input, "-frames:v", "1", "-vf", "scale=640:360:in_color_matrix=bt709:flags=bicubic+accurate_rnd+full_chroma_int,format=rgb24", "-f", "rawvideo", "-"]);
    let tol = if fmt == RenderFormat::Gif { 14 } else { 5 };
    for (x, want) in [(160, [0xc8, 0x32, 0x28]), (480, [0x28, 0xa0, 0x3c])] {
        let i = (180 * 640 + x) * 3;
        let got = [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32];
        if got.iter().zip(want).any(|(a, b): (&i32, i32)| (a - b).abs() > tol) {
            return Err(format!("Farbe {got:?} statt {want:?}"));
        }
    }
    Ok(())
}
#[test]
fn every_format_is_written_correctly() {
    let dir = std::env::temp_dir().join(format!("schnittwerk-export-{}", std::process::id()));
    let p = colour_project(&dir);
    let mut jobs: Vec<(String, RenderFormat, bool)> = RenderFormat::ALL.iter().map(|f| (format!("{f:?}"), *f, false)).collect();
    for f in [RenderFormat::Mp4H264, RenderFormat::Mp4H265, RenderFormat::Mp4H265Ten, RenderFormat::MkvAv1] {
        jobs.push((format!("{f:?} Grafikkarte"), f, true));
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let bad = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((name, f, hw)) = jobs.get(i) else { return };
                let mut r = p.render.clone();
                r.format = *f;
                r.width = 640;
                r.height = 360;
                r.fps = 25.0;
                r.hardware = *hw;
                r.chapters = true;
                r.file_name = name.clone();
                r.location = dir.to_string_lossy().to_string();
                let e = export(&p, r).and_then(|f2| check_file(&f2, *f).map(|_| f2));
                match e {
                    Err(e) => bad.lock().unwrap().push(format!("{name}: {e}")),
                    Ok(f2) => {
                        if matches!(f.ext(), "mp4" | "mov" | "mkv") {
                            let c = String::from_utf8_lossy(&sh("ffprobe", &["-v", "error", "-show_chapters", "-of", "compact", &f2])).to_string();
                            if c.lines().count() != 2 || !c.contains("Mitte; mit = und # drin") && !c.contains("Mitte") {
                                bad.lock().unwrap().push(format!("{name}: Kapitel fehlen: {c}"));
                            }
                        }
                    }
                }
            });
        }
    });
    let _ = std::fs::remove_dir_all(&dir);
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "{bad:#?}");
}
#[test]
fn a_failed_export_says_so() {
    let dir = std::env::temp_dir().join(format!("schnittwerk-exportfehler-{}", std::process::id()));
    let p = colour_project(&dir);
    let mut r = p.render.clone();
    // a file where a folder should be
    r.location = dir.join("quelle.mp4").to_string_lossy().to_string();
    r.file_name = "x".into();
    let e = export(&p, r);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(e.is_err());
}
/// a character missing in the fonts shows up as an empty box
#[test]
fn every_character_can_be_drawn() {
    let r = rig("zeichen");
    let mut bad = std::collections::BTreeMap::<char, String>::new();
    for e in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten() {
        for (n, l) in std::fs::read_to_string(e.path()).unwrap_or_default().lines().enumerate() {
            if l.trim_start().starts_with("//") {
                continue;
            }
            for c in l.chars().filter(|c| !c.is_ascii() && !c.is_whitespace() && *c != '\u{feff}' && *c != '\u{fe0f}') {
                let ok = r.ctx.fonts(|f| f.has_glyph(&egui::FontId::proportional(13.0), c));
                if !ok {
                    bad.entry(c).or_insert(format!("{}:{}", e.file_name().to_string_lossy(), n + 1));
                }
            }
        }
    }
    assert!(bad.is_empty(), "diese Zeichen fehlen in den Schriften: {bad:?}");
}
/// projects of the first version still open, and nothing is lost by saving and loading
#[test]
fn projects_survive_saving() {
    let mut p = demo_project();
    let t = p.timeline_mut().unwrap();
    t.ext.master_fx.limiter = true;
    t.audio[0].ext.fx.duck_by = Some(1);
    let c = &mut t.video[0].clips[0];
    c.fx.push(Fx::new(FxKind::ALL[3]));
    c.keys.push(Keyframe { param: KeyParam::Fx(0), frame: 3, value: 0.5, ease: true, hold: false });
    c.ext.retime = 2;
    let a = serde_json::to_string(&p).unwrap();
    let b = serde_json::to_string(&serde_json::from_str::<Project>(&a).unwrap()).unwrap();
    assert_eq!(a, b);
    let old = include_str!("../tests/alt-0.1.swproj");
    let q: Project = serde_json::from_str(old).expect("Projekt der ersten Fassung laesst sich nicht oeffnen");
    assert!(q.timeline().unwrap().all_clips().count() > 0);
}
/// where does the time go? run by hand: cargo test speed_ -- --ignored --nocapture
#[test]
#[ignore]
fn speed_of_rendering() {
    let f = std::env::var("SW_FILM").expect("SW_FILM=Datei");
    let mut p = Project::new("Tempo");
    let mut m = crate::media::probe(&f).unwrap();
    m.id = p.id();
    p.media.push(m.clone());
    let c = crate::edit_ops::new_clip(&mut p, &m, 0, 200, 0.0);
    p.timeline_mut().unwrap().video[0].clips.push(c);
    let mut q = p.clone();
    let g = &mut q.timeline_mut().unwrap().video[0].clips[0].grade;
    g.nodes[0].contrast = 1.2;
    let mut n = GradeNode::new("02");
    (n.blur, n.midtone_detail, n.window.enabled, n.qualifier.enabled) = (6.0, 20.0, true, true);
    g.nodes.push(n);
    let mut n = GradeNode::new("03");
    (n.lut, n.x.zones[2][0]) = (Some("builtin:Teal & Orange".into()), 0.4);
    g.nodes.push(n);
    crate::gpu::wait_ready();
    for (name, p, card) in [("Film", &p, true), ("Film", &p, false), ("Film mit 3 Nodes", &q, true), ("Film mit 3 Nodes", &q, false), ("Beispiel", &demo_project(), true), ("Beispiel", &demo_project(), false)] {
        crate::gpu::set_enabled(card);
        let name = format!("{name}, {}", if card { "Grafikkarte" } else { "Prozessor" });
        let tl = p.timeline().unwrap();
        let r = crate::render::Renderer::new(p, 1920, 1080, Default::default());
        let mut s = crate::render::ExportSources::new(1920, 1080);
        let t = std::time::Instant::now();
        for f in 0..60 {
            std::hint::black_box(r.render_bytes(tl, f, &mut s, false));
        }
        println!("{name}: {:.1} ms je Bild", t.elapsed().as_secs_f64() * 1000.0 / 60.0);
    }
}

#[test]
fn edl_keeps_cuts_and_speed() {
    let mut r = rig("edl");
    let p = &mut r.app.project;
    *p = Project::new("E");
    let mut m = MediaItem::blank("kamera.mov", MediaKind::Video);
    m.id = p.id();
    m.path = "C:/Test/kamera.mov".into();
    m.duration = 60.0;
    p.media.push(m.clone());
    let a = crate::edit_ops::new_clip(p, &m, 0, 40, 2.0);
    let mut b = crate::edit_ops::new_clip(p, &m, 40, 50, 10.0);
    b.speed = 2.0;
    p.timeline_mut().unwrap().video[0].clips = vec![a, b];
    let s = crate::edit_ops::export_edl(p, p.timeline().unwrap());
    assert!(s.contains("M2   AX       050.0"), "{s}");
    r.app.import_edl_text(&s);
    let sig = |t: &Timeline| t.video.iter().flat_map(|t| &t.clips).map(|c| (c.start, c.duration, (c.source_in * 25.0).round() as i64, (c.speed * 10.0).round() as i64)).collect::<Vec<_>>();
    assert_eq!(r.app.project.timelines.len(), 2, "keine neue Timeline");
    assert_eq!(sig(r.app.tl()), vec![(0, 40, 50, 10), (40, 50, 250, 20)]);
}
