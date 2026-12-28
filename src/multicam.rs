//! Audio sync of timeline clips, multicam clips (angles synced by sound),
//! angle cutting/switching and the multicam viewer.
use crate::app::*;
use crate::edit_ops;
use crate::model::*;
use crate::render::{RenderOpts, Renderer, ViewerSources};
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};
use std::collections::HashSet;
use std::hash::{Hash, Hasher};

pub enum SyncKind {
    /// clips of the timeline: groups of linked clips, index 0 = reference
    Timeline { units: Vec<(Vec<Id>, i64, f64)> },
    /// media pool items for a new multicam clip, index 0 = reference
    Multicam { media: Vec<Id>, name: String },
}

pub struct SyncJob {
    pub kind: SyncKind,
    pub rx: std::sync::mpsc::Receiver<SyncMsg>,
}

pub enum SyncMsg {
    Progress(usize, usize),
    Done(Vec<(f64, f32)>),
    Failed(String),
}

fn spawn_analysis(paths: Vec<String>) -> std::sync::mpsc::Receiver<SyncMsg> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let n = paths.len();
        let mut envs = vec![];
        for (i, p) in paths.iter().enumerate() {
            let _ = tx.send(SyncMsg::Progress(i, n));
            match crate::media::decode_audio(p) {
                Some(b) => envs.push(crate::sync::onset_envelope(&b)),
                None => {
                    let _ = tx.send(SyncMsg::Failed(format!("Ton von „{}“ konnte nicht gelesen werden", std::path::Path::new(p).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())));
                    return;
                }
            }
        }
        let _ = tx.send(SyncMsg::Progress(n, n));
        let mut out = vec![(0.0, 1.0)];
        for e in envs.iter().skip(1) {
            out.push(crate::sync::find_offset(&envs[0], e));
        }
        let _ = tx.send(SyncMsg::Done(out));
    });
    rx
}

impl App {
    /// "Clips über Ton synchronisieren": aligns the selected timeline clips (and
    /// their linked partners) to the first one by their sound.
    pub fn start_sync_timeline(&mut self) {
        if self.sync_job.is_some() {
            self.notify("Synchronisierung läuft bereits …");
            return;
        }
        let tl = self.tl().clone();
        let mut seen: HashSet<Id> = HashSet::new();
        // (clip ids, start of the sound clip, source_in of the sound clip, media)
        let mut units: Vec<(Vec<Id>, i64, f64, MediaItem, bool)> = vec![];
        let mut sel: Vec<&Clip> = tl.all_clips().filter(|c| self.sel.contains(&c.id)).collect();
        sel.sort_by_key(|c| c.start);
        for c in sel {
            if seen.contains(&c.id) {
                continue;
            }
            let group: Vec<&Clip> = match c.link {
                Some(l) => tl.all_clips().filter(|o| o.link == Some(l)).collect(),
                None => vec![c],
            };
            for g in &group {
                seen.insert(g.id);
            }
            // the clip that carries the sound: prefer one on an audio track
            let sound = group
                .iter()
                .find(|g| tl.find_clip(g.id).map(|x| x.0) == Some(TrackKind::Audio) && self.project.media(g.media).is_some_and(|m| m.has_audio && !m.path.is_empty()))
                .or_else(|| group.iter().find(|g| self.project.media(g.media).is_some_and(|m| m.has_audio && !m.path.is_empty())));
            if let Some(s) = sound {
                let m = self.project.media(s.media).cloned().unwrap();
                let audio_only = m.kind == MediaKind::Audio;
                units.push((group.iter().map(|g| g.id).collect(), s.start, s.source_in, m, audio_only));
            }
        }
        if units.len() < 2 {
            self.notify("Bitte mindestens zwei Clips mit Ton auswählen (z. B. Kamera und externer Recorder)");
            return;
        }
        // reference: an external sound recording if present, else the earliest clip
        if let Some(i) = units.iter().position(|u| u.4) {
            let r = units.remove(i);
            units.insert(0, r);
        }
        let paths = units.iter().map(|u| u.3.path.clone()).collect();
        let rx = spawn_analysis(paths);
        self.busy = Some((format!("Ton wird verglichen (0/{}) …", units.len()), std::time::Instant::now()));
        self.sync_job = Some(SyncJob { kind: SyncKind::Timeline { units: units.into_iter().map(|u| (u.0, u.1, u.2)).collect() }, rx });
    }

    /// "Mehrkamera-Clip erstellen": selected media pool clips become angles, synced by sound.
    pub fn start_multicam(&mut self) {
        if self.sync_job.is_some() {
            self.notify("Synchronisierung läuft bereits …");
            return;
        }
        let mut items: Vec<MediaItem> = self.project.media.iter().filter(|m| self.sel_media.contains(&m.id) && m.has_audio && !m.path.is_empty() && matches!(m.kind, MediaKind::Video | MediaKind::Audio)).cloned().collect();
        items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        if items.iter().filter(|m| m.kind == MediaKind::Video).count() < 1 || items.len() < 2 {
            self.notify("Bitte im Media Pool mindestens zwei Clips mit Ton auswählen (mindestens ein Video)");
            return;
        }
        if let Some(i) = items.iter().position(|m| m.kind == MediaKind::Audio) {
            let r = items.remove(i);
            items.insert(0, r);
        }
        let n = self.project.media.iter().filter(|m| m.multicam).count() + 1;
        let rx = spawn_analysis(items.iter().map(|m| m.path.clone()).collect());
        self.busy = Some((format!("Ton wird verglichen (0/{}) …", items.len()), std::time::Instant::now()));
        self.sync_job = Some(SyncJob { kind: SyncKind::Multicam { media: items.iter().map(|m| m.id).collect(), name: format!("Mehrkamera {n}") }, rx });
    }

    pub fn poll_sync(&mut self) {
        let Some(job) = &self.sync_job else { return };
        let mut result = None;
        while let Ok(m) = job.rx.try_recv() {
            match m {
                SyncMsg::Progress(i, n) => {
                    self.busy = Some((if i < n { format!("Ton wird gelesen ({}/{n}) …", i + 1) } else { "Ton wird verglichen …".to_string() }, std::time::Instant::now()));
                }
                SyncMsg::Done(r) => result = Some(Ok(r)),
                SyncMsg::Failed(e) => result = Some(Err(e)),
            }
        }
        let Some(result) = result else { return };
        let job = self.sync_job.take().unwrap();
        self.busy = None;
        let offsets = match result {
            Ok(o) => o,
            Err(e) => {
                self.notify(format!("Synchronisieren fehlgeschlagen: {e}"));
                return;
            }
        };
        let weak = offsets.iter().skip(1).filter(|o| o.1 < 0.5).count();
        let fps = self.fps();
        match job.kind {
            SyncKind::Timeline { units } => {
                let (_, rstart, rsi) = units[0].clone();
                for (i, (ids, start, si)) in units.iter().enumerate().skip(1) {
                    let l = offsets[i].0;
                    let new_start = rstart as f64 + fps * (l - rsi + si);
                    let delta = new_start.round() as i64 - start;
                    for id in ids {
                        if let Some(c) = self.tlm().clip_mut(*id) {
                            c.start += delta;
                        }
                    }
                }
                // keep everything right of zero
                let min = self.tl().all_clips().map(|c| c.start).min().unwrap_or(0);
                if min < 0 {
                    let tl = self.tlm();
                    for t in tl.video.iter_mut().chain(tl.audio.iter_mut()) {
                        for c in t.clips.iter_mut() {
                            c.start -= min;
                        }
                    }
                }
                self.tlm().sort_clips();
                self.label("Über Ton synchronisieren");
                self.notify(if weak > 0 { format!("Synchronisiert – bei {weak} Clip(s) war der Ton unsicher, bitte prüfen") } else { "Clips über den Ton synchronisiert".to_string() });
            }
            SyncKind::Multicam { media, name } => self.build_multicam(media, name, offsets, weak),
        }
    }

    fn build_multicam(&mut self, media: Vec<Id>, name: String, offsets: Vec<(f64, f32)>, weak: usize) {
        let ph = self.tl().playhead;
        let vt = self.target_v;
        let at = self.target_a;
        let bin = self.current_bin;
        let (angle, sel) = build_multicam_in(&mut self.project, &media, &name, &offsets, bin, vt, at, ph);
        self.sel.clear();
        self.sel.extend(sel);
        self.mc_view = true;
        self.label("Mehrkamera-Clip");
        self.notify(if weak > 0 { format!("„{name}“ erstellt – bei {weak} Winkel(n) war der Ton unsicher, bitte prüfen") } else { format!("„{name}“ mit {angle} Winkeln erstellt – Zifferntasten schneiden auf den Winkel") });
    }

    /// multicam clip on a video track under the playhead: (track index, clip)
    pub fn multicam_at_playhead(&self) -> Option<(usize, Clip)> {
        let tl = self.tl();
        let ph = tl.playhead;
        let mut found = None;
        for (ti, t) in tl.video.iter().enumerate() {
            if let Some(c) = t.clips.iter().find(|c| ph >= c.start && ph < c.end() && self.project.media(c.media).is_some_and(|m| m.multicam)) {
                if found.is_none() || ti == self.target_v {
                    found = Some((ti, c.clone()));
                }
            }
        }
        found
    }

    pub fn multicam_angles(&self, c: &Clip) -> Vec<String> {
        self.project
            .media(c.media)
            .and_then(|m| m.compound_timeline)
            .and_then(|tid| self.project.timelines.iter().find(|t| t.id == tid))
            .map(|t| t.video.iter().map(|tr| tr.name.clone()).collect())
            .unwrap_or_default()
    }

    /// cut to (or, with `cut == false`, switch the current section to) angle `n`
    pub fn multicam_angle(&mut self, n: usize, cut: bool) {
        let Some((ti, c)) = self.multicam_at_playhead() else {
            self.notify("Kein Mehrkamera-Clip am Playhead – im Media Pool Clips auswählen und „Mehrkamera-Clip erstellen“");
            return;
        };
        let count = self.multicam_angles(&c).len();
        if n >= count {
            self.notify(format!("Winkel {} gibt es nicht – dieser Mehrkamera-Clip hat {count} Winkel", n + 1));
            return;
        }
        let ph = self.tl().playhead;
        let fps = self.fps();
        if cut && ph > c.start {
            let mut only = HashSet::new();
            only.insert(c.id);
            let mut next = self.project.next_id;
            let mut idf = || {
                next += 1;
                next
            };
            edit_ops::split_at(self.project.timeline_mut().unwrap(), ph, fps, &mut idf, Some(&only));
            self.project.next_id = next;
            if let Some(r) = self.tlm().video[ti].clips.iter_mut().find(|x| x.start == ph) {
                r.angle = n;
            }
            self.label("Mehrkamera-Schnitt");
        } else if let Some(x) = self.tlm().clip_mut(c.id) {
            x.angle = n;
            self.label("Winkel wechseln");
        }
        self.notify(format!("Winkel {}", n + 1));
    }

    fn render_angle_tex(&mut self, ui: &Ui, idx: usize, c: &Clip, px_w: f32) -> Option<egui::TextureId> {
        let m = self.project.media(c.media)?;
        let tid = m.compound_timeline?;
        let sub = self.project.timelines.iter().find(|t| t.id == tid)?;
        let fps = self.project.fps();
        let sf = (c.source_time(self.tl().playhead, fps) * fps).round() as i64;
        let s = &self.project.settings;
        let aspect = s.width as f32 / s.height.max(1) as f32;
        let w = ((px_w * ui.ctx().pixels_per_point()).clamp(64.0, 640.0) as usize / 2 * 2).max(2);
        let h = ((w as f32 / aspect) as usize / 2 * 2).max(2);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_vec(sub).unwrap_or_default().hash(&mut hasher);
        (sf, w, h, idx).hash(&mut hasher);
        let key = hasher.finish();
        let name = format!("mc_angle_{idx}");
        if self.tex_keys.get(&name) == Some(&key) {
            if let Some(t) = self.tex.get(&name) {
                return Some(t.id());
            }
        }
        let r = Renderer::new(&self.project, w, h, RenderOpts::default());
        let mut src = ViewerSources { svc: &self.frames, max_w: w, max_h: h, owner_salt: 7 + idx as Id, all_ready: true, use_proxy: self.prefs.use_proxies };
        let img = r.render_tracks(sub, sf, &mut src, Some(idx));
        let ready = src.all_ready;
        let rgba = img.to_rgba8();
        let id = self.tex_from(ui.ctx(), &name, if ready { key } else { key ^ 1 }, w, h, &rgba);
        if !ready {
            self.tex_keys.insert(name, 0);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(20));
        }
        Some(id)
    }

    /// grid of all angles; click = cut to the angle, Alt+click = switch without cut
    pub fn multicam_viewer(&mut self, ui: &mut Ui) {
        let Some((_, c)) = self.multicam_at_playhead() else {
            ui.label(RichText::new("Kein Mehrkamera-Clip am Playhead").color(TXT_DIM));
            return;
        };
        let names = self.multicam_angles(&c);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Mehrkamera – {}", c.name)).color(TXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Quellclip zeigen").on_hover_text("Zurück zum normalen Quell-Viewer").clicked() {
                    self.mc_view = false;
                }
            });
        });
        let n = names.len().max(1);
        let cols = if n <= 1 {
            1
        } else if n <= 4 {
            2
        } else if n <= 9 {
            3
        } else {
            4
        };
        let rows = n.div_ceil(cols);
        let avail = ui.available_rect_before_wrap();
        let avail = Rect::from_min_max(avail.min, pos2(avail.max.x, avail.max.y - 22.0));
        let cw = avail.width() / cols as f32;
        let ch = avail.height() / rows as f32;
        let (resp_rect, _) = ui.allocate_exact_size(avail.size(), Sense::hover());
        let alt = ui.input(|i| i.modifiers.alt);
        for (i, nm) in names.iter().enumerate() {
            let cell = Rect::from_min_size(pos2(resp_rect.left() + (i % cols) as f32 * cw, resp_rect.top() + (i / cols) as f32 * ch), vec2(cw, ch)).shrink(2.0);
            let r = crate::viewer::fit_rect(cell, self.project.settings.width as f32 / self.project.settings.height.max(1) as f32);
            let p = ui.painter_at(cell);
            p.rect_filled(cell, 0.0, Color32::BLACK);
            if let Some(t) = self.render_angle_tex(ui, i, &c, r.width()) {
                p.image(t, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            let active = c.angle == i;
            let resp = ui.interact(cell, ui.id().with(("mc_cell", i)), Sense::click());
            if active {
                p.rect_stroke(r, 0.0, Stroke::new(3.0, Color32::from_rgb(230, 60, 60)), egui::StrokeKind::Inside);
            } else if resp.hovered() {
                p.rect_stroke(r, 0.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
            }
            p.rect_filled(Rect::from_min_size(r.min, vec2(r.width().min(220.0), 18.0)), 0.0, Color32::from_black_alpha(160));
            p.text(r.min + vec2(5.0, 9.0), Align2::LEFT_CENTER, format!("{}  {}", i + 1, nm), FontId::proportional(11.0), Color32::WHITE);
            if resp.on_hover_text("Klick: auf diesen Winkel schneiden · Alt+Klick: Winkel ohne Schnitt wechseln").clicked() {
                self.multicam_angle(i, !alt);
            }
        }
        ui.label(RichText::new("Tasten 1–9: schneiden · Alt+1–9: Winkel wechseln · während der Wiedergabe live schneiden").size(10.5).color(TXT_DIM));
        let _ = resp_rect;
    }
}

/// Builds a multicam clip (angles = video items, synced by `offsets`) and places it with
/// the reference sound into the current timeline at `ph`. Returns (angles, new clip ids).
#[allow(clippy::too_many_arguments)]
pub fn build_multicam_in(project: &mut Project, media: &[Id], name: &str, offsets: &[(f64, f32)], bin: Id, target_v: usize, target_a: usize, ph: i64) -> (usize, Vec<Id>) {
let mut out_sel = vec![];
    let fps = project.fps();
    let items: Vec<MediaItem> = media.iter().filter_map(|id| project.media(*id).cloned()).collect();
    // start of each item (seconds) relative to the reference
    let starts: Vec<f64> = offsets.iter().map(|o| o.0).collect();
    let min = starts.iter().cloned().fold(f64::MAX, f64::min);
    let frames: Vec<i64> = starts.iter().map(|s| ((s - min) * fps).round() as i64).collect();
    let tid = project.id();
    let mut sub = Timeline {
        id: tid,
        name: name.to_string(),
        video: vec![],
        audio: vec![],
        markers: vec![],
        mark_in: None,
        mark_out: None,
        playhead: 0,
        start_tc: 0,
        master_db: 0.0,
        bin: bin,
        created: now_string(),
        subtitles: vec![],
        sub_style: SubStyle::default(),
        ext: Default::default(),
        blanking: 0.0,
    };
    let mut angle = 0;
    for (i, m) in items.iter().enumerate() {
        if m.kind != MediaKind::Video {
            continue;
        }
        let tr_id = project.id();
        let mut t = Track::new(tr_id, TrackKind::Video, angle);
        t.name = format!("Winkel {} – {}", angle + 1, m.name);
        let dur = (m.duration * fps).round().max(1.0) as i64;
        let c = edit_ops::new_clip(project, m, frames[i], dur, 0.0);
        t.clips.push(c);
        sub.video.push(t);
        angle += 1;
    }
    let tr_id = project.id();
    sub.audio.push(Track::new(tr_id, TrackKind::Audio, 0));
    let total = sub.video.iter().flat_map(|t| t.clips.iter()).map(|c| c.end()).max().unwrap_or(1);
    let mid = project.id();
    let mut mi = MediaItem::blank(name, MediaKind::Compound);
    mi.id = mid;
    mi.bin = bin;
    mi.duration = total as f64 / fps;
    mi.fps = fps;
    mi.width = project.settings.width;
    mi.height = project.settings.height;
    mi.has_video = true;
    mi.has_audio = false;
    mi.codec = format!("Mehrkamera · {angle} Winkel");
    mi.color = ClipColor::Orange;
    mi.compound_timeline = Some(tid);
    mi.multicam = true;
    project.timelines.push(sub);
    project.media.push(mi.clone());
    // place it into the current timeline at the playhead, sound of the reference below
    let vt = target_v.min(project.timeline().map(|t| t.video.len()).unwrap_or(1).saturating_sub(1));
    let at = target_a.min(project.timeline().map(|t| t.audio.len()).unwrap_or(1).saturating_sub(1));
    if let Ok(ids) = edit_ops::edit_media(project, mid, edit_ops::EditMode::Overwrite, vt, at, Some(ph)) {
        let link = project.id();
        let reference = &items[0];
        let rdur = ((reference.duration * fps).round() as i64).min(total - frames[0]).max(1);
        let a_start = ph + frames[0];
        let mut ac = edit_ops::new_clip(project, reference, a_start, rdur, 0.0);
        ac.link = Some(link);
        ac.name = format!("{} (Ton)", reference.name);
        let acid = ac.id;
        let mut next = project.next_id;
        let mut idf = || {
            next += 1;
            next
        };
        let fpsv = fps;
        let tl = project.timeline_mut().unwrap();
        if tl.audio.is_empty() {
            let id = idf();
            tl.audio.push(Track::new(id, TrackKind::Audio, 0));
        }
        edit_ops::clear_range(&mut tl.audio[at], a_start, a_start + rdur, fpsv, &mut idf, &HashSet::new());
        tl.audio[at].clips.push(ac);
        for id in &ids {
            if let Some(c) = tl.clip_mut(*id) {
                c.link = Some(link);
            }
        }
        tl.sort_clips();
        project.next_id = next;
        out_sel.extend(ids);
        out_sel.push(acid);
    }
    (angle, out_sel)
}

impl App {
    /// "Clip auflösen": replaces compound / multicam clips by the clips inside them
    /// (multicam: only the active angle), trimmed to the visible range.
    pub fn decompose_clips(&mut self) {
        let fps = self.fps();
        let tl = self.tl().clone();
        let targets: Vec<(usize, bool, Clip)> = tl
            .video
            .iter()
            .enumerate()
            .map(|(i, t)| (i, false, t))
            .chain(tl.audio.iter().enumerate().map(|(i, t)| (i, true, t)))
            .flat_map(|(ti, au, t)| t.clips.iter().map(move |c| (ti, au, c.clone())))
            .filter(|(_, _, c)| self.sel.contains(&c.id) && self.project.media(c.media).is_some_and(|m| m.kind == MediaKind::Compound))
            .collect();
        if targets.is_empty() {
            self.notify("Bitte einen zusammengesetzten Clip oder Mehrkamera-Clip auswählen");
            return;
        }
        let mut n = 0;
        let mut new_sel = vec![];
        for (ti, audio, c) in targets {
            let Some(m) = self.project.media(c.media).cloned() else { continue };
            let Some(sub) = m.compound_timeline.and_then(|id| self.project.timelines.iter().find(|t| t.id == id)).cloned() else { continue };
            if (c.speed - 1.0).abs() > 1e-6 || c.reverse || c.freeze {
                self.notify(format!("„{}“ hat eine Tempoänderung und wird nicht aufgelöst", c.name));
                continue;
            }
            let off = c.start - (c.source_in * fps).round() as i64;
            let (a, b) = (c.start, c.end());
            let tracks: Vec<(usize, &Track)> = if audio {
                sub.audio.iter().enumerate().collect()
            } else if m.multicam { sub.video.get(c.angle).map(|t| vec![(0usize, t)]).unwrap_or_default() } else { sub.video.iter().enumerate().collect() };
            let mut pieces: Vec<(usize, Clip)> = vec![];
            for (k, t) in tracks {
                for sc in &t.clips {
                    let mut x = sc.clone();
                    x.start += off;
                    if x.end() <= a || x.start >= b {
                        continue;
                    }
                    if x.start < a {
                        let d = a - x.start;
                        edit_ops::trim_head(&mut x, d, fps);
                    }
                    if x.end() > b {
                        let d = x.end() - b;
                        edit_ops::trim_tail(&mut x, d, fps);
                    }
                    x.id = self.project.id();
                    x.link = c.link;
                    // the outer clip's grade/transform win if they were changed
                    if !c.grade.is_identity() {
                        x.set_grade(c.grade.clone());
                    }
                    if !c.transform.is_identity() {
                        x.transform = c.transform.clone();
                    }
                    pieces.push((ti + k, x));
                }
            }
            let mut gone = HashSet::new();
            gone.insert(c.id);
            edit_ops::delete_clips(self.tlm(), &gone, false);
            for (t, x) in pieces {
                if audio {
                    while self.tl().audio.len() <= t {
                        let id = self.project.id();
                        let len = self.tl().audio.len();
                        self.tlm().audio.push(Track::new(id, TrackKind::Audio, len));
                    }
                    new_sel.push(x.id);
                    self.tlm().audio[t].clips.push(x);
                    continue;
                }
                while self.tl().video.len() <= t {
                    let id = self.project.id();
                    let len = self.tl().video.len();
                    self.tlm().video.push(Track::new(id, TrackKind::Video, len));
                }
                new_sel.push(x.id);
                self.tlm().video[t].clips.push(x);
            }
            n += 1;
        }
        self.tlm().sort_clips();
        self.sel.clear();
        self.sel.extend(new_sel);
        if n > 0 {
            self.label("Clip auflösen");
            self.notify(format!("{n} Clip(s) aufgelöst"));
        }
    }
}
