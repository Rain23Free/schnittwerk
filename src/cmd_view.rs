//! Handlers for Anzeigen / Wiedergabe / Effekte / Farbe / Ton / Arbeitsbereich and helpers.
use crate::actions::Action;
use crate::app::*;
use crate::extras::{BgResult, BgTask, Layout, MixPreset, XDialog};
use crate::model::*;
use egui::Context;
use std::path::PathBuf;

pub fn builtin_presets() -> Vec<(&'static str, GradeNode)> {
    let mut v = vec![];
    let mut n = GradeNode::new("Neutral");
    n.contrast = 1.05;
    v.push(("Neutral, leicht kontrastreicher", n));
    let mut n = GradeNode::new("Hell & freundlich");
    n.gamma = Wheel { r: 0.0, g: 0.0, b: 0.0, y: 0.06 };
    n.saturation = 1.08;
    n.temperature = 0.04;
    n.highlights = -0.05;
    v.push(("Hell & freundlich (Gamma statt Gain)", n));
    let mut n = GradeNode::new("Warm");
    n.temperature = 0.12;
    v.push(("Warm", n));
    let mut n = GradeNode::new("Kühl");
    n.temperature = -0.12;
    v.push(("Kühl", n));
    let mut n = GradeNode::new("Kontrast");
    n.contrast = 1.2;
    n.saturation = 1.1;
    v.push(("Kontrastreich", n));
    let mut n = GradeNode::new("Entsättigt");
    n.saturation = 0.6;
    v.push(("Entsättigt", n));
    let mut n = GradeNode::new("Schwarzweiß");
    n.saturation = 0.0;
    n.contrast = 1.1;
    v.push(("Schwarzweiß", n));
    let mut n = GradeNode::new("Schatten heben");
    n.lift = Wheel { r: 0.0, g: 0.0, b: 0.0, y: 0.04 };
    n.shadows = 0.15;
    v.push(("Schatten aufhellen", n));
    v
}

pub fn scripts_dir() -> PathBuf {
    data_dir().join("Skripte")
}

pub fn script_list() -> Vec<(String, PathBuf)> {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(scripts_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "txt") {
                v.push((p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), p));
            }
        }
    }
    v.sort();
    v
}

/// interpolated window tracking offset at a relative frame
pub fn track_offset(track: &[[f32; 3]], rel: f32) -> Option<(f32, f32)> {
    if track.is_empty() {
        return None;
    }
    if rel <= track[0][0] {
        return Some((track[0][1], track[0][2]));
    }
    for w in track.windows(2) {
        if rel <= w[1][0] {
            let t = ((rel - w[0][0]) / (w[1][0] - w[0][0]).max(1e-3)).clamp(0.0, 1.0);
            return Some((w[0][1] + (w[1][1] - w[0][1]) * t, w[0][2] + (w[1][2] - w[0][2]) * t));
        }
    }
    let l = track[track.len() - 1];
    Some((l[1], l[2]))
}

impl App {
    pub fn panel_flags(&self) -> Vec<bool> {
        vec![self.show_pool, self.show_fx_lib, self.show_edit_index, self.show_subtitles, self.show_inspector, self.show_inspector_audio, self.show_mixer, self.show_mixer_audio, self.show_metadata, self.show_source, self.show_scopes_win, self.color.show_scope]
    }
    pub fn save_layout(&mut self, name: &str) {
        let l = Layout { panels: self.panel_flags(), splits: self.splits.iter().map(|(k, v)| (k.clone(), *v)).collect(), page: Some(self.page) };
        self.prefs.x.layouts.retain(|x| x.0 != name);
        self.prefs.x.layouts.push((name.to_string(), l));
        self.save_prefs();
        self.notify(format!("Layout „{name}“ gespeichert"));
    }
    pub fn load_layout(&mut self, name: &str) {
        let Some(l) = self.prefs.x.layouts.iter().find(|x| x.0 == name).map(|x| x.1.clone()) else {
            self.notify("Layout nicht gefunden");
            return;
        };
        let p = &l.panels;
        let g = |i: usize, d: bool| p.get(i).cloned().unwrap_or(d);
        self.show_pool = g(0, true);
        self.show_fx_lib = g(1, false);
        self.show_edit_index = g(2, false);
        self.show_subtitles = g(3, false);
        self.show_inspector = g(4, true);
        self.show_inspector_audio = g(5, false);
        self.show_mixer = g(6, false);
        self.show_mixer_audio = g(7, true);
        self.show_metadata = g(8, false);
        self.show_source = g(9, true);
        self.show_scopes_win = g(10, false);
        self.color.show_scope = g(11, true);
        self.splits = l.splits.iter().cloned().collect();
        if let Some(pg) = l.page {
            self.page = pg;
        }
        self.notify(format!("Layout „{name}“ geladen"));
    }

    pub fn load_version(&mut self, name: &str) {
        let Some(cid) = self.color_clip() else {
            self.notify("Kein Clip am Playhead");
            return;
        };
        let Some(c) = self.tlm().clip_mut(cid) else { return };
        // keep the current state in the current version first
        let cur = c.ext.version.clone();
        let g = c.grade.clone();
        if let Some(v) = c.ext.versions.iter_mut().find(|v| v.0 == cur) {
            v.1 = g;
        }
        if let Some(v) = c.ext.versions.iter().find(|v| v.0 == name).cloned() {
            c.set_grade(v.1);
            c.ext.version = name.to_string();
        }
        self.color.node = 0;
        self.label("Grading-Version laden");
        self.notify(format!("Grading-Version „{name}“ geladen"));
    }

    pub fn memory_store(&mut self, ch: char) {
        match self.color_clip().and_then(|id| self.tl().clip(id)).map(|c| c.grade.clone()) {
            Some(g) => {
                self.x.mem.insert(ch, g);
                self.notify(format!("Grade in Speicher {ch} gemerkt"));
            }
            None => self.notify("Kein Clip am Playhead"),
        }
    }
    pub fn memory_load(&mut self, ch: char) {
        let Some(g) = self.x.mem.get(&ch).cloned() else {
            self.notify(format!("Speicher {ch} ist leer"));
            return;
        };
        let ids: Vec<Id> = if self.sel.is_empty() { self.color_clip().into_iter().collect() } else { self.sel.iter().cloned().collect() };
        for id in &ids {
            if let Some(c) = self.tlm().clip_mut(*id) {
                c.set_grade(g.clone());
            }
        }
        self.label("Speicher laden");
        self.notify(format!("Speicher {ch} auf {} Clip(s) angewendet", ids.len()));
    }

    pub fn apply_grade_preset(&mut self, name: &str) {
        let node = builtin_presets().into_iter().find(|p| p.0 == name).map(|p| p.1).or_else(|| self.prefs.x.grade_presets.iter().find(|p| p.0 == name).map(|p| p.1.clone()));
        let Some(mut node) = node else { return };
        let Some(g) = self.grade_mut() else {
            self.notify(self.grade_missing());
            return;
        };
        node.label = format!("{:02} {}", g.nodes.len() + 1, node.label);
        g.nodes.push(node);
        let idx = g.nodes.len() - 1;
        self.color.node = idx;
        self.label("Voreinstellung");
        self.notify(format!("Voreinstellung „{name}“ als neuer Node angefügt"));
    }

    pub fn switch_playhead(&mut self, i: usize) {
        let cur = self.tl().playhead;
        self.x.playheads[self.x.active_ph] = cur;
        self.x.active_ph = i;
        let f = self.x.playheads[i];
        self.seek(f);
        self.notify(format!("Playhead {} aktiv", ["A", "B", "C", "D"][i]));
    }

    /// printer lights: ch 0 r, 1 g, 2 b, 3 master; one point = 1/40 offset
    pub fn printer_light(&mut self, ch: u8, d: f32, step: f32) {
        if self.grade_ref().is_none() {
            self.notify(self.grade_missing());
            return;
        }
        let ni = self.color.node;
        let delta = d * step * 0.025;
        let mut txt = String::new();
        if let Some(n) = self.grade_mut().and_then(|g| {
            let i = ni.min(g.nodes.len().saturating_sub(1));
            g.nodes.get_mut(i)
        }) {
            match ch {
                0 => n.offset.r += delta,
                1 => n.offset.g += delta,
                2 => n.offset.b += delta,
                _ => n.offset.y += delta,
            }
            txt = format!("Ausbelichtung  R {:+.0}  G {:+.0}  B {:+.0}  Hell {:+.0}", n.offset.r / 0.025, n.offset.g / 0.025, n.offset.b / 0.025, n.offset.y / 0.025);
        }
        self.label("Ausbelichtung");
        self.notify(txt);
    }

    pub fn run_script(&mut self, path: &std::path::Path) {
        let Ok(text) = std::fs::read_to_string(path) else {
            self.notify("Skript konnte nicht gelesen werden");
            return;
        };
        let mut n = 0;
        let mut unknown = vec![];
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let hit = Action::ALL.iter().find(|a| a.id().eq_ignore_ascii_case(l) || a.name().trim_end_matches(" …").eq_ignore_ascii_case(l.trim_end_matches(" …")));
            match hit {
                Some(a) => {
                    self.queue.push(*a);
                    n += 1;
                }
                None => unknown.push(l.to_string()),
            }
        }
        if unknown.is_empty() {
            self.notify(format!("Skript „{}“: {n} Befehl(e) ausgeführt", path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()));
        } else {
            self.notify(format!("Skript: {n} Befehl(e) ausgeführt, unbekannt: {}", unknown.join(", ")));
        }
    }

    /// pre-render the current clip into the render cache (background, with progress)
    pub fn cache_clip(&mut self) {
        if self.x.task.is_some() {
            self.notify("Es läuft bereits ein Hintergrundvorgang – bitte warten oder abbrechen");
            return;
        }
        let Some(c) = self.current_clip().and_then(|id| self.tl().clip(id).cloned()) else {
            self.notify("Bitte einen Clip auswählen");
            return;
        };
        let Some((w, h, opts, base)) = self.x.view_params.clone() else {
            self.notify("Bitte den Timeline-Viewer einmal anzeigen (Edit-Seite)");
            return;
        };
        if self.prefs.x.cache_mode == 0 {
            self.prefs.x.cache_mode = 2;
            self.save_prefs();
        }
        let budget = (400usize << 20) / (w * h * 4).max(1);
        let a = c.start;
        let b = c.end().min(a + budget as i64);
        let proj = self.project.clone();
        let tl = self.tl().clone();
        let name = c.name.clone();
        self.x.task = Some(BgTask::spawn(&format!("Render-Cache: {name}"), self.page, move |set, cancelled| {
            let r = crate::render::Renderer::new(&proj, w, h, opts);
            let mut src = crate::render::ExportSources::new(w, h);
            let mut out = vec![];
            let n = (b - a).max(1);
            for f in a..b {
                if cancelled() {
                    break;
                }
                set((f - a) as f32 / n as f32, &format!("Bild {} von {n}", f - a + 1));
                let img = r.render(&tl, f, &mut src);
                out.push((crate::extras::ext_hash(&base.to_le_bytes(), f as u64), w, h, img.to_rgba8()));
            }
            BgResult::Cache(out)
        }));
        if b < c.end() {
            self.notify(format!("Render-Cache: die ersten {} Bilder von „{name}“ (Speichergrenze 400 MB)", b - a));
        }
    }

    pub fn start_tracker(&mut self, forward: bool) {
        if self.x.task.is_some() {
            self.notify("Es läuft bereits ein Hintergrundvorgang");
            return;
        }
        if self.color.target != crate::grade_ui::GradeTarget::Clip {
            self.notify("Masken lassen sich nur beim Bearbeiten eines Clips verfolgen (oben „Bearbeiten: Clip“)");
            return;
        }
        let Some(cid) = self.color_clip() else {
            self.notify("Kein Clip am Playhead");
            return;
        };
        let ni = self.color.node;
        let c = self.tl().clip(cid).cloned().unwrap();
        let Some(win) = c.grade.nodes.get(ni).map(|n| n.window.clone()) else { return };
        if !win.enabled {
            self.notify("Bitte im aktuellen Node zuerst ein Fenster (Kreis/Rechteck) einschalten");
            return;
        }
        let ph = self.tl().playhead.clamp(c.start, c.end() - 1);
        let (a, b) = if forward { (ph, c.end() - 1) } else { (ph, c.start) };
        let proj = self.project.clone();
        let tl = self.tl().clone();
        let existing = win.track.clone();
        let start_rel = (ph - c.start) as f32;
        let base_off = crate::cmd_view::track_offset(&existing, start_rel).unwrap_or((0.0, 0.0));
        self.x.task = Some(BgTask::spawn(if forward { "Maske vorwärts verfolgen" } else { "Maske rückwärts verfolgen" }, self.page, move |set, cancelled| {
            let (w, h) = (320usize, 180usize);
            let opts = crate::render::RenderOpts { only_clip: Some(cid), bypass_grades: true, ..Default::default() };
            let r = crate::render::Renderer::new(&proj, w, h, opts);
            let mut src = crate::render::ExportSources::new(w, h);
            let gray = |img: &crate::imgops::Img| -> Vec<f32> { img.px.iter().map(|p| p[0] * 0.3 + p[1] * 0.59 + p[2] * 0.11).collect() };
            let first = gray(&r.render(&tl, a, &mut src));
            let mut px = ((win.cx + base_off.0) * w as f32).clamp(12.0, w as f32 - 13.0);
            let mut py = ((win.cy + base_off.1) * h as f32).clamp(12.0, h as f32 - 13.0);
            let tr = 10i32;
            let tmpl: Vec<f32> = (-tr..=tr).flat_map(|dy| (-tr..=tr).map(move |dx| (dx, dy))).map(|(dx, dy)| first[((py as i32 + dy) as usize) * w + (px as i32 + dx) as usize]).collect();
            let mut pts = vec![[start_rel, base_off.0, base_off.1]];
            let (sx0, sy0) = (px, py);
            let n = (b - a).abs().max(1);
            let step = if forward { 1 } else { -1 };
            let mut f = a + step;
            let mut k = 0;
            while (forward && f <= b) || (!forward && f >= b) {
                if cancelled() {
                    break;
                }
                k += 1;
                set(k as f32 / n as f32, &format!("Bild {k} von {n}"));
                let g = gray(&r.render(&tl, f, &mut src));
                let mut best = (f32::MAX, 0i32, 0i32);
                let sr = 12i32;
                for oy in -sr..=sr {
                    for ox in -sr..=sr {
                        let cx = px as i32 + ox;
                        let cy = py as i32 + oy;
                        if cx - tr < 0 || cy - tr < 0 || cx + tr >= w as i32 || cy + tr >= h as i32 {
                            continue;
                        }
                        let mut sad = 0.0;
                        let mut i = 0;
                        for dy in -tr..=tr {
                            let row = ((cy + dy) as usize) * w;
                            for dx in -tr..=tr {
                                sad += (g[row + (cx + dx) as usize] - tmpl[i]).abs();
                                i += 1;
                            }
                        }
                        if sad < best.0 {
                            best = (sad, ox, oy);
                        }
                    }
                }
                px += best.1 as f32;
                py += best.2 as f32;
                let rel = (f - (a - start_rel as i64)) as f32;
                pts.push([rel, base_off.0 + (px - sx0) / w as f32, base_off.1 + (py - sy0) / h as f32]);
                f += step;
            }
            // merge with existing data outside the tracked range
            let (lo, hi) = pts.iter().fold((f32::MAX, f32::MIN), |acc, p| (acc.0.min(p[0]), acc.1.max(p[0])));
            let mut all: Vec<[f32; 3]> = existing.into_iter().filter(|p| p[0] < lo || p[0] > hi).collect();
            all.extend(pts);
            all.sort_by(|x, y| x[0].partial_cmp(&y[0]).unwrap_or(std::cmp::Ordering::Equal));
            BgResult::Track(cid, ni, all)
        }));
    }

    pub fn remove_silence(&mut self, db: f32, min_secs: f32, pad: i64) {
        let fps = self.fps();
        let thr = crate::audio::db_to_gain(db);
        let tl = self.tl().clone();
        let clips: Vec<Clip> = if self.sel.is_empty() { tl.audio.first().map(|t| t.clips.clone()).unwrap_or_default() } else { tl.audio.iter().flat_map(|t| t.clips.iter()).filter(|c| self.sel.contains(&c.id)).cloned().collect() };
        if clips.is_empty() {
            self.notify("Keine Audioclips zum Prüfen (Audioclips auswählen oder Ton auf A1 legen)");
            return;
        }
        let mut ranges: Vec<(i64, i64)> = vec![];
        let mut waiting = false;
        for c in &clips {
            let Some(m) = self.project.media(c.media).cloned() else { continue };
            let Some(buf) = self.audio_cache.get(&m) else {
                waiting = true;
                continue;
            };
            let mut run_start: Option<i64> = None;
            for f in c.start..c.end() {
                let s = c.source_time(f, fps);
                let i0 = (s * 100.0) as usize;
                let i1 = ((s + 1.0 / fps) * 100.0).ceil() as usize;
                let pk = buf.peaks.get(i0.min(buf.peaks.len())..i1.min(buf.peaks.len())).map(|p| p.iter().cloned().fold(0.0, f32::max)).unwrap_or(0.0) * crate::audio::db_to_gain(c.volume_db);
                let silent = pk < thr;
                match (silent, run_start) {
                    (true, None) => run_start = Some(f),
                    (false, Some(st)) => {
                        if (f - st) as f32 >= min_secs * fps as f32 {
                            ranges.push((st + pad, f - pad));
                        }
                        run_start = None;
                    }
                    _ => {}
                }
            }
            if let Some(st) = run_start {
                if (c.end() - st) as f32 >= min_secs * fps as f32 {
                    ranges.push((st + pad, c.end() - pad));
                }
            }
        }
        if waiting && ranges.is_empty() {
            self.notify("Der Ton wird noch geladen – bitte in einem Moment erneut versuchen");
            return;
        }
        ranges.retain(|r| r.1 > r.0);
        ranges.sort();
        if ranges.is_empty() {
            self.notify(format!("Keine Stille unter {db:.0} dB länger als {min_secs:.1} s gefunden"));
            return;
        }
        let total: i64 = ranges.iter().map(|r| r.1 - r.0).sum();
        for (a, b) in ranges.iter().rev() {
            let (a, b) = (*a, *b);
            self.with_tl_ids(|tl, ids| crate::edit_ops::ripple_remove(tl, a, b, fps, ids));
        }
        self.label("Stille entfernen");
        self.notify(format!("{} stille Stelle(n) entfernt – {} kürzer", ranges.len(), fmt_tc(total, fps)));
    }

    pub fn run_view(&mut self, ctx: &Context, a: Action) {
        let fps = self.fps();
        let ph = self.tl().playhead;
        match a {
            // ------------------------------------------------ Anzeigen
            Action::BypassFx => {
                self.x.bypass_fx = !self.x.bypass_fx;
                self.tex_keys.clear();
                self.notify(if self.x.bypass_fx { "Effekte umgangen (nur Vorschau)" } else { "Effekte wieder aktiv" });
            }
            Action::BypassAll => {
                let byp = self.tl().all_clips().any(|c| c.grade.bypass);
                let on = !(byp && self.x.bypass_fx);
                self.x.bypass_fx = on;
                let tl = self.tlm();
                for t in tl.video.iter_mut() {
                    for c in t.clips.iter_mut() {
                        c.grade.bypass = on;
                    }
                }
                self.tex_keys.clear();
                self.notify(if on { "Farbe und Effekte umgangen" } else { "Farbe und Effekte wieder aktiv" });
            }
            Action::ToggleBroadcastSafe => {
                self.x.broadcast_safe = !self.x.broadcast_safe;
                self.tex_keys.clear();
                self.notify(if self.x.broadcast_safe { "Zu helle Stellen rot, zu dunkle blau markiert" } else { "Markierung zu heller und dunkler Stellen aus" });
            }
            Action::ToggleViewerQ => {
                self.x.viewer_source = !self.x.viewer_source;
                if !self.x.single_viewer {
                    ctx.memory_mut(|m| m.data.insert_temp(egui::Id::new("source_force"), self.x.viewer_source));
                }
                self.notify(if self.x.viewer_source { "Aktiv: Quell-Viewer" } else { "Aktiv: Timeline-Viewer" });
            }
            Action::ToggleSourceTape => {
                self.x.source_tape = !self.x.source_tape;
                self.notify(if self.x.source_tape { "Alle Quellen am Stück: die Wiedergabe läuft durch alle Clips des Bins" } else { "Einzelne Quelle: nur der geladene Clip" });
            }
            Action::ToggleSelTracks => {
                let (tv, ta) = (self.target_v, self.target_a);
                let tl = self.tlm();
                let mut txt = vec![];
                if let Some(t) = tl.video.get_mut(tv) {
                    t.enabled = !t.enabled;
                    txt.push(format!("V{} {}", tv + 1, if t.enabled { "an" } else { "aus" }));
                }
                if let Some(t) = tl.audio.get_mut(ta) {
                    t.mute = !t.mute;
                    txt.push(format!("A{} {}", ta + 1, if t.mute { "stumm" } else { "an" }));
                }
                self.label("Spuren ein/aus");
                self.notify(txt.join(", "));
            }
            Action::ToggleZoomAtMouse => {
                self.prefs.x.zoom_at_mouse_off = !self.prefs.x.zoom_at_mouse_off;
                self.save_prefs();
                self.notify(if self.prefs.x.zoom_at_mouse_off { "Zoomen um den Playhead" } else { "Zoomen um den Mauszeiger" });
            }
            Action::WaveZoomIn | Action::WaveZoomOut | Action::WaveZoomReset => {
                self.x.wave_zoom = match a {
                    Action::WaveZoomIn => (self.x.wave_zoom * 1.5).min(16.0),
                    Action::WaveZoomOut => (self.x.wave_zoom / 1.5).max(0.25),
                    _ => 1.0,
                };
                self.notify(format!("Waveform-Zoom {:.1}×", self.x.wave_zoom));
            }
            Action::ToggleSpell => {
                self.x.spell_check = !self.x.spell_check;
                self.notify(if self.x.spell_check { "Untertitel werden geprüft (doppelte Wörter, Leerzeichen, Satzanfang)" } else { "Textprüfung aus" });
            }
            Action::ToggleDupFrames => {
                self.x.show_dup_frames = !self.x.show_dup_frames;
                self.notify(if self.x.show_dup_frames { "Mehrfach verwendetes Material wird in der Timeline markiert" } else { "Duplizierte Frames ausgeblendet" });
            }
            Action::ToggleFilenames => {
                self.x.show_filenames = !self.x.show_filenames;
                self.notify(if self.x.show_filenames { "Timeline zeigt Dateinamen" } else { "Timeline zeigt Clipnamen" });
            }
            Action::ToggleSyncNames => {
                self.x.show_sync_names = !self.x.show_sync_names;
                self.notify(if self.x.show_sync_names { "Verknüpfter Ton wird im Videoclip genannt" } else { "Tonnamen ausgeblendet" });
            }
            Action::ToggleAudioLayers => {
                self.x.audio_layers = !self.x.audio_layers;
                self.notify(if self.x.audio_layers { "Clip-Pegel und Kanal werden im Clip angezeigt" } else { "Pegel und Kanal ausgeblendet" });
            }
            Action::ToggleSubLane => {
                self.x.hide_sub_lane = !self.x.hide_sub_lane;
                self.notify(if self.x.hide_sub_lane { "Untertitelbereich ausgeblendet" } else { "Untertitelbereich sichtbar" });
            }
            Action::ToggleHandles => {
                self.x.show_handles = !self.x.show_handles;
                self.notify(if self.x.show_handles { "Ausgewählter Clip zeigt sein restliches Material (Griffe)" } else { "Griffe ausgeblendet" });
            }
            Action::TogglePreviewMarks => {
                self.x.preview_marks = !self.x.preview_marks;
                self.notify(if self.x.preview_marks { "Vorschau: Länge des Quellclips ab Playhead wird angezeigt" } else { "Länge des Quellclips ausgeblendet" });
            }
            // ------------------------------------------------ Wiedergabe
            Action::Replay => match self.x.last_play_start {
                Some(f) => {
                    self.stop();
                    self.tlm().playhead = f;
                    self.start_play(1.0, false);
                }
                None => self.notify("Es wurde noch nichts wiedergegeben"),
            },
            Action::PlayPostroll => {
                self.x.return_to = Some(ph);
                self.x.stop_at = Some(ph + (fps * 2.0) as i64);
                self.stop();
                self.start_play(1.0, false);
                self.notify("2 Sekunden ab Playhead, dann zurück");
            }
            Action::StopReturn => {
                let back = self.x.last_play_start;
                self.stop();
                match back {
                    Some(f) => self.seek(f),
                    None => self.notify("Keine letzte Position"),
                }
            }
            Action::FastReverse | Action::FastForward | Action::SlowMo | Action::FastReview => {
                let rate = match a {
                    Action::FastReverse => -4.0,
                    Action::FastForward => 4.0,
                    Action::SlowMo => 0.5,
                    _ => (self.tl().end() as f64 / fps / 30.0).clamp(2.0, 16.0),
                };
                let source = self.source_focus(ctx) || self.page == Page::Media;
                self.stop();
                self.start_play(rate, source);
                self.notify(format!("{} ({:+.1}×)", a.name(), rate));
            }
            Action::PlayAroundClip => match self.current_clip().and_then(|id| self.tl().clip(id).cloned()) {
                Some(c) => self.play_range_pub(c.start, c.end()),
                None => self.notify("Kein Clip ausgewählt"),
            },
            Action::PlayAroundPh => {
                let d = (fps * 2.0) as i64;
                self.x.return_to = Some(ph);
                self.play_range_pub(ph - d, ph + d);
            }
            Action::PlayToOut => match self.tl().mark_out {
                Some(o) if o > ph => self.play_range_pub(ph, o),
                _ => self.notify("Kein Out-Punkt hinter dem Playhead"),
            },
            Action::PlayToEnd => {
                let e = self.tl().end();
                self.play_range_pub(ph, e);
            }
            Action::PlayToMarker => match self.tl().markers.iter().map(|m| m.frame).find(|f| *f > ph) {
                Some(f) => self.play_range_pub(ph, f),
                None => self.notify("Kein Marker hinter dem Playhead"),
            },
            Action::JumpLeft | Action::JumpRight => {
                let d = (fps * 10.0) as i64;
                self.seek(if a == Action::JumpLeft { ph - d } else { ph + d });
            }
            Action::Back10 | Action::Fwd10 => self.seek(if a == Action::Back10 { ph - 10 } else { ph + 10 }),
            Action::PrevKeyframe | Action::NextKeyframe => {
                let mut frames: Vec<i64> = self.tl().all_clips().flat_map(|c| c.keys.iter().map(move |k| c.start + k.frame)).collect();
                frames.sort();
                frames.dedup();
                let t = if a == Action::NextKeyframe { frames.into_iter().find(|f| *f > ph) } else { frames.into_iter().rev().find(|f| *f < ph) };
                match t {
                    Some(f) => self.seek(f),
                    None => self.notify("Kein weiterer Keyframe"),
                }
            }
            Action::PrevGap | Action::NextGap => {
                let gaps = crate::cmd_more::track_gaps(self.tl().video.get(self.target_v));
                let t = if a == Action::NextGap { gaps.iter().map(|g| g.0).find(|f| *f > ph) } else { gaps.iter().map(|g| g.0).rev().find(|f| *f < ph) };
                match t {
                    Some(f) => self.seek(f),
                    None => self.notify(format!("Keine weitere Lücke auf V{}", self.target_v + 1)),
                }
            }
            Action::ClearCache => {
                let n = self.x.cache.len();
                let mb: usize = self.x.cache.values().map(|v| v.2.len()).sum::<usize>() >> 20;
                self.x.cache.clear();
                self.x.cache_order.clear();
                self.notify(format!("Render-Cache gelöscht ({n} Bilder, {mb} MB frei)"));
            }
            Action::ManageCache => self.x.dlg = Some(XDialog::CacheManager),
            // ------------------------------------------------ Effekte
            Action::ToggleFxToolbar => {
                self.prefs.x.fx_toolbar_off = !self.prefs.x.fx_toolbar_off;
                self.save_prefs();
                if self.page != Page::Fx {
                    self.page = Page::Fx;
                }
                self.notify(if self.prefs.x.fx_toolbar_off { "Knoten-Toolbar ausgeblendet" } else { "Knoten-Toolbar sichtbar" });
            }
            Action::FxSettings => self.x.dlg = Some(XDialog::FxSettings),
            Action::MacroEditor => self.x.dlg = Some(XDialog::Macro { name: format!("Makro {}", self.prefs.x.macros.len() + 1) }),
            Action::ImportComp => {
                let Some(cid) = self.current_clip() else {
                    self.notify("Bitte zuerst einen Videoclip auswählen");
                    return;
                };
                let Some(f) = crate::dlg::file().add_filter("Komposition", &["swcomp", "json"]).pick_file() else {
                    self.notify("Import abgebrochen");
                    return;
                };
                match std::fs::read_to_string(&f).map_err(|e| e.to_string()).and_then(|s| serde_json::from_str::<CompGraph>(&s).map_err(|e| e.to_string())) {
                    Ok(g) => {
                        if let Some(c) = self.tlm().clip_mut(cid) {
                            c.comp = g;
                        }
                        self.label("Komposition importieren");
                        self.notify("Komposition importiert");
                    }
                    Err(e) => self.notify(format!("Datei ist keine Schnittwerk-Komposition: {e}")),
                }
            }
            Action::ExportComp => {
                let Some(c) = self.current_clip().and_then(|id| self.tl().clip(id).cloned()) else {
                    self.notify("Bitte einen Videoclip auswählen");
                    return;
                };
                let Some(p) = crate::dlg::file().add_filter("Komposition", &["swcomp"]).set_file_name(format!("{}.swcomp", c.name)).save_file() else {
                    self.notify("Export abgebrochen");
                    return;
                };
                match serde_json::to_string_pretty(&c.comp).map_err(|e| e.to_string()).and_then(|s| std::fs::write(&p, s).map_err(|e| e.to_string())) {
                    Ok(_) => self.notify(format!("Komposition gespeichert: {}", p.display())),
                    Err(e) => self.notify(format!("Speichern fehlgeschlagen: {e}")),
                }
            }
            Action::RenderCompSequence => {
                if self.x.task.is_some() {
                    self.notify("Es läuft bereits ein Hintergrundvorgang");
                    return;
                }
                let Some(c) = self.current_clip().and_then(|id| self.tl().clip(id).cloned()) else {
                    self.notify("Bitte einen Videoclip auswählen");
                    return;
                };
                let Some(dir) = crate::dlg::file().set_title("Zielordner für die Bildfolge").pick_folder() else {
                    self.notify("Abgebrochen");
                    return;
                };
                let (w, h) = (self.project.settings.width as usize, self.project.settings.height as usize);
                let proj = self.project.clone();
                let tl = self.tl().clone();
                let name: String = c.name.chars().map(|ch| if ch.is_alphanumeric() { ch } else { '_' }).collect();
                self.x.task = Some(BgTask::spawn(&format!("Bildfolge: {}", c.name), self.page, move |set, cancelled| {
                    let opts = crate::render::RenderOpts { only_clip: Some(c.id), ..Default::default() };
                    let r = crate::render::Renderer::new(&proj, w, h, opts);
                    let mut src = crate::render::ExportSources::new(w, h);
                    let n = c.duration.max(1);
                    for (i, f) in (c.start..c.end()).enumerate() {
                        if cancelled() {
                            return BgResult::Message(format!("Bildfolge abgebrochen nach {i} Bildern"));
                        }
                        set(i as f32 / n as f32, &format!("Bild {} von {n}", i + 1));
                        let img = r.render(&tl, f, &mut src);
                        let p = dir.join(format!("{name}_{i:05}.png"));
                        if let Some(im) = image::RgbaImage::from_raw(w as u32, h as u32, img.to_rgba8()) {
                            if let Err(e) = im.save(&p) {
                                return BgResult::Failed(format!("Bild konnte nicht gespeichert werden: {e}"));
                            }
                        }
                    }
                    BgResult::Message(format!("{n} Bilder nach {} geschrieben", dir.display()))
                }));
            }
            // ------------------------------------------------ Farbe
            Action::RenameNode => {
                let ni = self.color.node;
                match self.grade_ref().and_then(|g| g.nodes.get(ni)).map(|n| n.label.clone()) {
                    Some(l) => self.dialog = Some(Dialog::Rename { what: RenameTarget::GradeNode(0, ni), text: l }),
                    None => self.notify(self.grade_missing()),
                }
            }
            Action::ResetGradesKeepNodes => {
                let ids: Vec<Id> = if self.sel.is_empty() { self.color_clip().into_iter().collect() } else { self.sel.iter().cloned().collect() };
                for id in &ids {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        for n in c.grade.nodes.iter_mut() {
                            let (l, e) = (n.label.clone(), n.enabled);
                            *n = GradeNode::new(&l);
                            n.enabled = e;
                        }
                    }
                }
                self.label("Grades zurücksetzen");
                self.notify(format!("Grades von {} Clip(s) zurückgesetzt, Nodes bleiben", ids.len()));
            }
            Action::ResetAllGrades => {
                let tl = self.tlm();
                let mut n = 0;
                for t in tl.video.iter_mut() {
                    for c in t.clips.iter_mut() {
                        c.set_grade(Grade::default());
                        n += 1;
                    }
                }
                self.color.node = 0;
                self.label("Grade des Clips verwerfen");
                self.notify(format!("Grades aller {n} Clips zurückgesetzt"));
            }
            Action::NewVersion => match self.color_clip() {
                Some(cid) => {
                    let n = self.tl().clip(cid).map(|c| c.ext.versions.len()).unwrap_or(0) + 1;
                    self.x.dlg = Some(XDialog::Version { name: format!("Version {n}") });
                }
                None => self.notify("Kein Clip am Playhead"),
            },
            Action::DeleteVersion => {
                let Some(cid) = self.color_clip() else { return };
                let mut msg = "Der Clip hat keine gespeicherte Version".to_string();
                if let Some(c) = self.tlm().clip_mut(cid) {
                    let cur = c.ext.version.clone();
                    if !cur.is_empty() && c.ext.versions.iter().any(|v| v.0 == cur) {
                        c.ext.versions.retain(|v| v.0 != cur);
                        c.ext.version = c.ext.versions.first().map(|v| v.0.clone()).unwrap_or_default();
                        msg = format!("Version „{cur}“ gelöscht");
                    }
                }
                self.label("Version löschen");
                self.notify(msg);
            }
            Action::ApplyStill | Action::ApplyStillNode | Action::AppendStillNodes => {
                let still = self.x.sel_still.and_then(|id| self.project.stills.iter().find(|s| s.id == id)).or(self.project.stills.last()).cloned();
                let Some(st) = still else {
                    self.notify("Die Galerie ist leer – zuerst ein Standbild aufnehmen (Strg+Alt+G)");
                    return;
                };
                let ids: Vec<Id> = if self.sel.is_empty() { self.color_clip().into_iter().collect() } else { self.sel.iter().cloned().collect() };
                let ni = self.color.node;
                for id in &ids {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        match a {
                            Action::ApplyStill => c.set_grade(st.grade.clone()),
                            Action::ApplyStillNode => {
                                let src = st.grade.nodes.get(ni).or(st.grade.nodes.first()).cloned().unwrap_or_else(|| GradeNode::new("01"));
                                let i = ni.min(c.grade.nodes.len().saturating_sub(1));
                                if let Some(n) = c.grade.nodes.get_mut(i) {
                                    let l = n.label.clone();
                                    *n = src;
                                    n.label = l;
                                }
                            }
                            _ => c.grade.nodes.extend(st.grade.nodes.iter().cloned()),
                        }
                    }
                }
                self.label(a.name());
                self.notify(format!("{} („{}“) auf {} Clip(s)", a.name(), st.name, ids.len()));
            }
            Action::PrevStill | Action::NextStill => {
                let ids: Vec<Id> = self.project.stills.iter().map(|s| s.id).collect();
                if ids.is_empty() {
                    self.notify("Die Galerie ist leer");
                    return;
                }
                let cur = self.x.sel_still.and_then(|s| ids.iter().position(|x| *x == s)).unwrap_or(ids.len() - 1);
                let n = if a == Action::NextStill { (cur + 1) % ids.len() } else { (cur + ids.len() - 1) % ids.len() };
                self.x.sel_still = Some(ids[n]);
                let name = self.project.stills[n].name.clone();
                self.notify(format!("Standbild „{name}“ gewählt"));
            }
            Action::WipePrev | Action::WipeNext | Action::WipeStill | Action::WipeOff => {
                self.x.wipe = match a {
                    Action::WipePrev => Some(-1),
                    Action::WipeNext => Some(1),
                    Action::WipeStill => Some(0),
                    _ => None,
                };
                if self.x.wipe.is_some() && self.page != Page::Color {
                    self.page = Page::Color;
                }
                self.tex_keys.clear();
                self.notify(match self.x.wipe {
                    Some(-1) => "Wischblende: links der vorherige Clip",
                    Some(1) => "Wischblende: links der nächste Clip",
                    Some(_) => "Wischblende: links mit dem Grade des gewählten Standbilds",
                    None => "Geteiltes Bild aus",
                });
            }
            Action::PreviewMemory => self.memory_store('P'),
            Action::OriginalMemory => {
                let Some(cid) = self.color_clip() else {
                    self.notify("Kein Clip am Playhead");
                    return;
                };
                match self.x.orig_grades.get(&cid).cloned() {
                    Some(g) => {
                        if let Some(c) = self.tlm().clip_mut(cid) {
                            c.set_grade(g);
                        }
                        self.color.node = 0;
                        self.label("Zurück zum ersten Stand");
                        self.notify("Grade auf den Stand beim Öffnen des Clips zurückgesetzt");
                    }
                    None => self.notify("Für diesen Clip gibt es noch keinen Originalstand"),
                }
            }
            Action::ApplyPrev2Grade => {
                let Some(id) = self.color_clip() else { return };
                let list: Vec<(Id, Grade)> = self.tl().video_clips_ordered().iter().map(|c| (c.id, c.grade.clone())).collect();
                match list.iter().position(|c| c.0 == id) {
                    Some(pos) if pos >= 2 => {
                        let g = list[pos - 2].1.clone();
                        if let Some(c) = self.tlm().clip_mut(id) {
                            c.set_grade(g);
                        }
                        self.label("Grade übernehmen");
                        self.notify("Grading vom vorletzten Clip angewendet");
                    }
                    _ => self.notify("Kein vorletzter Clip"),
                }
            }
            Action::SaveGradePreset => self.x.dlg = Some(XDialog::GradePreset { name: format!("Eigene Voreinstellung {}", self.prefs.x.grade_presets.len() + 1) }),
            Action::NodeToSelected | Action::NodeToGroup | Action::AppendNodeToSelected => {
                let Some(cid) = self.color_clip() else {
                    self.notify("Kein Clip am Playhead");
                    return;
                };
                let ni = self.color.node;
                let src = self.tl().clip(cid).cloned().unwrap();
                let Some(node) = src.grade.nodes.get(ni).cloned() else { return };
                let targets: Vec<Id> = match a {
                    Action::NodeToGroup => self.tl().video.iter().flat_map(|t| t.clips.iter()).filter(|c| c.id != cid && if src.color != ClipColor::None { c.color == src.color } else { c.media == src.media }).map(|c| c.id).collect(),
                    _ => self.sel.iter().cloned().filter(|id| *id != cid).collect(),
                };
                if targets.is_empty() {
                    self.notify(if a == Action::NodeToGroup { "Keine weiteren Clips in der Gruppe (gleiche Clipfarbe bzw. gleiche Quelle)" } else { "Bitte weitere Clips auswählen (Strg+Klick in der Clipleiste)" });
                    return;
                }
                for id in &targets {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        if a == Action::AppendNodeToSelected {
                            c.grade.nodes.push(node.clone());
                        } else {
                            while c.grade.nodes.len() <= ni {
                                let l = format!("{:02}", c.grade.nodes.len() + 1);
                                c.grade.nodes.push(GradeNode::new(&l));
                            }
                            c.grade.nodes[ni] = node.clone();
                        }
                    }
                }
                self.label(a.name());
                self.notify(format!("{}: {} Clip(s)", a.name(), targets.len()));
            }
            Action::PrinterLights => {
                self.x.printer_lights = !self.x.printer_lights;
                self.notify(if self.x.printer_lights { "Ausbelichtung: 7/4 Rot ±, 8/5 Grün ±, 9/6 Blau ±, +/− Helligkeit" } else { "Ausbelichtungs-Tasten aus (Ziffern schneiden wieder Winkel)" });
            }
            Action::TrackForward => self.start_tracker(true),
            Action::TrackBackward => self.start_tracker(false),
            Action::AiMaskPerson => self.ai_person(),
            Action::AiMaskObject => self.ai_pick(),
            Action::AiMaskCompute => self.ai_compute(),
            Action::AiMaskClear => self.ai_clear(),
            Action::TrackClear => {
                let Some(cid) = self.color_clip() else { return };
                let ni = self.color.node;
                if let Some(n) = self.tlm().clip_mut(cid).and_then(|c| c.grade.nodes.get_mut(ni)) {
                    n.window.track.clear();
                }
                self.label("Tracking löschen");
                self.notify("Tracking-Daten des Fensters gelöscht");
            }
            // ------------------------------------------------ Ton
            Action::BusFormat => self.x.dlg = Some(XDialog::BusFormat),
            Action::BusAssign => self.x.dlg = Some(XDialog::BusAssign),
            Action::MixerPresets => self.x.dlg = Some(XDialog::MixPresets { name: format!("Mischung {}", self.prefs.x.mixer_presets.len() + 1) }),
            Action::LinkGroup | Action::VcaAssign => self.x.dlg = Some(XDialog::Groups),
            Action::PatchIO => self.x.dlg = Some(XDialog::Patch { outputs: crate::audio::AudioEngine::output_devices(), inputs: crate::audio::AudioEngine::input_devices() }),
            Action::TestTone => self.x.dlg = Some(XDialog::TestTone { freq: 1000.0, db: -18.0 }),
            Action::SyncSettings => {
                if self.prefs.x.sync_min_conf <= 0.0 {
                    self.prefs.x.sync_min_conf = 0.3;
                }
                if self.prefs.x.sync_range_secs <= 0.0 {
                    self.prefs.x.sync_range_secs = 60.0;
                }
                self.x.dlg = Some(XDialog::SyncSettings);
            }
            Action::SoloExclusive => {
                let t = self.audio_sel_track.min(self.tl().audio.len().saturating_sub(1));
                let tl = self.tlm();
                for (i, tr) in tl.audio.iter_mut().enumerate() {
                    tr.solo = i == t;
                }
                self.label("Nur die gewählte Spur hören");
                self.notify(format!("Nur A{} ist zu hören (Solo)", t + 1));
            }
            Action::BatchFadeSettings => {
                if self.project.ext.batch_fade_frames <= 0 {
                    self.project.ext.batch_fade_frames = (fps / 2.0).round() as i64;
                }
                self.x.dlg = Some(XDialog::BatchFade);
            }
            Action::BatchFadeApply => {
                let len = if self.project.ext.batch_fade_frames > 0 { self.project.ext.batch_fade_frames } else { (fps / 2.0).round() as i64 };
                let mode = self.project.ext.batch_fade_mode;
                let sel = self.sel.clone();
                let all = sel.is_empty();
                let mut n = 0;
                let tl = self.tlm();
                for t in tl.audio.iter_mut() {
                    let k = t.clips.len();
                    for i in 0..k {
                        if !all && !sel.contains(&t.clips[i].id) {
                            continue;
                        }
                        let prev_end = if i > 0 { Some(t.clips[i - 1].end()) } else { None };
                        let next_start = t.clips.get(i + 1).map(|c| c.start);
                        let c = &mut t.clips[i];
                        let l = len.min(c.duration / 2).max(1);
                        if mode == 0 && prev_end == Some(c.start) {
                            c.transition_in = Some(Transition { kind: TransitionKind::AudioCrossfade, frames: l });
                            c.fade_in = l;
                        } else {
                            c.fade_in = l;
                        }
                        if !(mode == 0 && next_start == Some(c.end())) {
                            c.fade_out = l;
                        }
                        n += 1;
                    }
                }
                self.label("Batch-Überblendung");
                self.notify(format!("Überblendungen für {n} Audioclip(s) ({} Bilder)", len));
            }
            Action::ClipInfo => self.x.dlg = Some(XDialog::ClipInfo),
            Action::ToggleGainLine => {
                self.x.hide_gain_line = !self.x.hide_gain_line;
                self.notify(if self.x.hide_gain_line { "Clip-Gain-Linie ausgeblendet" } else { "Clip-Gain-Linie sichtbar" });
            }
            Action::MonitorDim | Action::MonitorMono | Action::MonitorMute => {
                let mut s = self.engine.shared.lock().unwrap();
                let (name, on) = match a {
                    Action::MonitorDim => {
                        s.dim = !s.dim;
                        ("Dim (−20 dB)", s.dim)
                    }
                    Action::MonitorMono => {
                        s.mono_mon = !s.mono_mon;
                        ("Mono", s.mono_mon)
                    }
                    _ => {
                        s.mute_mon = !s.mute_mon;
                        ("Stumm", s.mute_mon)
                    }
                };
                drop(s);
                self.notify(format!("Monitoring {name}: {}", if on { "an" } else { "aus" }));
            }
            // ------------------------------------------------ Arbeitsbereich
            Action::TogglePageBar => {
                self.prefs.x.hide_page_bar = !self.prefs.x.hide_page_bar;
                self.save_prefs();
                self.notify(if self.prefs.x.hide_page_bar { "Seitenleiste ausgeblendet – Seiten über Ansicht → Seite öffnen" } else { "Seitenleiste sichtbar" });
            }
            Action::ToggleSingleViewer => {
                self.x.single_viewer = !self.x.single_viewer;
                if self.page != Page::Edit {
                    self.page = Page::Edit;
                }
                self.notify(if self.x.single_viewer { "Ein Viewer – Q wechselt zwischen Quelle und Timeline" } else { "Zwei Viewer" });
            }
            Action::TogglePoolWindow => {
                self.x.show_pool_window = !self.x.show_pool_window;
                self.notify(if self.x.show_pool_window { "Media-Pool-Fenster geöffnet" } else { "Media-Pool-Fenster geschlossen" });
            }
            Action::ToggleAudioViewer => {
                self.x.show_audio_viewer = !self.x.show_audio_viewer;
                if self.x.show_audio_viewer && self.page != Page::Audio {
                    self.page = Page::Audio;
                }
                self.notify(if self.x.show_audio_viewer { "Vorschau auf der Ton-Seite geöffnet" } else { "Vorschau auf der Ton-Seite geschlossen" });
            }
            Action::ToggleEnhancedViewer => {
                self.x.enhanced_viewer = !self.x.enhanced_viewer;
                self.notify(if self.x.enhanced_viewer { "Vorschau vergrößert – Seitenfenster ausgeblendet" } else { "Normaler Viewer" });
            }
            Action::SaveLayout => self.x.dlg = Some(XDialog::Layout { name: format!("Layout {}", self.prefs.x.layouts.len() + 1) }),
            Action::BurnIn => self.x.dlg = Some(XDialog::BurnIn { tc: self.project.render.burn_timecode, name: self.project.render.burn_clipname }),
            Action::ShowGallery => {
                self.page = Page::Color;
                self.color.left_tab = 0;
                self.notify("Galerie (links auf der Farbe-Seite)");
            }
            Action::KeywordManager => self.x.dlg = Some(XDialog::Keywords { new_kw: String::new() }),
            Action::PeopleManager => self.x.dlg = Some(XDialog::People { new_name: String::new() }),
            Action::SceneDetector => {
                let t = if self.prefs.x.scene_threshold > 0.0 { self.prefs.x.scene_threshold } else { 0.35 };
                self.x.dlg = Some(XDialog::Scene { threshold: t });
            }
            Action::TimecodeWindow => {
                self.x.show_tc_window = !self.x.show_tc_window;
                self.notify(if self.x.show_tc_window { "Timecode-Fenster geöffnet" } else { "Timecode-Fenster geschlossen" });
            }
            Action::RemoteGrading => {
                if self.x.remote.is_none() {
                    self.run_view(ctx, Action::RemoteMonitoring);
                }
                self.x.dlg = Some(XDialog::Remote);
            }
            Action::RemoteMonitoring => {
                if let Some(r) = self.x.remote.take() {
                    r.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                    self.notify("Vorschau im Netz beendet");
                } else {
                    match crate::extras::start_remote(8090) {
                        Ok(r) => {
                            let addr = r.addr.clone();
                            self.x.remote = Some(r);
                            self.x.dlg = Some(XDialog::Remote);
                            self.notify(format!("Vorschau im Netz läuft: {addr}"));
                        }
                        Err(e) => self.notify(format!("Vorschau im Netz konnte nicht starten: {e}")),
                    }
                }
            }
            Action::RemoteRendering => self.x.dlg = Some(XDialog::RemoteRender { folder: String::new() }),
            Action::DisplayLutFile => {
                if let Some(f) = crate::dlg::file().add_filter("3D-LUT", &["cube"]).pick_file() {
                    let p = f.to_string_lossy().to_string();
                    match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| crate::color::Lut3d::parse(&t)) {
                        Ok(_) => {
                            self.prefs.x.display_lut = Some(p);
                            self.save_prefs();
                            self.tex_keys.clear();
                            self.notify("Bildschirm-LUT geladen (wirkt nur auf die Anzeige, nicht auf den Export)");
                        }
                        Err(e) => self.notify(format!("LUT nicht lesbar: {e}")),
                    }
                } else {
                    self.notify("Abgebrochen");
                }
            }
            Action::ScriptsFolder => {
                let d = scripts_dir();
                let _ = std::fs::create_dir_all(&d);
                let ex = d.join("Beispiel – Rohschnitt aufräumen.txt");
                if !ex.exists() {
                    let _ = std::fs::write(&ex, "# Jede Zeile ist ein Befehl (Name wie im Menü)\n# Zeilen mit # sind Kommentare\nLeere Spuren löschen\nAlle Lücken schließen\nGanze Timeline anzeigen\nProjekt speichern\n");
                }
                let _ = !crate::dlg::headless() && std::process::Command::new("explorer").arg(&d).spawn().is_ok();
                self.notify(format!("Skriptordner geöffnet: {}", d.display()));
            }
            Action::WatchFolder => self.x.dlg = Some(XDialog::Watch { folder: self.prefs.x.watch_folder.clone().unwrap_or_default() }),
            Action::PhotoExport | Action::PhotoExportAll | Action::PhotoReset | Action::PhotoRotate => self.photo_action(a),
            other => self.notify(format!("„{}“ ist auf dieser Seite nicht verfügbar", other.name())),
        }
    }

    pub fn play_range_pub(&mut self, a: i64, b: i64) {
        let a = a.max(0);
        self.stop();
        self.tlm().playhead = a;
        self.start_play(1.0, false);
        if let Some(p) = &mut self.play {
            p.in_out = Some((a, b.max(a + 1)));
        }
    }

    pub fn save_mix_preset(&mut self, name: &str) {
        let v: Vec<MixPreset> = self.tl().audio.iter().map(|t| MixPreset { volume_db: t.volume_db, pan: t.pan, eq: t.eq.clone(), dynamics: t.dynamics.clone() }).collect();
        self.prefs.x.mixer_presets.retain(|p| p.0 != name);
        self.prefs.x.mixer_presets.push((name.to_string(), v));
        self.save_prefs();
        self.notify(format!("Mischpult-Voreinstellung „{name}“ gespeichert"));
    }
    pub fn load_mix_preset(&mut self, name: &str) {
        let Some(v) = self.prefs.x.mixer_presets.iter().find(|p| p.0 == name).map(|p| p.1.clone()) else { return };
        let tl = self.tlm();
        for (t, p) in tl.audio.iter_mut().zip(v.iter()) {
            t.volume_db = p.volume_db;
            t.pan = p.pan;
            t.eq = p.eq.clone();
            t.dynamics = p.dynamics.clone();
        }
        self.label("Mischpult-Voreinstellung");
        self.notify(format!("Mischpult-Voreinstellung „{name}“ geladen"));
    }
}
