//! Per-frame upkeep and windows of the extended menus: background tasks with progress and
//! cancel, timecode / pool / audio windows, and all dialogs of XDialog.
use crate::actions::Action;
use crate::app::*;
use crate::extras::*;
use crate::model::*;
use crate::render::{RenderOpts, Renderer, ViewerSources};
use egui::{pos2, vec2, Color32, Context, Rect, RichText, Sense, Stroke, Ui};
use std::hash::{Hash, Hasher};
use std::sync::atomic::Ordering;

fn xwin(title: &str) -> egui::Window<'_> {
    egui::Window::new(title).collapsible(false).resizable(true).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
}

const MEDIA_EXT: &[&str] = &["mp4", "mov", "mxf", "mkv", "avi", "m4v", "mts", "wav", "mp3", "aac", "m4a", "flac", "jpg", "jpeg", "png", "tif", "tiff", "bmp"];

impl App {
    // ------------------------------------------------------------ upkeep
    pub fn poll_extras(&mut self, ctx: &Context) {
        // background task finished?
        let finished = self.x.task.as_ref().and_then(|t| t.done.lock().unwrap().take());
        if let Some(r) = finished {
            let title = self.x.task.take().map(|t| t.title).unwrap_or_default();
            self.finish_task(&title, r);
        } else if self.x.task.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
        // postroll / stop at
        if let Some(stop) = self.x.stop_at {
            match &self.play {
                Some(p) if !p.source => {
                    if (p.rate > 0.0 && self.tl().playhead >= stop) || (p.rate < 0.0 && self.tl().playhead <= stop) {
                        self.stop();
                        self.x.stop_at = None;
                        if let Some(r) = self.x.return_to.take() {
                            self.seek(r);
                        } else {
                            self.seek(stop);
                        }
                    }
                }
                _ => {
                    self.x.stop_at = None;
                    self.x.return_to = None;
                }
            }
        }
        // original grade memory: state of each clip when it is first shown on the Farbe page
        if self.page == Page::Color {
            if let Some(cid) = self.color_clip() {
                if self.x.last_color_clip != Some(cid) {
                    self.x.last_color_clip = Some(cid);
                    if !self.x.orig_grades.contains_key(&cid) {
                        if let Some(g) = self.tl().clip(cid).map(|c| c.grade.clone()) {
                            self.x.orig_grades.insert(cid, g);
                        }
                    }
                }
            }
        }
        // source tape: playback runs on into the next clip of the bin
        if self.x.source_tape {
            if let (Some(p), Some(mid)) = (&self.play, self.source.media) {
                if p.source && p.rate > 0.0 {
                    let dur = self.project.media(mid).map(|m| m.duration).unwrap_or(0.0);
                    if dur > 0.0 && self.source.pos >= dur - 0.05 {
                        let bin = self.project.media(mid).map(|m| m.bin).unwrap_or(0);
                        let list: Vec<Id> = self.project.media.iter().filter(|m| m.bin == bin && (m.has_video || m.has_audio)).map(|m| m.id).collect();
                        let next = list.iter().position(|x| *x == mid).and_then(|i| list.get(i + 1)).cloned();
                        let rate = p.rate;
                        self.stop();
                        if let Some(n) = next {
                            self.source.media = Some(n);
                            self.source.pos = 0.0;
                            self.start_play(rate, true);
                        } else {
                            self.notify("Alle Quellen am Stück: Ende des Bins erreicht");
                        }
                    }
                }
            }
        }
        self.link_faders();
        self.poll_remote();
        self.poll_watch();
        if self.x.task.is_none() && !self.x.pending.is_empty() {
            let p = std::mem::take(&mut self.x.pending);
            self.queue.extend(p);
        }
    }

    fn finish_task(&mut self, title: &str, r: BgResult) {
        match r {
            BgResult::Message(m) => self.notify(m),
            BgResult::Failed(e) => self.notify(format!("{title}: {e}")),
            BgResult::Imported(paths) => {
                let n = paths.len();
                if n > 0 {
                    self.import_files(paths);
                }
                self.notify(format!("{title}: {n} Datei(en) importiert"));
            }
            BgResult::Relinked(v) => {
                let n = v.len();
                for (id, path) in v {
                    if let Some(m) = self.project.media.iter_mut().find(|m| m.id == id) {
                        m.path = path;
                    }
                    self.frames.forget_image(id);
                }
                self.label("Medien verwalten");
                self.notify(format!("{title}: {n} Datei(en) kopiert und neu verknüpft"));
            }
            BgResult::Cache(v) => {
                let n = v.len();
                for (k, w, h, rgba) in v {
                    self.cache_insert(k, w, h, rgba);
                }
                self.tex_keys.clear();
                self.notify(format!("{n} Bild(er) im Render-Cache – Wiedergabe läuft jetzt flüssig"));
            }
            BgResult::Track(cid, ni, pts) => {
                let n = pts.len();
                if let Some(nd) = self.tlm().clip_mut(cid).and_then(|c| c.grade.nodes.get_mut(ni)) {
                    nd.window.track = pts;
                }
                self.label("Fenster verfolgen");
                self.notify(format!("Fenster verfolgt: {n} Bilder"));
            }
            BgResult::Silence(ranges) => {
                let fps = self.fps();
                let n = ranges.len();
                for (a, b) in ranges.into_iter().rev() {
                    self.with_tl_ids(|tl, ids| crate::edit_ops::ripple_remove(tl, a, b, fps, ids));
                }
                self.label("Stille entfernen");
                self.notify(format!("{n} stille Stelle(n) entfernt"));
            }
        }
    }

    /// linked fader groups and automation write
    fn link_faders(&mut self) {
        let now: Vec<(Id, f32, Option<u8>)> = self.tl().audio.iter().map(|t| (t.id, t.volume_db, t.ext.group)).collect();
        if self.x.last_vols.len() == now.len() && self.x.last_vols.iter().zip(&now).all(|(a, b)| a.0 == b.0) {
            let mut changes: Vec<(Id, f32, Option<u8>)> = vec![];
            for (old, n) in self.x.last_vols.iter().zip(&now) {
                let d = n.1 - old.1;
                if d.abs() > 1e-4 {
                    changes.push((n.0, d, n.2));
                }
            }
            if !changes.is_empty() {
                let changed: Vec<Id> = changes.iter().map(|c| c.0).collect();
                let tl = self.tlm();
                for (_, d, g) in &changes {
                    let Some(g) = g else { continue };
                    for t in tl.audio.iter_mut().filter(|t| t.ext.group == Some(*g) && !changed.contains(&t.id)) {
                        t.volume_db = (t.volume_db + d).clamp(-60.0, 12.0);
                    }
                }
                if self.x.automation == 2 && self.play.as_ref().is_some_and(|p| !p.source) {
                    let ph = self.tl().playhead;
                    let tl = self.tlm();
                    for (tid, _, _) in &changes {
                        if let Some(t) = tl.audio.iter_mut().find(|t| t.id == *tid) {
                            let v = t.volume_db;
                            if let Some(c) = t.clips.iter_mut().find(|c| ph >= c.start && ph < c.end()) {
                                c.edit_value(KeyParam::Volume, ph, v);
                            }
                        }
                    }
                }
            }
        }
        self.x.last_vols = self.tl().audio.iter().map(|t| (t.id, t.volume_db)).collect();
    }

    fn poll_remote(&mut self) {
        let Some(rm) = &self.x.remote else { return };
        let cmds: Vec<String> = std::mem::take(&mut *rm.cmds.lock().unwrap());
        if self.frame_no % 12 == 0 {
            if let Some(img) = &self.last_img {
                let small = if img.w > 960 { img.resized(960, (960 * img.h / img.w.max(1)).max(2)) } else { img.clone() };
                let rgba = small.to_rgba8();
                let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
                let mut buf = vec![];
                if image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 72).encode(&rgb, small.w as u32, small.h as u32, image::ExtendedColorType::Rgb8).is_ok() {
                    *rm.frame.lock().unwrap() = buf;
                }
            }
        }
        for c in cmds {
            match c.as_str() {
                "heller" => self.printer_light(3, 1.0, 1.0),
                "dunkler" => self.printer_light(3, -1.0, 1.0),
                "waermer" => {
                    self.printer_light(0, 1.0, 1.0);
                    self.printer_light(2, -1.0, 1.0);
                }
                "kaelter" => {
                    self.printer_light(0, -1.0, 1.0);
                    self.printer_light(2, 1.0, 1.0);
                }
                "satt" | "blass" => {
                    let d = if c == "satt" { 0.05 } else { -0.05 };
                    if let Some(cid) = self.color_clip() {
                        let ni = self.color.node;
                        if let Some(n) = self.tlm().clip_mut(cid).and_then(|c| c.grade.nodes.get_mut(ni)) {
                            n.saturation = (n.saturation + d).clamp(0.0, 2.0);
                        }
                        self.label("Farbe aus der Ferne steuern");
                    }
                }
                "zurueck" => self.queue.push(Action::PrevClip),
                "vor" => self.queue.push(Action::NextClip),
                "play" => self.queue.push(Action::PlayPause),
                _ => {}
            }
            self.notify(format!("Remote-Befehl: {c}"));
        }
    }

    fn poll_watch(&mut self) {
        let Some(dir) = self.prefs.x.watch_folder.clone() else { return };
        self.x.watch_tick += 1;
        if self.x.watch_tick % 120 != 1 || self.screenshot.is_some() {
            return;
        }
        let files = crate::cmd_more::walk_files(std::path::Path::new(&dir));
        let mut new = vec![];
        for f in files {
            let ok = f.extension().map(|e| MEDIA_EXT.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false);
            let key = f.to_string_lossy().to_string();
            if ok && !self.x.watch_seen.contains(&key) {
                self.x.watch_seen.insert(key.clone());
                if !self.project.media.iter().any(|m| m.path == key) {
                    new.push(f);
                }
            }
        }
        if !new.is_empty() {
            let n = new.len();
            self.import_files(new);
            self.notify(format!("Überwachter Ordner: {n} neue Datei(en) importiert"));
        }
    }

    /// render a timeline frame into a small texture (trim editor)
    fn frame_tex(&mut self, ctx: &Context, name: &str, frame: i64, w: usize) -> egui::TextureId {
        let s = &self.project.settings;
        let h = ((w as f32 * s.height as f32 / s.width.max(1) as f32) as usize / 2 * 2).max(2);
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_vec(self.tl()).unwrap_or_default().hash(&mut hs);
        frame.hash(&mut hs);
        w.hash(&mut hs);
        let key = hs.finish();
        if self.tex_keys.get(name) == Some(&key) {
            if let Some(t) = self.tex.get(name) {
                return t.id();
            }
        }
        let r = Renderer::new(&self.project, w, h, RenderOpts::default());
        let mut src = ViewerSources { svc: &self.frames, max_w: w, max_h: h, owner_salt: 0, all_ready: true, use_proxy: self.prefs.use_proxies };
        let img = r.render(self.tl(), frame, &mut src);
        let ready = src.all_ready;
        let rgba = img.to_rgba8();
        let id = self.tex_from(ctx, name, if ready { key } else { key ^ 1 }, w, h, &rgba);
        if !ready {
            self.tex_keys.insert(name.to_string(), 0);
            ctx.request_repaint_after(std::time::Duration::from_millis(20));
        }
        id
    }

    // ------------------------------------------------------------ windows
    pub fn extra_windows(&mut self, ctx: &Context) {
        // progress of the running background task (with cancel)
        if let Some(t) = &self.x.task {
            let (f, txt) = t.progress.lock().unwrap().clone();
            let title = t.title.clone();
            let started_here = t.page == self.page;
            let cancel = t.cancel.clone();
            let page = t.page;
            let mut go_page = false;
            egui::Window::new("Hintergrundvorgang").id(egui::Id::new("bg_task_win")).collapsible(false).resizable(false).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -40.0)).show(ctx, |ui| {
                ui.set_width(340.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(18.0));
                    ui.label(RichText::new(&title).strong());
                });
                ui.add(egui::ProgressBar::new(f.clamp(0.0, 1.0)).show_percentage().animate(true));
                ui.label(RichText::new(if txt.is_empty() { "Wird vorbereitet …".to_string() } else { txt }).size(11.0).color(TXT_DIM));
                ui.horizontal(|ui| {
                    let cancelled = cancel.load(Ordering::Relaxed);
                    if ui.add_enabled(!cancelled, egui::Button::new(if cancelled { "Wird abgebrochen …" } else { "Abbrechen" })).clicked() {
                        cancel.store(true, Ordering::Relaxed);
                    }
                    if !started_here && ui.button(format!("Zur Seite „{}“", page.name())).clicked() {
                        go_page = true;
                    }
                });
            });
            if go_page {
                self.page = page;
            }
        }
        if self.x.show_tc_window {
            let fps = self.fps();
            let ph = self.tl().playhead;
            let tc = fmt_tc(ph + self.tl().start_tc, fps);
            let mut open = true;
            egui::Window::new("Timecode").open(&mut open).default_size([420.0, 110.0]).show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(tc).monospace().size(44.0).color(Color32::from_rgb(235, 235, 235)));
                    ui.label(RichText::new(format!("{} · Bild {ph}", self.tl().name)).size(11.0).color(TXT_DIM));
                });
            });
            self.x.show_tc_window = open;
        }
        if self.x.show_pool_window {
            let mut open = true;
            egui::Window::new("Media Pool").open(&mut open).default_size([620.0, 380.0]).show(ctx, |ui| self.media_pool(ui, false));
            self.x.show_pool_window = open;
        }
        if self.x.show_audio_viewer {
            let mut open = true;
            egui::Window::new("Audio-Viewer").open(&mut open).default_size([560.0, 200.0]).show(ctx, |ui| self.audio_viewer(ui));
            self.x.show_audio_viewer = open;
        }
    }

    fn audio_viewer(&mut self, ui: &mut Ui) {
        let fps = self.fps();
        let ph = self.tl().playhead;
        let clip = self.tl().audio.iter().find_map(|t| t.clips.iter().find(|c| ph >= c.start && ph < c.end()).cloned());
        let Some(c) = clip else {
            ui.label(RichText::new("Kein Audioclip am Playhead").color(TXT_DIM));
            return;
        };
        ui.label(RichText::new(format!("{} · {}", c.name, fmt_tc(c.duration, fps))).size(11.0));
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ui.available_height().max(100.0)), Sense::hover());
        let p = ui.painter_at(r);
        p.rect_filled(r, 2.0, Color32::from_gray(22));
        let buf = self.project.media(c.media).cloned().and_then(|m| self.audio_cache.get(&m));
        let Some(buf) = buf else {
            p.text(r.center(), egui::Align2::CENTER_CENTER, "Ton wird geladen …", egui::FontId::proportional(12.0), TXT_DIM);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        let n = r.width() as usize;
        let s0 = c.source_in;
        let s1 = c.source_time(c.end(), fps);
        for i in 0..n {
            let t = s0 + (s1 - s0) * i as f64 / n as f64;
            let k = (t * 100.0) as usize;
            let v = buf.peaks.get(k).cloned().unwrap_or(0.0);
            let x = r.left() + i as f32;
            p.line_segment([pos2(x, r.center().y - v * r.height() * 0.48), pos2(x, r.center().y + v * r.height() * 0.48)], Stroke::new(1.0, Color32::from_rgb(90, 200, 120)));
        }
        let px = r.left() + r.width() * ((ph - c.start) as f32 / c.duration.max(1) as f32);
        p.line_segment([pos2(px, r.top()), pos2(px, r.bottom())], Stroke::new(1.0, PLAYHEAD));
    }

    // ------------------------------------------------------------ dialogs
    pub fn xdialogs(&mut self, ctx: &Context) {
        let Some(mut d) = self.x.dlg.take() else { return };
        let mut keep = true;
        let fps = self.fps();
        match &mut d {
            XDialog::SmartBin { name, field, text } => {
                xwin("Neuer Smart Bin").show(ctx, |ui| {
                    egui::Grid::new("sb").num_columns(2).show(ui, |ui| {
                        ui.label("Name");
                        ui.text_edit_singleline(name);
                        ui.end_row();
                        ui.label("Feld");
                        let names = ["Clipname", "Stichwörter", "Kommentar", "Person", "Szene", "Codec", "Clipfarbe"];
                        egui::ComboBox::from_id_salt("sbf").selected_text(names[(*field as usize).min(6)]).show_ui(ui, |ui| {
                            for (i, n) in names.iter().enumerate() {
                                ui.selectable_value(field, i as u8, *n);
                            }
                        });
                        ui.end_row();
                        ui.label("enthält");
                        ui.text_edit_singleline(text);
                        ui.end_row();
                    });
                    let sb = SmartBin { id: 0, name: name.clone(), field: *field, text: text.clone() };
                    let n = self.project.media.iter().filter(|m| sb.matches(m)).count();
                    ui.label(RichText::new(format!("{n} Clip(s) passen")).size(11.0).color(TXT_DIM));
                    ui.horizontal(|ui| {
                        if ui.button("Anlegen").clicked() {
                            let id = self.project.id();
                            self.project.ext.smart_bins.push(SmartBin { id, ..sb });
                            self.label("Smart Bin");
                            self.notify(format!("Smart Bin „{name}“ angelegt – im Media Pool unter „Smart Bins“"));
                            keep = false;
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::Notes { text } => {
                xwin("Projektnotizen").default_size([480.0, 320.0]).show(ctx, |ui| {
                    ui.add(egui::TextEdit::multiline(text).desired_rows(12).desired_width(f32::INFINITY));
                    ui.horizontal(|ui| {
                        if ui.button("Übernehmen").clicked() {
                            self.project.notes = text.clone();
                            self.label("Projektnotizen");
                            self.notify("Projektnotizen gespeichert");
                            keep = false;
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::Collab { folder } => {
                xwin("Mehrbenutzer-Zusammenarbeit").show(ctx, |ui| {
                    ui.label("Gemeinsamer Projektordner (z. B. Netzlaufwerk). Wer das Projekt öffnet, wird dort eingetragen; andere sehen, wer gerade arbeitet.");
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(folder);
                        if ui.button("Ordner …").clicked() {
                            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                *folder = p.to_string_lossy().to_string();
                            }
                        }
                    });
                    let dir = std::path::PathBuf::from(folder.as_str());
                    let locks: Vec<String> = std::fs::read_dir(&dir).map(|rd| rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "swlock")).filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect()).unwrap_or_default();
                    if !locks.is_empty() {
                        ui.label(RichText::new("Gerade im Projekt:").strong());
                        for l in &locks {
                            ui.label(format!("• {l}"));
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Zusammenarbeit einschalten").clicked() {
                            if !dir.is_dir() {
                                self.notify("Bitte einen vorhandenen Ordner wählen");
                            } else {
                                let me = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Arbeitsplatz".into());
                                let f = dir.join(format!("{me}.swlock"));
                                match std::fs::write(&f, format!("{me} – {}", self.project.name)) {
                                    Ok(()) => {
                                        self.project.ext.collab = true;
                                        if let Some(pp) = &self.project_path {
                                            let target = dir.join(pp.file_name().unwrap_or_default());
                                            if target != *pp {
                                                let _ = std::fs::copy(pp, &target);
                                            }
                                        }
                                        self.label("Zusammenarbeit");
                                        self.notify("Mehrbenutzer-Zusammenarbeit an – Projekt im gemeinsamen Ordner abgelegt");
                                        keep = false;
                                    }
                                    Err(e) => self.notify(format!("Ordner nicht beschreibbar: {e}")),
                                }
                            }
                        }
                        if ui.button("Schließen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::MediaManage { dest, mode, used_only } => {
                xwin("Medien verwalten").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.radio_value(mode, 0, "Kopieren");
                        ui.radio_value(mode, 1, "Kopieren und auf Kopien umstellen");
                    });
                    ui.checkbox(used_only, "Nur in Timelines verwendete Clips");
                    ui.horizontal(|ui| {
                        ui.label("Ziel");
                        ui.text_edit_singleline(dest);
                        if ui.button("Ordner …").clicked() {
                            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                *dest = p.to_string_lossy().to_string();
                            }
                        }
                    });
                    let used: std::collections::HashSet<Id> = self.project.timelines.iter().flat_map(|t| t.video.iter().chain(t.audio.iter())).flat_map(|t| t.clips.iter().map(|c| c.media)).collect();
                    let list: Vec<(Id, String)> = self.project.media.iter().filter(|m| !m.path.is_empty() && std::path::Path::new(&m.path).is_file()).filter(|m| !*used_only || used.contains(&m.id)).map(|m| (m.id, m.path.clone())).collect();
                    let bytes: u64 = list.iter().map(|(_, p)| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum();
                    ui.label(RichText::new(format!("{} Datei(en), {:.1} GB", list.len(), bytes as f64 / 1e9)).size(11.0).color(TXT_DIM));
                    ui.horizontal(|ui| {
                        if ui.button("Start").clicked() {
                            let dir = std::path::PathBuf::from(dest.as_str());
                            if dest.is_empty() || !dir.is_dir() {
                                self.notify("Bitte einen Zielordner wählen");
                            } else if self.x.task.is_some() {
                                self.notify("Es läuft bereits ein Hintergrundvorgang");
                            } else {
                                let relink = *mode == 1;
                                let n = list.len();
                                self.x.task = Some(BgTask::spawn("Medien verwalten", self.page, move |set, cancelled| {
                                    let mut out = vec![];
                                    let mut done: u64 = 0;
                                    for (i, (id, p)) in list.iter().enumerate() {
                                        if cancelled() {
                                            break;
                                        }
                                        let src = std::path::Path::new(p);
                                        set(if bytes > 0 { done as f32 / bytes as f32 } else { i as f32 / n.max(1) as f32 }, &format!("{} ({} von {n})", src.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), i + 1));
                                        let target = dir.join(src.file_name().unwrap_or_default());
                                        if target != src && std::fs::copy(src, &target).is_ok() {
                                            out.push((*id, target.to_string_lossy().to_string()));
                                        }
                                        done += std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
                                    }
                                    if relink {
                                        BgResult::Relinked(out)
                                    } else {
                                        BgResult::Message(format!("{} Datei(en) kopiert", out.len()))
                                    }
                                }));
                                keep = false;
                            }
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::ConfirmRevert => {
                xwin("Zurück zur gespeicherten Version").show(ctx, |ui| {
                    ui.label("Alle Änderungen seit dem letzten Speichern verwerfen?");
                    ui.horizontal(|ui| {
                        if ui.button("Verwerfen und neu laden").clicked() {
                            if let Some(p) = self.project_path.clone() {
                                self.dirty = false;
                                self.load_project(p);
                            }
                            keep = false;
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::Attributes { paste, transform, grade, fx, audio, speed, keys } => {
                let title = if *paste { "Clip-Einstellungen übertragen" } else { "Clip-Einstellungen entfernen" };
                xwin(title).show(ctx, |ui| {
                    let src = self.clipboard.first().map(|c| c.2.name.clone());
                    if *paste {
                        ui.label(format!("Quelle: {}", src.unwrap_or_else(|| "–".into())));
                    }
                    ui.label(format!("Ziel: {} ausgewählte(r) Clip(s)", self.sel.len()));
                    ui.separator();
                    ui.checkbox(transform, "Transformation (Zoom, Position, Drehung, Zuschnitt)");
                    ui.checkbox(grade, "Farbkorrektur (Grade)");
                    ui.checkbox(fx, "Effekte und Komposition");
                    ui.checkbox(audio, "Ton (Pegel, Panorama, Blenden)");
                    ui.checkbox(speed, "Geschwindigkeit");
                    ui.checkbox(keys, "Keyframes");
                    ui.horizontal(|ui| {
                        if ui.button(if *paste { "Einfügen" } else { "Entfernen" }).clicked() {
                            let sel = self.sel.clone();
                            if sel.is_empty() {
                                self.notify("Keine Clips ausgewählt");
                                return;
                            }
                            let src = self.clipboard.first().map(|c| c.2.clone());
                            if *paste && src.is_none() {
                                self.notify("Zwischenablage ist leer");
                                return;
                            }
                            let blank = Clip { transform: Transform::default(), grade: Grade::default(), fx: vec![], comp: Default::default(), volume_db: 0.0, pan: 0.0, fade_in: 0, fade_out: 0, speed: 1.0, keys: vec![], ..src.clone().unwrap_or_else(|| self.tl().all_clips().next().cloned().unwrap()) };
                            let s = if *paste { src.unwrap() } else { blank };
                            let (t, g, f, au, sp, k) = (*transform, *grade, *fx, *audio, *speed, *keys);
                            for id in sel {
                                if let Some(c) = self.tlm().clip_mut(id) {
                                    if t {
                                        c.transform = s.transform.clone();
                                    }
                                    if g {
                                        c.grade = s.grade.clone();
                                    }
                                    if f {
                                        c.fx = s.fx.clone();
                                        c.comp = s.comp.clone();
                                    }
                                    if au {
                                        c.volume_db = s.volume_db;
                                        c.pan = s.pan;
                                        c.fade_in = s.fade_in.min(c.duration);
                                        c.fade_out = s.fade_out.min(c.duration);
                                    }
                                    if sp && (c.speed - s.speed).abs() > 1e-9 {
                                        let len = c.source_len(fps);
                                        c.speed = s.speed;
                                        c.duration = ((len / s.speed.abs().max(0.01)) * fps).round().max(1.0) as i64;
                                    }
                                    if k {
                                        c.keys = s.keys.clone();
                                    }
                                }
                            }
                            self.label(title);
                            self.notify(format!("{title}: fertig"));
                            keep = false;
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::Duration { text, ripple } => {
                xwin("Clipdauer ändern").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Neue Dauer");
                        ui.add(egui::TextEdit::singleline(text).desired_width(110.0).font(egui::TextStyle::Monospace));
                    });
                    ui.checkbox(ripple, "Folgende Clips verschieben (Ripple)");
                    ui.horizontal(|ui| {
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.button("OK").clicked() || enter {
                            match parse_tc(text, fps).filter(|f| *f > 0) {
                                None => self.notify("Bitte eine Dauer wie 00:00:05:00 eingeben"),
                                Some(nd) => {
                                    let ids = self.clips_at_playhead_or_sel();
                                    let rp = *ripple;
                                    let mut n = 0;
                                    for id in ids {
                                        let Some((kind, ti, _)) = self.tl().find_clip(id) else { continue };
                                        let Some(old) = self.tl().clip(id).cloned() else { continue };
                                        let max = self.project.media(old.media).filter(|m| m.kind == MediaKind::Video || m.kind == MediaKind::Audio).map(|m| ((m.duration - old.source_in) * fps / old.speed.abs().max(0.01)).floor() as i64);
                                        let nd = max.map(|m| nd.min(m.max(1))).unwrap_or(nd);
                                        let d = nd - old.duration;
                                        let tl = self.tlm();
                                        let tr = match kind {
                                            TrackKind::Video => &mut tl.video[ti],
                                            TrackKind::Audio => &mut tl.audio[ti],
                                        };
                                        for c in tr.clips.iter_mut() {
                                            if c.id == id {
                                                c.duration = nd;
                                            } else if rp && c.start >= old.end() {
                                                c.start += d;
                                            }
                                        }
                                        n += 1;
                                    }
                                    self.tlm().sort_clips();
                                    self.label("Clipdauer");
                                    self.notify(format!("Dauer von {n} Clip(s) auf {} gesetzt", fmt_tc(nd, fps)));
                                    keep = false;
                                }
                            }
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::TrimEditor => {
                let ep = self.x.edit_point.or(self.x.last_edit_point);
                let mut open = true;
                egui::Window::new("Trim-Editor").open(&mut open).default_size([760.0, 360.0]).show(ctx, |ui| {
                    let Some(ep) = ep else {
                        ui.label("Kein Schnittpunkt gewählt – mit U oder Klick auf einen Schnitt einen Schnittpunkt wählen.");
                        return;
                    };
                    let w = ((ui.available_width() - 20.0) / 2.0).max(160.0);
                    let tw = (w * ctx.pixels_per_point()).min(640.0) as usize / 2 * 2;
                    let ta = self.frame_tex(ctx, "trim_out", (ep.frame - 1).max(0), tw);
                    let tb = self.frame_tex(ctx, "trim_in", ep.frame, tw);
                    let s = &self.project.settings;
                    let h = w * s.height as f32 / s.width.max(1) as f32;
                    ui.horizontal(|ui| {
                        for (t, lbl, side) in [(ta, "Ende links (Out)", 0u8), (tb, "Anfang rechts (In)", 2u8)] {
                            ui.vertical(|ui| {
                                let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                                ui.painter().image(t, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                                let sel = ep.side == side || ep.side == 1;
                                if sel {
                                    ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
                                }
                                if resp.clicked() {
                                    self.x.edit_point = Some(EditPoint { side, ..ep });
                                }
                                ui.label(RichText::new(lbl).size(11.0));
                            });
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(format!("Schnitt bei {}", fmt_tc(ep.frame + self.tl().start_tc, fps)));
                        ui.separator();
                        for (m, n) in [(0u8, "Links"), (1, "Rollen"), (2, "Rechts")] {
                            if ui.selectable_label(ep.side == m, n).clicked() {
                                self.x.edit_point = Some(EditPoint { side: m, ..ep });
                            }
                        }
                        ui.separator();
                        for d in [-5i64, -1, 1, 5] {
                            if ui.button(format!("{d:+}")).clicked() {
                                self.x.edit_point = Some(ep);
                                self.trim_edit_point(d, ep.side);
                            }
                        }
                        ui.separator();
                        if ui.button("▶ Um den Schnitt abspielen").clicked() {
                            let a = (ep.frame - (fps * 2.0) as i64).max(0);
                            let b = ep.frame + (fps * 2.0) as i64;
                            self.play_range_pub(a, b);
                        }
                    });
                });
                keep = open;
            }
            XDialog::Takes => {
                let mut open = true;
                egui::Window::new("Take-Auswahl").open(&mut open).default_size([420.0, 300.0]).show(ctx, |ui| {
                    let Some(cid) = self.current_clip() else {
                        ui.label("Bitte einen Clip in der Timeline auswählen");
                        return;
                    };
                    let Some(c) = self.tl().clip(cid).cloned() else { return };
                    let cur = self.project.media(c.media).map(|m| m.name.clone()).unwrap_or_default();
                    ui.label(RichText::new(format!("Aktiver Take: {cur}")).strong());
                    let mut switch_to = None;
                    let mut remove = None;
                    for (i, t) in c.ext.takes.iter().enumerate() {
                        let n = self.project.media(*t).map(|m| m.name.clone()).unwrap_or_else(|| "(fehlt)".into());
                        ui.horizontal(|ui| {
                            ui.label(format!("Take {}: {n}", i + 1));
                            if ui.small_button("Verwenden").clicked() {
                                switch_to = Some(*t);
                            }
                            if ui.small_button("✕").on_hover_text("Take entfernen").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if c.ext.takes.is_empty() {
                        ui.label(RichText::new("Noch keine weiteren Takes.").color(TXT_DIM));
                    }
                    ui.separator();
                    if ui.button(format!("Im Media Pool ausgewählte Clips als Takes hinzufügen ({})", self.sel_media.len())).clicked() {
                        let add: Vec<Id> = self.sel_media.iter().cloned().filter(|m| *m != c.media && !c.ext.takes.contains(m)).collect();
                        if add.is_empty() {
                            self.notify("Bitte zuerst im Media Pool die anderen Takes auswählen");
                        } else {
                            let n = add.len();
                            if let Some(cc) = self.tlm().clip_mut(cid) {
                                cc.ext.takes.extend(add);
                            }
                            self.label("Takes");
                            self.notify(format!("{n} Take(s) hinzugefügt"));
                        }
                    }
                    if let Some(t) = switch_to {
                        let name = self.project.media(t).map(|m| m.name.clone()).unwrap_or_default();
                        if let Some(cc) = self.tlm().clip_mut(cid) {
                            let old = cc.media;
                            cc.ext.takes.retain(|x| *x != t);
                            cc.ext.takes.insert(0, old);
                            cc.media = t;
                            cc.name = name.clone();
                        }
                        self.label("Take wechseln");
                        self.notify(format!("Take „{name}“ aktiv"));
                    }
                    if let Some(i) = remove {
                        if let Some(cc) = self.tlm().clip_mut(cid) {
                            cc.ext.takes.remove(i);
                        }
                        self.label("Take entfernen");
                    }
                });
                keep = open;
            }
            XDialog::Voiceover { track, pre } => {
                let recording = self.recorder.is_some();
                let mut open = true;
                egui::Window::new("Sprachaufnahme").open(&mut open).show(ctx, |ui| {
                    let n = self.tl().audio.len();
                    egui::ComboBox::from_label("Aufnahmespur").selected_text(format!("A{}", *track + 1)).show_ui(ui, |ui| {
                        for i in 0..n {
                            ui.selectable_value(track, i, format!("A{}", i + 1));
                        }
                    });
                    ui.add(egui::Slider::new(pre, 0..=10).text("Sekunden Vorlauf"));
                    ui.label(RichText::new(format!("Eingang: {}", if self.prefs.x.input_device.is_empty() { "Standard-Mikrofon".to_string() } else { self.prefs.x.input_device.clone() })).size(11.0).color(TXT_DIM));
                    if recording {
                        ui.label(RichText::new("● Aufnahme läuft").color(Color32::from_rgb(230, 60, 60)).strong());
                        if ui.button("■ Aufnahme beenden").clicked() {
                            self.toggle_record();
                        }
                    } else if ui.button("● Aufnahme starten").clicked() {
                        if n == 0 {
                            self.notify("Keine Audiospur vorhanden");
                        } else {
                            self.target_a = (*track).min(n - 1);
                            let ph = self.tl().playhead;
                            let back = (*pre as f64 * fps) as i64;
                            if back > 0 {
                                self.seek((ph - back).max(0));
                            }
                            self.toggle_record();
                        }
                    }
                });
                keep = open;
            }
            XDialog::Silence { db, min_secs, pad_frames } => {
                xwin("Stille entfernen").show(ctx, |ui| {
                    ui.label("Entfernt leise Stellen aus der Timeline (ausgewählte Audioclips oder Spur A1) und schließt die Lücken.");
                    ui.add(egui::Slider::new(db, -70.0..=-15.0).text("dB Schwelle"));
                    ui.add(egui::Slider::new(min_secs, 0.2..=5.0).text("s Mindestlänge"));
                    ui.add(egui::Slider::new(pad_frames, 0..=25).text("Bilder Luft"));
                    ui.horizontal(|ui| {
                        if ui.button("Stille entfernen").clicked() {
                            let (a, b, c) = (*db, *min_secs, *pad_frames);
                            self.remove_silence(a, b, c);
                            keep = false;
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::Scene { threshold } => {
                xwin("Schnitterkennung mit Vorschau").show(ctx, |ui| {
                    ui.label("Sucht harte Schnitte im ausgewählten Videoclip und teilt ihn dort.");
                    ui.add(egui::Slider::new(threshold, 0.05..=0.9).text("Empfindlichkeit (klein = mehr Schnitte)"));
                    ui.horizontal(|ui| {
                        if ui.button("Suchen").clicked() {
                            self.prefs.x.scene_threshold = *threshold;
                            self.save_prefs();
                            self.start_scene_detect();
                            keep = false;
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::BurnIn { tc, name } => {
                xwin("Daten einblenden").show(ctx, |ui| {
                    ui.label(RichText::new("Im Viewer").strong());
                    ui.checkbox(&mut self.x.burn_view.0, "Timeline-Timecode");
                    ui.checkbox(&mut self.x.burn_view.1, "Clipname");
                    ui.separator();
                    ui.label(RichText::new("Beim Export").strong());
                    ui.checkbox(tc, "Timeline-Timecode");
                    ui.checkbox(name, "Clipname");
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            self.project.render.burn_timecode = *tc;
                            self.project.render.burn_clipname = *name;
                            self.tex_keys.clear();
                            self.label("Einblendungen");
                            self.notify("Einblendungen übernommen");
                            keep = false;
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::Keywords { new_kw } => {
                let mut open = true;
                egui::Window::new("Stichwörter verwalten").open(&mut open).show(ctx, |ui| {
                    let mut del = None;
                    for (i, k) in self.prefs.x.keywords.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(k);
                            if ui.small_button("✕").clicked() {
                                del = Some(i);
                            }
                        });
                    }
                    if let Some(i) = del {
                        let k = self.prefs.x.keywords.remove(i);
                        self.save_prefs();
                        self.notify(format!("Stichwort „{k}“ entfernt"));
                    }
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(new_kw);
                        if ui.button("Hinzufügen").clicked() {
                            let k = new_kw.trim().to_string();
                            if k.is_empty() {
                                self.notify("Bitte ein Stichwort eingeben");
                            } else if !self.prefs.x.keywords.contains(&k) {
                                self.prefs.x.keywords.push(k.clone());
                                self.save_prefs();
                                new_kw.clear();
                                self.notify(format!("Stichwort „{k}“ hinzugefügt"));
                            }
                        }
                    });
                    if ui.button(format!("Allen ausgewählten Clips zuweisen …")).clicked() {
                        self.notify("Stichwort im Menü Markieren › Bevorzugte Stichwörter wählen");
                    }
                });
                keep = open;
            }
            XDialog::People { new_name } => {
                let mut open = true;
                egui::Window::new("Personen").open(&mut open).show(ctx, |ui| {
                    ui.label(RichText::new("Personen im Projekt – ausgewählten Media-Pool-Clips zuordnen").size(11.0).color(TXT_DIM));
                    let people = self.project.ext.people.clone();
                    for p in &people {
                        let n = self.project.media.iter().filter(|m| m.ext.people.contains(p)).count();
                        ui.horizontal(|ui| {
                            ui.label(format!("{p} ({n})"));
                            if ui.small_button("Zuordnen").clicked() {
                                let sel = self.sel_media.clone();
                                if sel.is_empty() {
                                    self.notify("Bitte im Media Pool Clips auswählen");
                                }
                                for m in self.project.media.iter_mut().filter(|m| sel.contains(&m.id)) {
                                    if !m.ext.people.contains(p) {
                                        m.ext.people.push(p.clone());
                                    }
                                }
                                self.label("Person zuordnen");
                            }
                            if ui.small_button("✕").clicked() {
                                self.project.ext.people.retain(|x| x != p);
                                for m in self.project.media.iter_mut() {
                                    m.ext.people.retain(|x| x != p);
                                }
                                self.label("Person entfernen");
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(new_name);
                        if ui.button("Person hinzufügen").clicked() {
                            let n = new_name.trim().to_string();
                            if n.is_empty() {
                                self.notify("Bitte einen Namen eingeben");
                            } else if !self.project.ext.people.contains(&n) {
                                self.project.ext.people.push(n);
                                new_name.clear();
                                self.label("Person");
                            }
                        }
                    });
                });
                keep = open;
            }
            XDialog::BusFormat => {
                let mut open = true;
                egui::Window::new("Kanäle der Summen").open(&mut open).show(ctx, |ui| {
                    let mut mono = self.project.ext.mono_master;
                    ui.label("Hauptausgang (Master)");
                    ui.radio_value(&mut mono, false, "Stereo");
                    ui.radio_value(&mut mono, true, "Mono");
                    if mono != self.project.ext.mono_master {
                        self.project.ext.mono_master = mono;
                        self.label("Kanäle der Summen");
                        self.notify(if mono { "Master: Mono" } else { "Master: Stereo" });
                    }
                });
                keep = open;
            }
            XDialog::BusAssign => {
                let mut open = true;
                egui::Window::new("Spuren auf Summen legen").open(&mut open).show(ctx, |ui| {
                    let n = self.tl().audio.len();
                    let mut changed = false;
                    for i in 0..n {
                        let name = self.tl().audio[i].name.clone();
                        let mut on = !self.tl().audio[i].ext.unrouted;
                        if ui.checkbox(&mut on, format!("A{} {name} → Master", i + 1)).changed() {
                            self.tlm().audio[i].ext.unrouted = !on;
                            changed = true;
                        }
                    }
                    if changed {
                        self.label("Spuren auf Summen legen");
                    }
                });
                keep = open;
            }
            XDialog::MixPresets { name } => {
                let mut open = true;
                egui::Window::new("Mischpult-Voreinstellungen").open(&mut open).show(ctx, |ui| {
                    let list: Vec<String> = self.prefs.x.mixer_presets.iter().map(|p| p.0.clone()).collect();
                    for p in &list {
                        ui.horizontal(|ui| {
                            ui.label(p);
                            if ui.small_button("Laden").clicked() {
                                self.load_mix_preset(p);
                            }
                            if ui.small_button("✕").clicked() {
                                self.prefs.x.mixer_presets.retain(|x| &x.0 != p);
                                self.save_prefs();
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(name);
                        if ui.button("Aktuelle Mischung speichern").clicked() {
                            let n = name.trim().to_string();
                            if n.is_empty() {
                                self.notify("Bitte einen Namen eingeben");
                            } else {
                                self.save_mix_preset(&n);
                            }
                        }
                    });
                });
                keep = open;
            }
            XDialog::Groups => {
                let mut open = true;
                egui::Window::new("Fader-Gruppen (verknüpft)").open(&mut open).show(ctx, |ui| {
                    ui.label(RichText::new("Spuren derselben Gruppe bewegen sich gemeinsam.").size(11.0).color(TXT_DIM));
                    let n = self.tl().audio.len();
                    for i in 0..n {
                        let name = self.tl().audio[i].name.clone();
                        let cur = self.tl().audio[i].ext.group;
                        let mut g = cur;
                        ui.horizontal(|ui| {
                            ui.label(format!("A{} {name}", i + 1));
                            egui::ComboBox::from_id_salt(("grp", i)).selected_text(g.map(|x| format!("Gruppe {x}")).unwrap_or_else(|| "keine".into())).show_ui(ui, |ui| {
                                ui.selectable_value(&mut g, None, "keine");
                                for k in 1..=4u8 {
                                    ui.selectable_value(&mut g, Some(k), format!("Gruppe {k}"));
                                }
                            });
                        });
                        if g != cur {
                            self.tlm().audio[i].ext.group = g;
                            self.label("Fader-Gruppe");
                        }
                    }
                });
                keep = open;
            }
            XDialog::Patch { outputs, inputs } => {
                let mut open = true;
                egui::Window::new("Ein- und Ausgänge zuordnen").open(&mut open).show(ctx, |ui| {
                    let mut out = self.prefs.x.output_device.clone();
                    egui::ComboBox::from_label("Ausgang").selected_text(if out.is_empty() { "Standard".to_string() } else { out.clone() }).width(260.0).show_ui(ui, |ui| {
                        ui.selectable_value(&mut out, String::new(), "Standard");
                        for o in outputs.iter() {
                            ui.selectable_value(&mut out, o.clone(), o);
                        }
                    });
                    if out != self.prefs.x.output_device {
                        self.stop();
                        self.prefs.x.output_device = out.clone();
                        self.save_prefs();
                        let on = self.prefs.audio_enabled && self.screenshot.is_none();
                        self.engine = crate::audio::AudioEngine::with_device(on, &out);
                        self.notify(format!("Ausgang: {}", if self.engine.ok { self.engine.device_name.clone() } else { "nicht verfügbar".into() }));
                    }
                    let mut inp = self.prefs.x.input_device.clone();
                    egui::ComboBox::from_label("Eingang (Aufnahme)").selected_text(if inp.is_empty() { "Standard".to_string() } else { inp.clone() }).width(260.0).show_ui(ui, |ui| {
                        ui.selectable_value(&mut inp, String::new(), "Standard");
                        for o in inputs.iter() {
                            ui.selectable_value(&mut inp, o.clone(), o);
                        }
                    });
                    if inp != self.prefs.x.input_device {
                        self.prefs.x.input_device = inp.clone();
                        self.save_prefs();
                        self.notify(format!("Aufnahme-Eingang: {}", if inp.is_empty() { "Standard" } else { &inp }));
                    }
                    if ui.button("Geräteliste aktualisieren").clicked() {
                        *outputs = crate::audio::AudioEngine::output_devices();
                        *inputs = crate::audio::AudioEngine::input_devices();
                        self.notify(format!("{} Ausgänge, {} Eingänge gefunden", outputs.len(), inputs.len()));
                    }
                });
                keep = open;
            }
            XDialog::TestTone { freq, db } => {
                let mut open = true;
                let on = self.engine.shared.lock().unwrap().tone.is_some();
                egui::Window::new("Testton").open(&mut open).show(ctx, |ui| {
                    ui.add(egui::Slider::new(freq, 50.0..=10000.0).logarithmic(true).text("Hz"));
                    ui.add(egui::Slider::new(db, -40.0..=0.0).text("dBFS"));
                    if !self.engine.ok {
                        ui.label(RichText::new("Kein Audioausgang verfügbar").color(Color32::from_rgb(230, 120, 100)));
                    }
                    if ui.button(if on { "■ Testton aus" } else { "▶ Testton an" }).clicked() {
                        let mut s = self.engine.shared.lock().unwrap();
                        s.tone = if on { None } else { Some((*freq, *db)) };
                        drop(s);
                        self.notify(if on { "Testton aus".to_string() } else { format!("Testton {freq:.0} Hz, {db:.0} dBFS") });
                    } else if on {
                        self.engine.shared.lock().unwrap().tone = Some((*freq, *db));
                    }
                });
                if !open {
                    self.engine.shared.lock().unwrap().tone = None;
                }
                keep = open;
            }
            XDialog::SyncSettings => {
                let mut open = true;
                egui::Window::new("Ton-Synchronisierung").open(&mut open).show(ctx, |ui| {
                    if self.prefs.x.sync_range_secs <= 0.0 {
                        self.prefs.x.sync_range_secs = 30.0;
                    }
                    if self.prefs.x.sync_min_conf <= 0.0 {
                        self.prefs.x.sync_min_conf = 0.3;
                    }
                    let a = ui.add(egui::Slider::new(&mut self.prefs.x.sync_range_secs, 2.0..=600.0).logarithmic(true).text("s maximaler Versatz")).changed();
                    let b = ui.add(egui::Slider::new(&mut self.prefs.x.sync_min_conf, 0.05..=0.95).text("Mindest-Sicherheit")).changed();
                    if a || b {
                        self.save_prefs();
                    }
                    if ui.button("Jetzt synchronisieren").clicked() {
                        self.queue.push(Action::SyncByAudio);
                        keep = false;
                    }
                });
                keep = keep && open;
            }
            XDialog::BatchFade => {
                let mut open = true;
                egui::Window::new("Blenden für ausgewählte Clips").open(&mut open).show(ctx, |ui| {
                    let mut f = self.project.ext.batch_fade_frames;
                    let mut m = self.project.ext.batch_fade_mode;
                    ui.add(egui::Slider::new(&mut f, 1..=(fps * 10.0) as i64).text("Bilder"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut m, 0, "Ein- und Ausblenden");
                        ui.radio_value(&mut m, 1, "Nur Einblenden");
                        ui.radio_value(&mut m, 2, "Nur Ausblenden");
                    });
                    if f != self.project.ext.batch_fade_frames || m != self.project.ext.batch_fade_mode {
                        self.project.ext.batch_fade_frames = f;
                        self.project.ext.batch_fade_mode = m;
                    }
                    if ui.button("Anwenden").clicked() {
                        self.queue.push(Action::BatchFadeApply);
                        keep = false;
                    }
                });
                keep = keep && open;
            }
            XDialog::ClipInfo => {
                let mut open = true;
                egui::Window::new("Clip-Informationen").open(&mut open).show(ctx, |ui| {
                    let Some(c) = self.current_clip().and_then(|id| self.tl().clip(id).cloned()) else {
                        ui.label("Kein Clip ausgewählt / am Playhead");
                        return;
                    };
                    let m = self.project.media(c.media).cloned();
                    egui::Grid::new("ci").num_columns(2).striped(true).show(ui, |ui| {
                        let mut row = |k: &str, v: String| {
                            ui.label(RichText::new(k).color(TXT_DIM));
                            ui.label(v);
                            ui.end_row();
                        };
                        row("Name", c.name.clone());
                        row("Start", fmt_tc(c.start + self.tl().start_tc, fps));
                        row("Dauer", fmt_tc(c.duration, fps));
                        row("Quelle ab", format!("{:.3} s", c.source_in));
                        row("Tempo", format!("{:.0} %{}", c.speed * 100.0, if c.reverse { " rückwärts" } else { "" }));
                        row("Pegel", format!("{:+.1} dB", c.volume_db));
                        row("Kanal", ["Stereo", "Links", "Rechts"].get(c.audio_channel as usize).unwrap_or(&"Stereo").to_string());
                        if let Some(m) = m {
                            row("Datei", m.path.clone());
                            row("Format", format!("{} × {} · {:.3} fps · {}", m.width, m.height, m.fps, m.codec));
                            row("Ton", format!("{} Kanäle · {} Hz · {}", m.audio_channels, m.sample_rate, m.audio_codec));
                            row("Größe", format!("{:.1} MB", m.file_size as f64 / 1_048_576.0));
                        }
                    });
                });
                keep = open;
            }
            XDialog::FxSettings => {
                let mut open = true;
                egui::Window::new("Effekte-Einstellungen").open(&mut open).show(ctx, |ui| {
                    let mut ch = false;
                    ch |= ui.checkbox(&mut self.prefs.x.fx_preview_half, "Vorschau in halber Auflösung (schneller)").changed();
                    let mut ac = !self.prefs.x.fx_auto_connect_off;
                    if ui.checkbox(&mut ac, "Neue Nodes automatisch verbinden").changed() {
                        self.prefs.x.fx_auto_connect_off = !ac;
                        ch = true;
                    }
                    let mut tb = !self.prefs.x.fx_toolbar_off;
                    if ui.checkbox(&mut tb, "Werkzeugleiste anzeigen").changed() {
                        self.prefs.x.fx_toolbar_off = !tb;
                        ch = true;
                    }
                    if ch {
                        self.save_prefs();
                        self.notify("Effekte-Einstellungen gespeichert");
                    }
                });
                keep = open;
            }
            XDialog::Macro { name } => {
                let mut open = true;
                egui::Window::new("Makros").open(&mut open).show(ctx, |ui| {
                    ui.label(RichText::new("Ein Makro speichert die Komposition (Nodes) eines Clips und fügt sie bei anderen Clips wieder ein.").size(11.0).color(TXT_DIM));
                    let cur = self.current_clip();
                    let list: Vec<String> = self.prefs.x.macros.iter().map(|m| m.0.clone()).collect();
                    for mname in &list {
                        ui.horizontal(|ui| {
                            ui.label(mname);
                            if ui.small_button("Anwenden").clicked() {
                                match cur {
                                    None => self.notify("Bitte einen Clip auswählen"),
                                    Some(cid) => {
                                        let nodes = self.prefs.x.macros.iter().find(|m| &m.0 == mname).map(|m| m.1.clone()).unwrap_or_default();
                                        if let Some(c) = self.tlm().clip_mut(cid) {
                                            let mut g = c.comp.clone();
                                            g.nodes = nodes;
                                            g.next_id = g.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
                                            c.comp = g;
                                        }
                                        self.label("Makro anwenden");
                                        self.notify(format!("Makro „{mname}“ angewendet"));
                                    }
                                }
                            }
                            if ui.small_button("✕").clicked() {
                                self.prefs.x.macros.retain(|m| &m.0 != mname);
                                self.save_prefs();
                            }
                        });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(name);
                        if ui.button("Aus aktuellem Clip speichern").clicked() {
                            let nodes = cur.and_then(|id| self.tl().clip(id)).map(|c| c.comp.nodes.clone());
                            match nodes {
                                Some(n) if !n.is_empty() => {
                                    let nm = name.trim().to_string();
                                    self.prefs.x.macros.retain(|m| m.0 != nm);
                                    self.prefs.x.macros.push((nm.clone(), n));
                                    self.save_prefs();
                                    self.notify(format!("Makro „{nm}“ gespeichert"));
                                }
                                _ => self.notify("Der aktuelle Clip hat keine Komposition (Effekte-Seite)"),
                            }
                        }
                    });
                });
                keep = open;
            }
            XDialog::ExtrasManager => {
                let mut open = true;
                egui::Window::new("Erweiterungen").open(&mut open).default_size([460.0, 360.0]).show(ctx, |ui| {
                    ui.label(RichText::new("Installiert").strong());
                    ui.label(format!("• {} eingebaute LUTs", crate::color::BUILTIN_LUTS.len()));
                    ui.label(format!("• {} eingebaute Grade-Voreinstellungen, {} eigene", crate::cmd_view::builtin_presets().len(), self.prefs.x.grade_presets.len()));
                    ui.label(format!("• {} Makros", self.prefs.x.macros.len()));
                    let scripts = crate::cmd_view::script_list();
                    ui.label(format!("• {} Skripte", scripts.len()));
                    for (n, _) in &scripts {
                        ui.label(RichText::new(format!("    {n}")).size(11.0).color(TXT_DIM));
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Skriptordner öffnen").clicked() {
                            self.queue.push(Action::ScriptsFolder);
                        }
                        if ui.button("LUT-Ordner öffnen").clicked() {
                            let d = data_dir().join("LUTs");
                            let _ = std::fs::create_dir_all(&d);
                            let _ = std::process::Command::new("explorer").arg(&d).spawn();
                            self.notify("LUT-Ordner geöffnet – .cube-Dateien hier ablegen");
                        }
                    });
                });
                keep = open;
            }
            XDialog::CacheManager => {
                let mut open = true;
                egui::Window::new("Vorausberechnetes verwalten").open(&mut open).show(ctx, |ui| {
                    let bytes: usize = self.x.cache.values().map(|v| v.2.len()).sum();
                    ui.label(format!("{} Bild(er) im Cache · {:.0} MB von 400 MB", self.x.cache.len(), bytes as f64 / 1_048_576.0));
                    let mut m = self.prefs.x.cache_mode;
                    ui.radio_value(&mut m, 0, "Keiner");
                    ui.radio_value(&mut m, 1, "Smart (wiedergegebene Bilder merken)");
                    ui.radio_value(&mut m, 2, "Benutzer (nur vorab gerenderte Clips)");
                    if m != self.prefs.x.cache_mode {
                        self.prefs.x.cache_mode = m;
                        self.save_prefs();
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Aktuellen Clip vorab rendern").clicked() {
                            self.cache_clip();
                        }
                        if ui.button("Cache leeren").clicked() {
                            self.queue.push(Action::ClearCache);
                        }
                    });
                });
                keep = open;
            }
            XDialog::Layout { name } => {
                let mut open = true;
                egui::Window::new("Layouts").open(&mut open).show(ctx, |ui| {
                    let list: Vec<String> = self.prefs.x.layouts.iter().map(|l| l.0.clone()).collect();
                    for l in &list {
                        ui.horizontal(|ui| {
                            ui.label(l);
                            if ui.small_button("Laden").clicked() {
                                self.load_layout(l);
                            }
                            if ui.small_button("✕").clicked() {
                                self.prefs.x.layouts.retain(|x| &x.0 != l);
                                self.save_prefs();
                                self.notify(format!("Layout „{l}“ gelöscht"));
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(name);
                        if ui.button("Aktuelles Layout speichern").clicked() {
                            let n = name.trim().to_string();
                            if n.is_empty() {
                                self.notify("Bitte einen Namen eingeben");
                            } else {
                                self.save_layout(&n);
                            }
                        }
                    });
                });
                keep = open;
            }
            XDialog::Remote => {
                let mut open = true;
                egui::Window::new("Vorschau im Netz zeigen").open(&mut open).show(ctx, |ui| match &self.x.remote {
                    Some(r) => {
                        let addr = r.addr.clone();
                        ui.label("Im Browser eines Geräts im selben Netzwerk öffnen:");
                        ui.label(RichText::new(&addr).monospace().size(16.0).color(ACCENT));
                        ui.horizontal(|ui| {
                            if ui.button("Adresse kopieren").clicked() {
                                ui.ctx().copy_text(addr.clone());
                                self.notify("Adresse kopiert");
                            }
                            if ui.button("Im Browser öffnen").clicked() {
                                let _ = std::process::Command::new("cmd").args(["/C", "start", "", &addr]).spawn();
                            }
                            if ui.button("Beenden").clicked() {
                                if let Some(r) = self.x.remote.take() {
                                    r.stop.store(true, Ordering::Relaxed);
                                }
                                self.notify("Vorschau im Netz beendet");
                            }
                        });
                    }
                    None => {
                        ui.label("Vorschau im Netz ist aus.");
                        if ui.button("Starten").clicked() {
                            self.queue.push(Action::RemoteMonitoring);
                        }
                    }
                });
                keep = open;
            }
            XDialog::RemoteRender { folder } => {
                xwin("Auf anderem Rechner rendern").show(ctx, |ui| {
                    ui.label("Legt das Projekt mit allen Renderaufträgen in einem gemeinsamen Ordner ab. Ein anderer Rechner öffnet es dort und rendert die Warteschlange.");
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(folder);
                        if ui.button("Ordner …").clicked() {
                            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                *folder = p.to_string_lossy().to_string();
                            }
                        }
                    });
                    ui.label(RichText::new(format!("{} Auftrag/Aufträge in der Warteschlange", self.project.jobs.len())).size(11.0).color(TXT_DIM));
                    ui.horizontal(|ui| {
                        if ui.button("Ablegen").clicked() {
                            let dir = std::path::PathBuf::from(folder.as_str());
                            if !dir.is_dir() {
                                self.notify("Bitte einen vorhandenen Ordner wählen");
                            } else if self.project.jobs.is_empty() {
                                self.notify("Die Render-Warteschlange ist leer – zuerst auf der Ausgabe-Seite Aufträge hinzufügen");
                            } else {
                                let f = dir.join(format!("{}_Renderauftrag.swproj", self.project.name));
                                match serde_json::to_string_pretty(&self.project).map_err(|e| e.to_string()).and_then(|s| std::fs::write(&f, s).map_err(|e| e.to_string())) {
                                    Ok(()) => {
                                        self.notify(format!("Renderauftrag abgelegt: {}", f.display()));
                                        keep = false;
                                    }
                                    Err(e) => self.notify(format!("Konnte nicht schreiben: {e}")),
                                }
                            }
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::Watch { folder } => {
                xwin("Ordner überwachen").show(ctx, |ui| {
                    ui.label("Neue Medien, die in diesem Ordner landen, werden automatisch importiert.");
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(folder);
                        if ui.button("Ordner …").clicked() {
                            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                *folder = p.to_string_lossy().to_string();
                            }
                        }
                    });
                    if let Some(w) = &self.prefs.x.watch_folder {
                        ui.label(RichText::new(format!("Wird überwacht: {w}")).size(11.0).color(ACCENT));
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Überwachen").clicked() {
                            let dir = std::path::PathBuf::from(folder.as_str());
                            if !dir.is_dir() {
                                self.notify("Bitte einen vorhandenen Ordner wählen");
                            } else {
                                // existing files count as seen, only new ones are imported
                                self.x.watch_seen = crate::cmd_more::walk_files(&dir).into_iter().map(|p| p.to_string_lossy().to_string()).collect();
                                self.x.watch_tick = 0;
                                self.prefs.x.watch_folder = Some(folder.clone());
                                self.save_prefs();
                                self.notify(format!("Ordner wird überwacht ({} vorhandene Dateien ignoriert)", self.x.watch_seen.len()));
                                keep = false;
                            }
                        }
                        if self.prefs.x.watch_folder.is_some() && ui.button("Überwachung beenden").clicked() {
                            self.prefs.x.watch_folder = None;
                            self.save_prefs();
                            self.notify("Ordnerüberwachung beendet");
                            keep = false;
                        }
                        if ui.button("Schließen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::GradePreset { name } => {
                xwin("Grade-Voreinstellung speichern").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        ui.text_edit_singleline(name);
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Speichern").clicked() {
                            let node = self.color_clip().and_then(|id| self.tl().clip(id)).and_then(|c| c.grade.nodes.get(self.color.node)).cloned();
                            match node {
                                None => self.notify("Kein Clip/Node auf der Farbe-Seite"),
                                Some(n) => {
                                    let nm = name.trim().to_string();
                                    self.prefs.x.grade_presets.retain(|p| p.0 != nm);
                                    self.prefs.x.grade_presets.push((nm.clone(), n));
                                    self.save_prefs();
                                    self.notify(format!("Voreinstellung „{nm}“ gespeichert – Farbe › Voreinstellungen"));
                                    keep = false;
                                }
                            }
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::Version { name } => {
                xwin("Als neue Fassung sichern").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        ui.text_edit_singleline(name);
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Anlegen").clicked() {
                            let nm = name.trim().to_string();
                            match self.color_clip() {
                                None => self.notify("Kein Clip am Playhead"),
                                Some(cid) => {
                                    if let Some(c) = self.tlm().clip_mut(cid) {
                                        let cur = c.ext.version.clone();
                                        let g = c.grade.clone();
                                        if cur.is_empty() {
                                            c.ext.versions.push(("Version 1".into(), g.clone()));
                                        } else if let Some(v) = c.ext.versions.iter_mut().find(|v| v.0 == cur) {
                                            v.1 = g.clone();
                                        }
                                        c.ext.versions.retain(|v| v.0 != nm);
                                        c.ext.versions.push((nm.clone(), g));
                                        c.ext.version = nm.clone();
                                    }
                                    self.label("Grading-Version");
                                    self.notify(format!("Grading-Version „{nm}“ angelegt"));
                                    keep = false;
                                }
                            }
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            XDialog::SpeedPreset => {
                let mut open = true;
                egui::Window::new("Geschwindigkeit").open(&mut open).show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        for (a, n) in [(Action::SpeedReset, "100 %"), (Action::Speed50, "50 %"), (Action::Speed200, "200 %")] {
                            if ui.button(n).clicked() {
                                self.queue.push(a);
                            }
                        }
                        if ui.button("Andere …").clicked() {
                            self.queue.push(Action::ChangeSpeed);
                            keep = false;
                        }
                    });
                });
                keep = keep && open;
            }
        }
        if keep && self.x.dlg.is_none() {
            self.x.dlg = Some(d);
        }
    }
}
