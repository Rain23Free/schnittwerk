#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Schnittwerk – video editing, color, effects, audio and delivery.

mod actions;
mod cmd_more;
mod cmd_view;
mod extras;
mod extras_ui;
mod menus;
mod page_photo;
mod app;
mod audio;
mod color;
mod color_match;
mod commands;
mod dialogs;
mod edit_ops;
mod export;
mod imgops;
mod media;
mod model;
mod multicam;
mod pages_audio;
mod pages_color;
mod pages_edit;
mod process;
mod render;
mod subtitles;
mod sync;
mod timeline_ui;
mod tools;
mod viewer;
mod widgets;

use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot: Option<PathBuf> = None;
    let mut open: Option<PathBuf> = None;
    let mut page_arg: Option<String> = None;
    let mut render_out: Option<PathBuf> = None;
    let mut inputs: Vec<PathBuf> = vec![];
    let mut multicam = false;
    let mut cuts: Vec<(i64, usize)> = vec![];
    let mut srt: Option<PathBuf> = None;
    let mut burn_tc = false;
    let mut show_menu: Option<usize> = None;
    let mut start_actions: Vec<String> = vec![];
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--screenshot" && i + 1 < args.len() {
            screenshot = Some(PathBuf::from(&args[i + 1]));
            i += 2;
            continue;
        }
        if args[i] == "--page" && i + 1 < args.len() {
            page_arg = Some(args[i + 1].to_lowercase());
            i += 2;
            continue;
        }
        if args[i] == "--menu" && i + 1 < args.len() {
            show_menu = args[i + 1].parse::<usize>().ok();
            i += 2;
            continue;
        }
        if args[i] == "--action" && i + 1 < args.len() {
            start_actions.push(args[i + 1].clone());
            i += 2;
            continue;
        }
        if args[i] == "--srt" && i + 1 < args.len() {
            srt = Some(PathBuf::from(&args[i + 1]));
            i += 2;
            continue;
        }
        if args[i] == "--burn-tc" {
            burn_tc = true;
            i += 1;
            continue;
        }
        if args[i] == "--multicam" {
            multicam = true;
            i += 1;
            continue;
        }
        if args[i] == "--cut-angle" && i + 1 < args.len() {
            if let Some((f, a)) = args[i + 1].split_once(':') {
                if let (Ok(f), Ok(a)) = (f.parse(), a.parse::<usize>()) {
                    cuts.push((f, a.saturating_sub(1)));
                }
            }
            i += 2;
            continue;
        }
        if args[i] == "--render" && i + 1 < args.len() {
            render_out = Some(PathBuf::from(&args[i + 1]));
            i += 2;
            continue;
        }
        if !args[i].starts_with("--") {
            let p = PathBuf::from(&args[i]);
            let p = std::path::absolute(&p).unwrap_or(p);
            if p.extension().is_some_and(|e| e == "swproj") {
                open = Some(p);
            } else {
                inputs.push(p);
            }
        }
        i += 1;
    }
    if let Some(out) = render_out {
        std::process::exit(headless_render(open, inputs, out, multicam, cuts, srt, burn_tc));
    }
    let mut vp = egui::ViewportBuilder::default().with_inner_size([1600.0, 920.0]).with_min_inner_size([1000.0, 600.0]).with_title("Schnittwerk");
    if screenshot.is_some() {
        vp = vp.with_active(false);
        #[cfg(windows)]
        {
            vp = vp.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport: vp, ..Default::default() };
    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        options.event_loop_builder = Some(Box::new(|b| {
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    options.run_and_return = false;
    eframe::run_native(
        "Schnittwerk",
        options,
        Box::new(move |cc| {
            let mut app = app::App::new(cc, screenshot);
            if let Some(p) = page_arg.as_deref() {
                app.page = match p {
                    "medien" => app::Page::Media,
                    "foto" => app::Page::Photo,
                    "schnitt" | "ausschneiden" => app::Page::Cut,
                    "effekte" => app::Page::Fx,
                    "farbe" => app::Page::Color,
                    "ton" => app::Page::Audio,
                    "ausgabe" | "export" => app::Page::Deliver,
                    _ => app::Page::Edit,
                };
                if let Some(id) = app.project.timelines.first().and_then(|t| {
                    let ph = t.playhead;
                    t.video.first().and_then(|tr| tr.clips.iter().find(|c| c.start <= ph && c.end() > ph).map(|c| c.id))
                }) {
                    app.sel.insert(id);
                }
            }
            if let Some(p) = open {
                app.load_project(p);
            }
            if !inputs.is_empty() {
                app.import_files(inputs);
            }
            // test aids: open a menu / run actions by name at start
            app.x.show_menu = show_menu;
            for n in &start_actions {
                if let Some(a) = actions::Action::ALL.iter().find(|a| format!("{a:?}").eq_ignore_ascii_case(n)) {
                    app.queue.push(*a);
                }
            }
            Ok(Box::new(app))
        }),
    )
}

/// Renders a project (or the example project plus the given media files, appended
/// to the timeline) into `out` without opening a window. Prints progress lines.
#[allow(clippy::too_many_arguments)]
fn headless_render(open: Option<PathBuf>, inputs: Vec<PathBuf>, out: PathBuf, multicam: bool, cuts: Vec<(i64, usize)>, srt: Option<PathBuf>, burn_tc: bool) -> i32 {
    use model::*;
    let mut p = match &open {
        Some(path) => match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|s| serde_json::from_str::<Project>(&s).map_err(|e| e.to_string())) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("Projekt konnte nicht geöffnet werden: {e}");
                return 2;
            }
        },
        None if multicam => {
            model::Project::new("Mehrkamera-Test")
        }
        None => app::demo_project(),
    };
    if multicam {
        let mut ids = vec![];
        let mut envs = vec![];
        for f in &inputs {
            let path = f.to_string_lossy().to_string();
            let Ok(mut m) = media::probe(&path) else {
                eprintln!("Import fehlgeschlagen: {path}");
                return 3;
            };
            m.id = p.id();
            ids.push(m.id);
            let Some(buf) = media::decode_audio(&path) else {
                eprintln!("Ton nicht lesbar: {path}");
                return 3;
            };
            envs.push(sync::onset_envelope(&buf));
            p.media.push(m);
        }
        let mut offs = vec![(0.0, 1.0)];
        for e in envs.iter().skip(1) {
            let o = sync::find_offset(&envs[0], e);
            println!("Versatz: {:+.3} s (Sicherheit {:.2})", o.0, o.1);
            offs.push(o);
        }
        let (n, sel) = multicam::build_multicam_in(&mut p, &ids, "Mehrkamera 1", &offs, 1, 0, 0, 0);
        println!("Mehrkamera-Clip mit {n} Winkeln, {} Clips eingefügt", sel.len());
        let fps = p.fps();
        for (f, a) in cuts {
            let tl = p.timeline_mut().unwrap();
            let mut next = 1_000_000;
            let mut idf = || {
                next += 1;
                next
            };
            let only: std::collections::HashSet<_> = tl.video[0].clips.iter().map(|c| c.id).collect();
            edit_ops::split_at(tl, f, fps, &mut idf, Some(&only));
            for c in tl.video[0].clips.iter_mut().filter(|c| c.start >= f) {
                c.angle = a;
            }
        }
        p.next_id = p.next_id.max(2_000_000);
    }
    let inputs = if multicam { vec![] } else { inputs };
    for f in inputs {
        println!("Importiere {}", f.display());
        match media::probe(&f.to_string_lossy()) {
            Ok(mut m) => {
                m.id = p.id();
                m.bin = 1;
                let id = m.id;
                p.media.push(m);
                let end = p.timeline().map(|t| t.end()).unwrap_or(0);
                if let Err(e) = edit_ops::edit_media(&mut p, id, edit_ops::EditMode::Overwrite, 0, 0, Some(end)) {
                    eprintln!("Konnte nicht in die Timeline legen: {e}");
                }
            }
            Err(e) => {
                eprintln!("Import fehlgeschlagen: {e}");
                return 3;
            }
        }
    }
    let mut has_srt = false;
    if let Some(f) = srt {
        let fps = p.fps();
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        let items = model::parse_srt(&text);
        println!("{} Untertitel gelesen", items.len());
        for (a, b, t) in items {
            let id = p.id();
            p.timeline_mut().unwrap().subtitles.push(model::Subtitle { id, start: (a * fps).round() as i64, end: (b * fps).round() as i64, text: t });
        }
        has_srt = true;
    }
    let ext = out.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "swproj" {
        if let Some(t) = p.timeline_mut() {
            t.playhead = 60;
        }
        return match serde_json::to_string_pretty(&p).map_err(|e| e.to_string()).and_then(|s| std::fs::write(&out, s).map_err(|e| e.to_string())) {
            Ok(()) => {
                println!("Projekt gespeichert: {}", out.display());
                0
            }
            Err(e) => {
                eprintln!("Speichern fehlgeschlagen: {e}");
                1
            }
        };
    }
    let format = RenderFormat::ALL.iter().copied().find(|f| f.ext() == ext).unwrap_or(RenderFormat::Mp4H264);
    let mut s = p.render.clone();
    s.format = format;
    s.file_name = out.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Ausgabe".into());
    s.location = out.parent().filter(|d| !d.as_os_str().is_empty()).map(|d| d.to_string_lossy().to_string()).unwrap_or_else(|| ".".into());
    s.fps = p.settings.fps;
    s.export_video = format.has_video();
    s.export_audio = format.has_audio();
    s.burn_subtitles = has_srt;
    s.export_srt = has_srt;
    s.burn_timecode = burn_tc;
    s.burn_clipname = burn_tc;
    let job = RenderJob { id: p.id(), timeline: p.current_timeline, settings: s, status: JobStatus::Queued, progress: 0.0, message: String::new(), output: String::new() };
    let rj = export::start_job(p, job, media::AudioCache::new());
    let mut last = -1i64;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let g = rj.progress.lock().unwrap();
        let pct = (g.frac * 100.0) as i64;
        if pct / 10 != last / 10 {
            println!("{}: {} %  ({}/{} Bilder)", g.stage, pct, g.frames_done, g.frames_total);
            last = pct;
        }
        if g.done {
            if let Some(e) = &g.error {
                eprintln!("Fehler: {e}");
                return 1;
            }
            println!("Fertig: {}", g.output);
            return 0;
        }
    }
}
