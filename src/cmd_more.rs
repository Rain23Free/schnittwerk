//! Handlers for the extended Datei / Bearbeiten / Trimmen / Timeline / Clip / Markieren menus.
use crate::actions::Action;
use crate::app::*;
use crate::edit_ops;
use crate::extras::{EditPoint, XDialog};
use crate::model::*;
use egui::Context;
use std::collections::HashSet;

impl App {
    /// run an edit with an id generator for split pieces
    pub fn with_tl_ids<R>(&mut self, f: impl FnOnce(&mut Timeline, &mut dyn FnMut() -> Id) -> R) -> R {
        let mut next = self.project.next_id;
        let r = {
            let mut ids = || {
                next += 1;
                next
            };
            let tl = self.project.timeline_mut().unwrap();
            f(tl, &mut ids)
        };
        self.project.next_id = next;
        r
    }

    /// clips the command works on: selection, otherwise all clips under the playhead on unlocked tracks
    pub fn clips_at_playhead_or_sel(&self) -> Vec<Id> {
        if !self.sel.is_empty() {
            let mut v: Vec<Id> = self.sel.iter().cloned().collect();
            v.sort();
            return v;
        }
        let ph = self.tl().playhead;
        self.tl().video.iter().chain(self.tl().audio.iter()).filter(|t| !t.locked).flat_map(|t| t.clips.iter()).filter(|c| ph >= c.start && ph < c.end()).map(|c| c.id).collect()
    }

    fn linked_of(&self, id: Id) -> Vec<Id> {
        let tl = self.tl();
        match tl.clip(id).and_then(|c| c.link) {
            Some(l) => tl.all_clips().filter(|c| c.link == Some(l)).map(|c| c.id).collect(),
            None => vec![id],
        }
    }

    fn media_dur(&self, media: Id) -> Option<f64> {
        self.project.media(media).filter(|m| !m.is_still() && m.kind != MediaKind::Generator && m.kind != MediaKind::Title).map(|m| m.duration)
    }

    pub fn nearest_edit(&self, f: i64) -> Option<i64> {
        edit_ops::edit_points(self.tl()).into_iter().filter(|x| *x > 0).min_by_key(|x| (x - f).abs())
    }

    /// trim at the selected edit point: mode 0 ripple out of left clip, 1 roll, 2 ripple in of right clip
    pub fn trim_edit_point(&mut self, d: i64, mode: u8) {
        let ep = match self.x.edit_point {
            Some(e) => e,
            None => match self.nearest_edit(self.tl().playhead) {
                Some(f) => EditPoint { frame: f, side: 1 },
                None => {
                    self.notify("Kein Schnittpunkt in der Timeline");
                    return;
                }
            },
        };
        let fps = self.fps();
        let f = ep.frame;
        let av = self.x.ep_av;
        let kinds: Vec<TrackKind> = match av {
            1 => vec![TrackKind::Video],
            2 => vec![TrackKind::Audio],
            _ => vec![TrackKind::Video, TrackKind::Audio],
        };
        let media: Vec<(Id, Option<f64>)> = self.project.media.iter().map(|m| (m.id, if m.is_still() || m.kind == MediaKind::Generator || m.kind == MediaKind::Title { None } else { Some(m.duration) })).collect();
        let mdur = |id: Id| media.iter().find(|m| m.0 == id).and_then(|m| m.1);
        // limit d so that no clip becomes shorter than one frame or longer than its media
        let tl = self.tl().clone();
        let mut lo = i64::MIN / 4;
        let mut hi = i64::MAX / 4;
        for k in &kinds {
            for t in tl.tracks(*k).iter().filter(|t| !t.locked) {
                if let Some(l) = t.clips.iter().find(|c| c.end() == f) {
                    if mode <= 1 {
                        lo = lo.max(-(l.duration - 1));
                        if let Some(md) = mdur(l.media) {
                            hi = hi.min(((md - l.source_in) * fps / l.speed).floor() as i64 - l.duration);
                        }
                    }
                }
                if let Some(r) = t.clips.iter().find(|c| c.start == f) {
                    if mode >= 1 {
                        hi = hi.min(r.duration - 1);
                        if mdur(r.media).is_some() {
                            lo = lo.max(-((r.source_in * fps / r.speed).floor() as i64));
                        }
                    }
                }
            }
        }
        let d = d.clamp(lo.min(0), hi.max(0));
        if d == 0 {
            self.notify("Schnitt lässt sich nicht weiter verschieben (Clipgrenze erreicht)");
            return;
        }
        let tlm = self.tlm();
        for k in &kinds {
            for t in tlm.tracks_mut(*k).iter_mut().filter(|t| !t.locked) {
                let li = t.clips.iter().position(|c| c.end() == f);
                let ri = t.clips.iter().position(|c| c.start == f);
                match mode {
                    1 => {
                        if let Some(i) = li {
                            let c = &mut t.clips[i];
                            if d > 0 {
                                c.duration += d;
                            } else {
                                edit_ops::trim_tail(c, -d, fps);
                            }
                        }
                        if let Some(i) = ri {
                            let c = &mut t.clips[i];
                            if d > 0 {
                                edit_ops::trim_head(c, d, fps);
                            } else {
                                c.start += d;
                                c.duration -= d;
                                c.source_in = (c.source_in + c.src_offset(d as f64, fps)).max(0.0);
                                c.shift_keys(d);
                            }
                        }
                    }
                    0 => {
                        if let Some(i) = li {
                            let c = &mut t.clips[i];
                            if d > 0 {
                                c.duration += d;
                            } else {
                                edit_ops::trim_tail(c, -d, fps);
                            }
                        }
                        for c in t.clips.iter_mut().filter(|c| c.start >= f) {
                            c.start += d;
                        }
                    }
                    _ => {
                        if let Some(i) = ri {
                            let c = &mut t.clips[i];
                            if d > 0 {
                                edit_ops::trim_head(c, d, fps);
                                c.start = f;
                            } else {
                                c.duration -= d;
                                c.source_in = (c.source_in + c.src_offset(d as f64, fps)).max(0.0);
                                c.shift_keys(d);
                            }
                        }
                        let rid = ri.map(|i| t.clips[i].id);
                        for c in t.clips.iter_mut().filter(|c| c.start > f && Some(c.id) != rid) {
                            c.start -= d;
                        }
                    }
                }
            }
        }
        self.tlm().sort_clips();
        let nf = match mode {
            1 | 0 => f + d,
            _ => f,
        };
        self.x.edit_point = Some(EditPoint { frame: nf, side: ep.side });
        self.label(["Ripple-Trimmen (Out)", "Rollen", "Ripple-Trimmen (In)"][mode as usize]);
        self.seek(nf);
    }

    pub fn add_marker_color(&mut self, c: ClipColor) {
        let ph = self.tl().playhead;
        let n = self.tl().markers.len() + 1;
        let tl = self.tlm();
        tl.markers.retain(|m| m.frame != ph);
        tl.markers.push(Marker { frame: ph, name: format!("Marker {n}"), note: String::new(), color: c, duration: 0 });
        tl.markers.sort_by_key(|m| m.frame);
        self.label("Marker hinzufügen");
        self.notify(format!("Marker „{}“ gesetzt", c.name()));
    }

    pub fn add_keyword(&mut self, k: &str) {
        let mut media: HashSet<Id> = self.sel_media.clone();
        for id in self.sel.clone() {
            if let Some(c) = self.tl().clip(id) {
                media.insert(c.media);
            }
        }
        if media.is_empty() {
            self.notify("Bitte zuerst Clips auswählen (Media Pool oder Timeline)");
            return;
        }
        for id in &media {
            if let Some(m) = self.project.media_mut(*id) {
                let has = m.keywords.split(',').any(|w| w.trim().eq_ignore_ascii_case(k));
                if !has {
                    if !m.keywords.trim().is_empty() {
                        m.keywords.push_str(", ");
                    }
                    m.keywords.push_str(k);
                }
            }
        }
        self.label("Stichwort");
        self.notify(format!("Stichwort „{k}“ für {} Clip(s)", media.len()));
    }

    pub fn add_flag(&mut self, c: ClipColor) {
        let mut n = 0;
        for id in self.target_clips() {
            if let Some(cl) = self.tlm().clip_mut(id) {
                if !cl.ext.flags.contains(&c) {
                    cl.ext.flags.push(c);
                }
                cl.flagged = true;
                n += 1;
            }
        }
        for id in self.sel_media.clone() {
            if let Some(m) = self.project.media_mut(id) {
                if !m.ext.flags.contains(&c) {
                    m.ext.flags.push(c);
                }
                m.flagged = true;
                n += 1;
            }
        }
        if n == 0 {
            self.notify("Bitte zuerst Clips auswählen");
        } else {
            self.label("Fähnchen");
            self.notify(format!("Fähnchen „{}“ an {n} Clip(s)", c.name()));
        }
    }

    pub fn clear_flags(&mut self, only: Option<ClipColor>) {
        let mut n = 0;
        let tl = self.tlm();
        for t in tl.video.iter_mut().chain(tl.audio.iter_mut()) {
            for c in t.clips.iter_mut() {
                let before = c.ext.flags.len() + c.flagged as usize;
                match only {
                    Some(col) => c.ext.flags.retain(|f| *f != col),
                    None => c.ext.flags.clear(),
                }
                if c.ext.flags.is_empty() && (only.is_none() || before > 0) {
                    c.flagged = false;
                }
                n += before - (c.ext.flags.len() + c.flagged as usize);
            }
        }
        for m in self.project.media.iter_mut() {
            let before = m.ext.flags.len() + m.flagged as usize;
            match only {
                Some(col) => m.ext.flags.retain(|f| *f != col),
                None => m.ext.flags.clear(),
            }
            if m.ext.flags.is_empty() {
                m.flagged = false;
            }
            n += before - (m.ext.flags.len() + m.flagged as usize);
        }
        self.label("Fähnchen löschen");
        self.notify(format!("{n} Fähnchen gelöscht"));
    }

    fn play_range(&mut self, a: i64, b: i64) {
        let a = a.max(0);
        self.stop();
        self.tlm().playhead = a;
        self.start_play(1.0, false);
        if let Some(p) = &mut self.play {
            p.in_out = Some((a, b.max(a + 1)));
        }
    }

    pub fn run_more(&mut self, ctx: &Context, a: Action) {
        let fps = self.fps();
        let ph = self.tl().playhead;
        match a {
            // ------------------------------------------------ Schnittwerk / Datei
            Action::PagePhoto => self.page = Page::Photo,
            Action::CheckUpdates => self.open_update(),
            Action::ReportError => self.open_report(),
            Action::ToggleGpu => {
                self.prefs.x.gpu_off = !self.prefs.x.gpu_off;
                // the self-test presses every command while others test the card
                if !cfg!(test) {
                    crate::gpu::set_enabled(!self.prefs.x.gpu_off);
                }
                self.save_prefs();
                self.tex_keys.clear();
                self.notify(crate::gpu::status());
            }
            Action::ExtrasManager => self.x.dlg = Some(XDialog::ExtrasManager),
            Action::NewSmartBin => self.x.dlg = Some(XDialog::SmartBin { name: format!("Smart Bin {}", self.project.ext.smart_bins.len() + 1), field: 1, text: String::new() }),
            Action::CloseTimeline => {
                if self.project.timelines.len() < 2 {
                    self.notify("Das ist die einzige Timeline – sie bleibt geöffnet");
                    return;
                }
                let cur = self.project.current_timeline;
                let name = self.tl().name.clone();
                let pos = self.project.timelines.iter().position(|t| t.id == cur).unwrap_or(0);
                let next = if pos > 0 { pos - 1 } else { 1 };
                self.stop();
                self.project.current_timeline = self.project.timelines[next].id;
                self.sel.clear();
                self.notify(format!("Timeline „{name}“ geschlossen – „{}“ ist geöffnet", self.tl().name));
            }
            Action::CloseProject => {
                self.team_leave();
                if self.dirty {
                    self.save_project();
                }
                self.stop();
                let old = self.project.name.clone();
                self.color.snaps.clear();
                self.project = Project::new("Unbenanntes Projekt");
                self.project_path = None;
                self.after_project_switch();
                self.dialog = Some(Dialog::ProjectManager { selected: None, search: String::new(), new_name: String::new(), rename: None });
                self.notify(format!("Projekt „{old}“ gespeichert und geschlossen"));
            }
            Action::TimelineBackup => {
                let bin = match self.project.bins.iter().find(|b| b.name == "Timeline-Backups") {
                    Some(b) => b.id,
                    None => {
                        let id = self.project.id();
                        self.project.bins.push(Bin { id, name: "Timeline-Backups".into(), parent: Some(1), smart: false });
                        id
                    }
                };
                let mut t = self.tl().clone();
                t.id = self.project.id();
                t.name = format!("{} – Backup {}", t.name, now_string());
                t.bin = bin;
                let n = t.name.clone();
                self.project.timelines.push(t);
                self.label("Timeline-Backup");
                self.notify(format!("Backup „{n}“ im Bin „Timeline-Backups“ angelegt"));
            }
            Action::RevertSaved => {
                if self.project_path.as_ref().is_some_and(|p| p.exists()) {
                    self.x.dlg = Some(XDialog::ConfirmRevert);
                } else {
                    self.notify("Das Projekt wurde noch nie gespeichert – es gibt keine gespeicherte Version");
                }
            }
            Action::ImportEdl => self.import_edl(),
            Action::ImportMetaCsv => self.import_meta_csv(),
            Action::ExportMetaPool => self.export_meta_csv(false),
            Action::ExportMetaTimeline => self.export_meta_csv(true),
            Action::ProjectNotes => self.x.dlg = Some(XDialog::Notes { text: self.project.notes.clone() }),
            Action::SingleUser => {
                if self.project.ext.collab {
                    self.team_off();
                    self.label("Allein arbeiten");
                    self.notify("Sie arbeiten wieder allein. Das Projekt bleibt im gemeinsamen Ordner; für eine eigene Fassung bitte „Speichern unter“");
                } else {
                    self.notify("Sie arbeiten bereits allein am Projekt");
                }
            }
            Action::MultiUser => self.x.dlg = Some(XDialog::Collab { folder: self.project_path.as_ref().and_then(|p| p.parent()).map(|p| p.to_string_lossy().to_string()).unwrap_or_default() }),
            Action::MediaManagement => self.x.dlg = Some(XDialog::MediaManage { dest: String::new(), mode: 0, used_only: true }),
            Action::ReconformBins => {
                let bin = self.current_bin;
                let pool: Vec<(Id, String)> = self.project.media.iter().filter(|m| m.bin == bin).map(|m| (m.id, m.name.clone())).collect();
                let names: Vec<(Id, String)> = self.project.media.iter().map(|m| (m.id, m.name.clone())).collect();
                let mut n = 0;
                let tl = self.tlm();
                for t in tl.video.iter_mut().chain(tl.audio.iter_mut()) {
                    for c in t.clips.iter_mut().filter(|c| !c.ext.conform_lock) {
                        let Some(mname) = names.iter().find(|x| x.0 == c.media).map(|x| x.1.clone()) else { continue };
                        if let Some((nid, _)) = pool.iter().find(|p| p.1 == mname && p.0 != c.media) {
                            c.media = *nid;
                            n += 1;
                        }
                    }
                }
                let bn = self.project.bins.iter().find(|b| b.id == bin).map(|b| b.name.clone()).unwrap_or_default();
                if n > 0 {
                    self.label("Timeline aus Bins neu zuordnen");
                }
                self.notify(format!("Reconforming mit Bin „{bn}“: {n} Clip(s) neu verknüpft (Clips mit Conform-Zwang bleiben)"));
            }
            Action::ReconformStorage => {
                let Some(dir) = crate::dlg::file().set_title("Ordner mit den neuen Mediendateien").pick_folder() else {
                    self.notify("Reconforming abgebrochen");
                    return;
                };
                let files = walk_files(&dir);
                let locked: HashSet<Id> = self.tl().all_clips().filter(|c| c.ext.conform_lock).map(|c| c.media).collect();
                let used: HashSet<Id> = self.tl().all_clips().map(|c| c.media).collect();
                let mut n = 0;
                for m in self.project.media.iter_mut().filter(|m| used.contains(&m.id) && !locked.contains(&m.id) && !m.path.is_empty()) {
                    let fname = std::path::Path::new(&m.path).file_name().map(|f| f.to_string_lossy().to_lowercase());
                    if let Some(fname) = fname {
                        if let Some(f) = files.iter().find(|f| f.file_name().map(|x| x.to_string_lossy().to_lowercase()) == Some(fname.clone())) {
                            m.path = f.to_string_lossy().to_string();
                            m.offline = false;
                            n += 1;
                        }
                    }
                }
                self.thumb_tex.clear();
                self.tex_keys.clear();
                self.label("Timeline aus Ordnern neu zuordnen");
                self.notify(format!("{n} Mediendatei(en) aus „{}“ verknüpft", dir.display()));
            }
            // ------------------------------------------------ Bearbeiten
            Action::RippleCut => {
                if self.sel.is_empty() {
                    self.notify("Keine Clips ausgewählt");
                    return;
                }
                self.run_action(ctx, Action::Copy);
                self.run_action(ctx, Action::RippleDelete);
                self.label("Ausschneiden und aufrücken");
            }
            Action::CutHead | Action::CutTail | Action::CopyHead | Action::CopyTail => {
                let head = matches!(a, Action::CutHead | Action::CopyHead);
                let ids: Vec<Id> = self.clips_at_playhead_or_sel().into_iter().filter(|id| self.tl().clip(*id).is_some_and(|c| ph > c.start && ph < c.end())).collect();
                if ids.is_empty() {
                    self.notify("Kein Clip unter dem Playhead");
                    return;
                }
                let tl = self.tl().clone();
                let mut clip = vec![];
                for id in &ids {
                    let (k, ti, _) = tl.find_clip(*id).unwrap();
                    let mut c = tl.clip(*id).unwrap().clone();
                    if head {
                        let d = c.end() - ph;
                        edit_ops::trim_tail(&mut c, d, fps);
                    } else {
                        let d = ph - c.start;
                        edit_ops::trim_head(&mut c, d, fps);
                    }
                    clip.push((k, ti, c));
                }
                self.clipboard = clip;
                if matches!(a, Action::CutHead | Action::CutTail) {
                    self.sel = ids.iter().cloned().collect();
                    self.run_action(ctx, if head { Action::RippleStart } else { Action::RippleEnd });
                    self.label(a.name());
                }
                self.notify(format!("{}: {} Clip-Teil(e) in der Zwischenablage", a.name(), ids.len()));
            }
            Action::PasteValues => {
                let Some((_, _, src)) = self.clipboard.first().cloned() else {
                    self.notify("Zwischenablage ist leer – zuerst einen Clip kopieren");
                    return;
                };
                let ids = self.target_clips();
                if ids.is_empty() {
                    self.notify("Bitte Ziel-Clips auswählen");
                    return;
                }
                for id in &ids {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        c.transform = src.transform.clone();
                        c.volume_db = src.volume_db;
                        c.pan = src.pan;
                        c.keys.retain(|k| k.param == KeyParam::Volume);
                    }
                }
                self.label("Nur Werte einfügen");
                self.notify(format!("Werte (Transformation, Pegel, Panorama) in {} Clip(s) eingefügt", ids.len()));
            }
            Action::RemoveAttributes => self.x.dlg = Some(XDialog::Attributes { paste: false, transform: true, grade: true, fx: true, audio: true, speed: true, keys: true }),
            Action::DuplicateSelection => {
                let tl = self.tl().clone();
                let sel: Vec<(TrackKind, usize, Clip)> = tl
                    .video
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (TrackKind::Video, i, t))
                    .chain(tl.audio.iter().enumerate().map(|(i, t)| (TrackKind::Audio, i, t)))
                    .flat_map(|(k, i, t)| t.clips.iter().filter(|c| self.sel.contains(&c.id)).map(move |c| (k, i, c.clone())))
                    .collect();
                if sel.is_empty() {
                    self.notify("Keine Clips ausgewählt");
                    return;
                }
                let vmax = sel.iter().filter(|s| s.0 == TrackKind::Video).map(|s| s.1).max().unwrap_or(0);
                let amax = sel.iter().filter(|s| s.0 == TrackKind::Audio).map(|s| s.1).max().unwrap_or(0);
                let vmin = sel.iter().filter(|s| s.0 == TrackKind::Video).map(|s| s.1).min().unwrap_or(0);
                let amin = sel.iter().filter(|s| s.0 == TrackKind::Audio).map(|s| s.1).min().unwrap_or(0);
                let mut new_sel = HashSet::new();
                let mut links = std::collections::HashMap::new();
                for (k, ti, mut c) in sel {
                    let off = if k == TrackKind::Video { vmax + 1 - vmin } else { amax + 1 - amin };
                    let nt = ti + off;
                    while self.tl().tracks(k).len() <= nt {
                        let id = self.project.id();
                        let n = self.tl().tracks(k).len();
                        self.tlm().tracks_mut(k).push(Track::new(id, k, n));
                    }
                    c.id = self.project.id();
                    if let Some(l) = c.link {
                        c.link = Some(*links.entry(l).or_insert_with(|| self.project.id()));
                    }
                    new_sel.insert(c.id);
                    let (s, e) = (c.start, c.end());
                    let moved: HashSet<Id> = [c.id].into_iter().collect();
                    self.with_tl_ids(|tl, ids| {
                        edit_ops::clear_range(&mut tl.tracks_mut(k)[nt], s, e, fps, ids, &moved);
                        tl.tracks_mut(k)[nt].clips.push(c);
                    });
                }
                self.tlm().sort_clips();
                self.sel = new_sel;
                self.label("Auswahl dahinter wiederholen");
                self.notify("Auswahl auf den Spuren darüber dupliziert");
            }
            Action::SelectBackward => {
                self.sel = self.tl().all_clips().filter(|c| c.start < ph).map(|c| c.id).collect();
                self.notify(format!("{} Clip(s) bis zum Playhead ausgewählt", self.sel.len()));
            }
            Action::SelectTrackForward | Action::SelectTrackBackward => {
                let fw = a == Action::SelectTrackForward;
                let (tv, ta) = (self.target_v, self.target_a);
                let tl = self.tl();
                let mut v = HashSet::new();
                for t in tl.video.get(tv).into_iter().chain(tl.audio.get(ta)) {
                    for c in &t.clips {
                        if (fw && c.end() > ph) || (!fw && c.start < ph) {
                            v.insert(c.id);
                        }
                    }
                }
                self.sel = v;
                self.notify(format!("{} Clip(s) auf V{} / A{} ausgewählt", self.sel.len(), tv + 1, ta + 1));
            }
            Action::SelectUnderPlayhead => {
                self.sel = self.tl().all_clips().filter(|c| ph >= c.start && ph < c.end()).map(|c| c.id).collect();
                self.notify(format!("{} Clip(s) unter dem Playhead ausgewählt", self.sel.len()));
            }
            Action::InsertGap => {
                let tl = self.tl();
                let len = match (tl.mark_in, tl.mark_out) {
                    (Some(i), Some(o)) if o > i => o - i,
                    _ => fps.round() as i64,
                };
                self.with_tl_ids(|tl, ids| edit_ops::insert_gap(tl, ph, len, fps, ids));
                self.label("Lücke einfügen");
                self.notify(format!("Lücke von {} am Playhead eingefügt", fmt_tc(len, fps)));
            }
            Action::SwapLeft | Action::SwapRight => {
                let Some(id) = self.target_clips().into_iter().find(|id| self.tl().find_clip(*id).is_some_and(|x| x.0 == TrackKind::Video)).or_else(|| self.target_clips().first().cloned()) else {
                    self.notify("Bitte einen Clip auswählen");
                    return;
                };
                let tl = self.tl().clone();
                let (k, ti, ci) = tl.find_clip(id).unwrap();
                let t = &tl.tracks(k)[ti];
                let c = &t.clips[ci];
                let other = if a == Action::SwapLeft { if ci > 0 { t.clips.get(ci - 1) } else { None } } else { t.clips.get(ci + 1) };
                let Some(o) = other.cloned() else {
                    self.notify("Kein Nachbarclip zum Vertauschen");
                    return;
                };
                let (l, r) = if a == Action::SwapLeft { (o.clone(), c.clone()) } else { (c.clone(), o.clone()) };
                let gap = r.start - l.end();
                let new_r_start = l.start; // right clip moves to the left position
                let new_l_start = l.start + r.duration + gap;
                let dl = new_l_start - l.start;
                let dr = new_r_start - r.start;
                let lids = self.linked_of(l.id);
                let rids = self.linked_of(r.id);
                let tlm = self.tlm();
                for x in lids {
                    if let Some(cc) = tlm.clip_mut(x) {
                        cc.start += dl;
                    }
                }
                for x in rids {
                    if let Some(cc) = tlm.clip_mut(x) {
                        cc.start += dr;
                    }
                }
                tlm.sort_clips();
                self.label(a.name());
            }
            Action::ToggleRippleDeleteDefault => {
                self.prefs.x.ripple_delete = !self.prefs.x.ripple_delete;
                self.save_prefs();
                self.notify(if self.prefs.x.ripple_delete { "Löschen schließt Lücken jetzt immer" } else { "Löschen lässt wieder eine Lücke (Ripple mit Umschalt+Rücktaste)" });
            }
            Action::PrevAngle | Action::NextAngle => match self.multicam_at_playhead() {
                Some((_, c)) => {
                    let n = self.multicam_angles(&c).len().max(1);
                    let cur = c.angle;
                    let next = if a == Action::NextAngle { (cur + 1) % n } else { (cur + n - 1) % n };
                    self.multicam_angle(next, false);
                }
                None => self.notify("Kein Multicam-Clip am Playhead"),
            },
            // ------------------------------------------------ Trimmen
            Action::ToolRange => {
                self.tool = Tool::Select;
                self.x.range_tool = true;
                self.x.focus_tool = false;
                self.notify("Bereich aufziehen: in der Timeline ziehen setzt In und Out");
            }
            Action::ToolFocus => {
                self.tool = Tool::Select;
                self.x.focus_tool = true;
                self.x.range_tool = false;
                self.notify("obere Clip-Hälfte verschiebt, untere Hälfte trimmt");
            }
            Action::ToggleSlipSlide => {
                self.x.slide = !self.x.slide;
                if self.tool != Tool::Dynamic {
                    self.tool = Tool::Trim;
                }
                self.notify(if self.x.slide { "Slide: Clipmitte ziehen verschiebt den Clip zwischen seinen Nachbarn" } else { "Slip: Clipmitte ziehen verschiebt den Inhalt im Clip" });
            }
            Action::TrimEditor => {
                if self.x.edit_point.is_none() {
                    match self.nearest_edit(ph) {
                        Some(f) => self.x.edit_point = Some(EditPoint { frame: f, side: 1 }),
                        None => {
                            self.notify("Kein Schnittpunkt für den Trim-Editor");
                            return;
                        }
                    }
                }
                self.x.dlg = Some(XDialog::TrimEditor);
            }
            Action::SelNearestClip => {
                let best = self.tl().all_clips().min_by_key(|c| if ph >= c.start && ph < c.end() { 0 } else { (c.start - ph).abs().min((c.end() - ph).abs()) }).map(|c| c.id);
                match best {
                    Some(id) => {
                        self.select_clip(id, false);
                        self.notify("Nächstgelegener Clip ausgewählt");
                    }
                    None => self.notify("Die Timeline ist leer"),
                }
            }
            Action::SelNearestEdit | Action::EditPointType => {
                if a == Action::EditPointType {
                    if let Some(e) = &mut self.x.edit_point {
                        e.side = (e.side + 1) % 3;
                        let s = ["Out des linken Clips (Ripple)", "beide Seiten (Rollen)", "In des rechten Clips (Ripple)"][e.side as usize];
                        self.notify(format!("Seite der Schnittstelle: {s} – , und . trimmen"));
                        return;
                    }
                }
                match self.nearest_edit(ph) {
                    Some(f) => {
                        self.x.last_edit_point = self.x.edit_point;
                        self.x.edit_point = Some(EditPoint { frame: f, side: 1 });
                        self.sel.clear();
                        self.seek(f);
                        self.notify("Schnittpunkt gewählt – , und . rollen ihn, U wechselt die Seite");
                    }
                    None => self.notify("Kein Schnittpunkt in der Timeline"),
                }
            }
            Action::SelNearestGap => {
                let tv = self.target_v;
                let gaps = track_gaps(self.tl().video.get(tv));
                let g = gaps.iter().find(|g| ph >= g.0 && ph < g.1).or_else(|| gaps.iter().min_by_key(|g| (g.0 - ph).abs())).cloned();
                match g {
                    Some((s, e)) => {
                        let tl = self.tlm();
                        tl.mark_in = Some(s);
                        tl.mark_out = Some(e);
                        self.seek(s);
                        self.notify(format!("Lücke auf V{} gewählt (In/Out) – Umschalt+Rücktaste schließt sie", tv + 1));
                    }
                    None => self.notify(format!("Auf V{} gibt es keine Lücke", tv + 1)),
                }
            }
            Action::ToggleEditAV => {
                self.x.ep_av = (self.x.ep_av + 1) % 3;
                self.notify(format!("Schnittpunkte betreffen: {}", ["Video und Audio", "nur Video", "nur Audio"][self.x.ep_av as usize]));
            }
            Action::SelPrevEdit | Action::SelNextEdit | Action::MoveSelPrevEdit | Action::MoveSelNextEdit => {
                let from = self.x.edit_point.map(|e| e.frame).unwrap_or(ph);
                let pts = edit_ops::edit_points(self.tl());
                let next = matches!(a, Action::SelNextEdit | Action::MoveSelNextEdit);
                let t = if next { pts.into_iter().find(|f| *f > from) } else { pts.into_iter().rev().find(|f| *f < from && *f > 0) };
                match t {
                    Some(f) => {
                        let side = self.x.edit_point.map(|e| e.side).unwrap_or(1);
                        self.x.last_edit_point = self.x.edit_point;
                        self.x.edit_point = Some(EditPoint { frame: f, side });
                        self.sel.clear();
                        if matches!(a, Action::SelPrevEdit | Action::SelNextEdit) {
                            self.seek(f);
                        }
                        self.notify(format!("Schnitt bei {} gewählt", fmt_tc(f + self.tl().start_tc, fps)));
                    }
                    None => self.notify("Kein weiterer Schnitt"),
                }
            }
            Action::SelPrevClip | Action::SelNextClip => {
                let (k, ti, start) = match self.target_clips().first().and_then(|id| self.tl().find_clip(*id).map(|f| (f, self.tl().clip(*id).unwrap().start))) {
                    Some(((k, ti, _), s)) => (k, ti, s),
                    None => (TrackKind::Video, self.target_v, ph),
                };
                let clips: Vec<(Id, i64)> = self.tl().track(k, ti).map(|t| t.clips.iter().map(|c| (c.id, c.start)).collect()).unwrap_or_default();
                let t = if a == Action::SelNextClip { clips.iter().find(|c| c.1 > start) } else { clips.iter().rev().find(|c| c.1 < start) };
                match t.cloned() {
                    Some((id, s)) => {
                        self.select_clip(id, false);
                        self.seek(s);
                    }
                    None => self.notify("Kein weiterer Clip auf dieser Spur"),
                }
            }
            Action::TrimToSelection => {
                let tl = self.tl();
                let (Some(i), Some(o)) = (tl.mark_in, tl.mark_out) else {
                    self.notify("Bitte zuerst In und Out setzen");
                    return;
                };
                let ids: Vec<Id> = if self.sel.is_empty() { tl.all_clips().filter(|c| c.end() > i && c.start < o).map(|c| c.id).collect() } else { self.sel.iter().cloned().collect() };
                let mut n = 0;
                for id in ids {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        if c.start < i && c.end() > i {
                            let d = i - c.start;
                            edit_ops::trim_head(c, d, fps);
                            n += 1;
                        }
                        if c.end() > o && c.start < o {
                            let d = c.end() - o;
                            edit_ops::trim_tail(c, d, fps);
                            n += 1;
                        }
                    }
                }
                self.label("Auf Bereich kürzen");
                self.notify(format!("{n} Clipkante(n) auf In/Out getrimmt"));
            }
            Action::ExtendToPlayhead | Action::ExtendToMarker => {
                let Some(ep) = self.x.edit_point else {
                    self.run_action(ctx, Action::ExtendEdit);
                    return;
                };
                let target = if a == Action::ExtendToPlayhead { Some(ph) } else { self.tl().markers.iter().map(|m| m.frame).find(|f| *f > ep.frame) };
                match target {
                    Some(t) if t != ep.frame => self.trim_edit_point(t - ep.frame, 1),
                    _ => self.notify("Kein Ziel zum Erweitern (Playhead/Marker liegt auf dem Schnitt)"),
                }
            }
            Action::DurPlus1 | Action::DurMinus1 | Action::DurPlusSec | Action::DurMinusSec => {
                let d = match a {
                    Action::DurPlus1 => 1,
                    Action::DurMinus1 => -1,
                    Action::DurPlusSec => fps.round() as i64,
                    _ => -(fps.round() as i64),
                };
                let ids = self.target_clips();
                if ids.is_empty() {
                    self.notify("Bitte einen Clip auswählen");
                    return;
                }
                let mut changed = 0;
                for id in ids {
                    let Some(c) = self.tl().clip(id).cloned() else { continue };
                    let maxd = self.media_dur(c.media).map(|md| ((md - c.source_in) * fps / c.speed).floor() as i64).unwrap_or(i64::MAX / 4);
                    let nd = (c.duration + d).clamp(1, maxd.max(1));
                    let dd = nd - c.duration;
                    if dd == 0 {
                        continue;
                    }
                    let (k, ti, _) = self.tl().find_clip(id).unwrap();
                    let end = c.end();
                    let t = &mut self.tlm().tracks_mut(k)[ti];
                    for o in t.clips.iter_mut() {
                        if o.id == id {
                            o.duration = nd;
                        } else if o.start >= end {
                            o.start += dd;
                        }
                    }
                    changed += 1;
                }
                self.tlm().sort_clips();
                if changed == 0 {
                    self.notify("Länge kann nicht geändert werden (Medienende erreicht)");
                } else {
                    self.label("Länge ändern");
                }
            }
            Action::RippleStart | Action::RippleEnd => {
                let start = a == Action::RippleStart;
                let ids: Vec<Id> = self.clips_at_playhead_or_sel().into_iter().filter(|id| self.tl().clip(*id).is_some_and(|c| ph > c.start && ph < c.end())).collect();
                if ids.is_empty() {
                    self.notify("Kein Clip unter dem Playhead");
                    return;
                }
                let c0 = self.tl().clip(ids[0]).cloned().unwrap();
                let d = if start { ph - c0.start } else { c0.end() - ph };
                let pivot = c0.end();
                let idset: HashSet<Id> = ids.iter().cloned().collect();
                let tlm = self.tlm();
                for id in &ids {
                    if let Some(c) = tlm.clip_mut(*id) {
                        if start {
                            let dd = ph - c.start;
                            let s0 = c.start;
                            edit_ops::trim_head(c, dd, fps);
                            c.start = s0;
                        } else {
                            let dd = c.end() - ph;
                            edit_ops::trim_tail(c, dd, fps);
                        }
                    }
                }
                for t in tlm.video.iter_mut().chain(tlm.audio.iter_mut()).filter(|t| !t.locked && !t.ext.no_sync_lock) {
                    for c in t.clips.iter_mut().filter(|c| !idset.contains(&c.id) && c.start >= pivot) {
                        c.start -= d;
                    }
                }
                tlm.sort_clips();
                if start {
                    self.seek(c0.start);
                }
                self.label(a.name());
            }
            Action::RollLeft | Action::RollRight | Action::RollLeft5 | Action::RollRight5 => {
                let d = match a {
                    Action::RollLeft => -1,
                    Action::RollRight => 1,
                    Action::RollLeft5 => -5,
                    _ => 5,
                };
                self.trim_edit_point(d, 1);
            }
            Action::PhClipStart | Action::PhClipEnd | Action::PhClipMid => match self.current_clip().and_then(|id| self.tl().clip(id).cloned()) {
                Some(c) => {
                    let f = match a {
                        Action::PhClipStart => c.start,
                        Action::PhClipEnd => c.end() - 1,
                        _ => c.start + c.duration / 2,
                    };
                    self.seek(f);
                }
                None => self.notify("Kein Clip ausgewählt oder unter dem Playhead"),
            },
            Action::PhEditPoint => match self.x.edit_point {
                Some(e) => self.seek(e.frame),
                None => self.notify("Keine Schnittstelle gewählt (Feinschnitt → Schnittstelle anwählen)"),
            },
            Action::RestoreEditPoints => match self.x.last_edit_point {
                Some(e) => {
                    self.x.edit_point = Some(e);
                    self.seek(e.frame);
                    self.notify("Letzter Schnittpunkt wiederhergestellt");
                }
                None => self.notify("Es gibt keinen früheren Schnittpunkt"),
            },
            Action::FadeInToPh | Action::FadeOutToPh => {
                let ids: Vec<Id> = self.clips_at_playhead_or_sel().into_iter().filter(|id| self.tl().clip(*id).is_some_and(|c| ph > c.start && ph < c.end())).collect();
                if ids.is_empty() {
                    self.notify("Kein Clip unter dem Playhead");
                    return;
                }
                for id in &ids {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        if a == Action::FadeInToPh {
                            c.fade_in = ph - c.start;
                        } else {
                            c.fade_out = c.end() - ph;
                        }
                    }
                }
                self.label(a.name());
                self.notify(format!("{} für {} Clip(s)", a.name(), ids.len()));
            }
            Action::TransitionSelection => {
                let len = self.project.settings.default_transition_frames.max(1);
                let sel = self.sel.clone();
                if sel.is_empty() {
                    self.notify("Bitte die Clips auswählen, zwischen denen überblendet werden soll");
                    return;
                }
                let mut n = 0;
                let tlm = self.tlm();
                for (k, t) in tlm.video.iter_mut().map(|t| (TrackKind::Video, t)).chain(tlm.audio.iter_mut().map(|t| (TrackKind::Audio, t))) {
                    for i in 1..t.clips.len() {
                        let (prev_end, prev_sel) = (t.clips[i - 1].end(), sel.contains(&t.clips[i - 1].id));
                        let c = &mut t.clips[i];
                        if sel.contains(&c.id) && prev_sel && prev_end == c.start {
                            let kind = if k == TrackKind::Audio { TransitionKind::AudioCrossfade } else { TransitionKind::CrossDissolve };
                            c.transition_in = Some(Transition { kind, frames: len.min(c.duration) });
                            n += 1;
                        }
                    }
                }
                if n == 0 {
                    self.notify("Zwischen den ausgewählten Clips gibt es keinen direkten Schnitt");
                } else {
                    self.label("Übergang für alle ausgewählten Schnitte");
                    self.notify(format!("{n} Überblendung(en) hinzugefügt"));
                }
            }
            Action::SlipAudioLeft | Action::SlipAudioRight | Action::SlipAudioLeftSub | Action::SlipAudioRightSub => {
                let step = match a {
                    Action::SlipAudioLeft => -1.0,
                    Action::SlipAudioRight => 1.0,
                    Action::SlipAudioLeftSub => -0.1,
                    _ => 0.1,
                } / fps;
                let mut ids: Vec<Id> = vec![];
                for id in self.target_clips() {
                    ids.extend(self.linked_of(id));
                }
                let audio: Vec<Id> = ids.into_iter().filter(|id| self.tl().find_clip(*id).is_some_and(|f| f.0 == TrackKind::Audio)).collect();
                if audio.is_empty() {
                    self.notify("Bitte einen Audioclip (oder Clip mit Ton) auswählen");
                    return;
                }
                for id in &audio {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        // content moves right = earlier source
                        c.source_in = (c.source_in - step * c.speed).max(0.0);
                    }
                }
                self.label("Audio verschieben");
                self.notify(format!("Ton um {:+.1} Bild verschoben", step * fps));
            }
            Action::SlipEyeLeft | Action::SlipEyeRight => self.notify("Auge verschieben gilt nur für Stereo-3D-Clips – dieses Projekt enthält keine"),
            // ------------------------------------------------ Timeline
            Action::SelAllVideo | Action::SelAllAudio | Action::SelDisabled | Action::SelFlagged | Action::SelSameColor | Action::SelSameSource => {
                let cur = self.current_clip().and_then(|id| self.tl().clip(id).cloned());
                let tl = self.tl();
                let all: Vec<(TrackKind, &Clip)> = tl.video.iter().flat_map(|t| t.clips.iter().map(|c| (TrackKind::Video, c))).chain(tl.audio.iter().flat_map(|t| t.clips.iter().map(|c| (TrackKind::Audio, c)))).collect();
                let v: HashSet<Id> = all
                    .iter()
                    .filter(|(k, c)| match a {
                        Action::SelAllVideo => *k == TrackKind::Video,
                        Action::SelAllAudio => *k == TrackKind::Audio,
                        Action::SelDisabled => !c.enabled,
                        Action::SelFlagged => c.flagged || !c.ext.flags.is_empty(),
                        Action::SelSameColor => cur.as_ref().is_some_and(|x| x.color == c.color),
                        _ => cur.as_ref().is_some_and(|x| x.media == c.media),
                    })
                    .map(|(_, c)| c.id)
                    .collect();
                if matches!(a, Action::SelSameColor | Action::SelSameSource) && cur.is_none() {
                    self.notify("Bitte zuerst einen Clip als Vorlage auswählen");
                    return;
                }
                self.sel = v;
                self.notify(format!("{}: {} Clip(s) ausgewählt", a.name(), self.sel.len()));
            }
            Action::SelectTransitions => {
                let v: HashSet<Id> = self.tl().all_clips().filter(|c| c.transition_in.is_some() || c.transition_out.is_some()).map(|c| c.id).collect();
                if v.is_empty() {
                    self.notify("Die Timeline hat keine Übergänge");
                    return;
                }
                self.sel = v.clone();
                self.x.sel_transitions = Some(v);
                self.notify(format!("{} Übergang/Übergänge gewählt – Rücktaste entfernt sie", self.sel.len()));
            }
            Action::SplitClips => {
                let only: HashSet<Id> = if self.sel.is_empty() {
                    let (tv, ta) = (self.target_v, self.target_a);
                    let tl = self.tl();
                    tl.video.get(tv).into_iter().chain(tl.audio.get(ta)).flat_map(|t| t.clips.iter()).filter(|c| ph > c.start && ph < c.end()).map(|c| c.id).collect()
                } else {
                    self.sel.clone()
                };
                let n = self.with_tl_ids(|tl, ids| edit_ops::split_at(tl, ph, fps, ids, Some(&only)));
                if n == 0 {
                    self.notify("Unter dem Playhead liegt auf den Zielspuren kein Clip");
                } else {
                    self.label("Ausgewählte Clips schneiden");
                    self.notify(format!("{n} Clip(s) zerteilt"));
                }
            }
            Action::JoinClips => {
                let near: HashSet<Id> = if self.sel.is_empty() { self.tl().all_clips().filter(|c| c.start == ph || c.end() == ph).map(|c| c.id).collect() } else { self.sel.clone() };
                let mut n = 0;
                let tlm = self.tlm();
                for t in tlm.video.iter_mut().chain(tlm.audio.iter_mut()) {
                    let mut i = 1;
                    while i < t.clips.len() {
                        let (l, r) = (&t.clips[i - 1], &t.clips[i]);
                        let cont = l.media == r.media && l.end() == r.start && (l.speed - r.speed).abs() < 1e-6 && l.reverse == r.reverse && !l.freeze && !r.freeze && ((l.source_in + l.source_len(fps)) - r.source_in).abs() < 1.5 / fps;
                        if cont && (near.contains(&l.id) || near.contains(&r.id)) {
                            let r = t.clips.remove(i);
                            let l = &mut t.clips[i - 1];
                            l.duration += r.duration;
                            l.fade_out = r.fade_out;
                            l.transition_out = r.transition_out;
                            n += 1;
                        } else {
                            i += 1;
                        }
                    }
                }
                if n == 0 {
                    self.notify("Keine durchgehenden Schnitte gefunden (Clips müssen aus derselben Quelle lückenlos aufeinander folgen)");
                } else {
                    self.sel.clear();
                    self.label("Schnitt wieder zusammenfügen");
                    self.notify(format!("{n} Schnitt(e) entfernt – Clips verbunden"));
                }
            }
            Action::RemoveSilence => self.x.dlg = Some(XDialog::Silence { db: -40.0, min_secs: 0.8, pad_frames: 4 }),
            Action::Voiceover => self.x.dlg = Some(XDialog::Voiceover { track: self.target_a, pre: 3 }),
            Action::TrackHeightUp | Action::TrackHeightDown => {
                let f = if a == Action::TrackHeightUp { 1.25 } else { 0.8 };
                let tl = self.tlm();
                for t in tl.video.iter_mut().chain(tl.audio.iter_mut()) {
                    t.height = (t.height * f).clamp(22.0, 160.0);
                }
                self.notify(a.name());
            }
            Action::ClipGainUp | Action::ClipGainDown => {
                let d = if a == Action::ClipGainUp { 3.0 } else { -3.0 };
                let mut ids = vec![];
                for id in self.target_clips() {
                    ids.extend(self.linked_of(id));
                }
                let audio: Vec<Id> = ids.into_iter().filter(|id| self.tl().find_clip(*id).is_some_and(|f| f.0 == TrackKind::Audio)).collect();
                if audio.is_empty() {
                    self.notify("Bitte einen Audioclip auswählen");
                    return;
                }
                let mut last = 0.0;
                for id in &audio {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        c.volume_db = (c.volume_db + d).clamp(-60.0, 24.0);
                        last = c.volume_db;
                    }
                }
                self.label("Clip-Pegel");
                self.notify(format!("Clip-Pegel {:+.1} dB", last));
            }
            Action::LoadTimelineSource => {
                let tid = self.project.current_timeline;
                let name = self.tl().name.clone();
                let dur = self.tl().end() as f64 / fps;
                let sound = self.tl().audio.iter().any(|t| !t.clips.is_empty());
                let existing = self.project.media.iter().find(|m| m.kind == MediaKind::Compound && m.compound_timeline == Some(tid) && !m.multicam).map(|m| m.id);
                let id = match existing {
                    Some(id) => {
                        if let Some(m) = self.project.media_mut(id) {
                            m.duration = dur.max(0.04);
                            m.has_audio = sound;
                        }
                        id
                    }
                    None => {
                        let id = self.project.id();
                        let mut m = MediaItem::blank(&format!("⧉ {name}"), MediaKind::Compound);
                        m.id = id;
                        m.bin = self.current_bin;
                        m.duration = dur.max(0.04);
                        m.fps = fps;
                        m.width = self.project.settings.width;
                        m.height = self.project.settings.height;
                        m.has_video = true;
                        m.has_audio = sound;
                        m.audio_channels = 2;
                        m.sample_rate = 48000;
                        m.compound_timeline = Some(tid);
                        m.codec = "Timeline".into();
                        self.project.media.push(m);
                        id
                    }
                };
                self.source.media = Some(id);
                self.source.pos = 0.0;
                self.show_source = true;
                if self.page != Page::Edit && self.page != Page::Media {
                    self.page = Page::Edit;
                }
                self.notify(format!("Timeline „{name}“ im Quell-Viewer – Teile davon können in eine andere Timeline geschnitten werden"));
            }
            Action::FindTimelineInPool => {
                self.current_bin = 1;
                self.show_pool = true;
                if !matches!(self.page, Page::Edit | Page::Media | Page::Cut) {
                    self.page = Page::Edit;
                }
                self.notify(format!("Timeline „{}“ liegt im Master-Bin (markiert)", self.tl().name));
            }
            // ------------------------------------------------ Clip
            Action::NewFxClip => {
                if self.sel.is_empty() {
                    if let Some(id) = self.current_clip() {
                        self.sel.insert(id);
                    }
                }
                self.make_compound();
                self.page = Page::Fx;
                self.notify("Effekte-Clip angelegt – Knoten auf der Effekte-Seite hinzufügen");
            }
            Action::ExternalEdit => self.external_edit(),
            Action::OpenInTimeline => {
                let tid = self.current_clip().and_then(|id| self.tl().clip(id)).and_then(|c| self.project.media(c.media)).and_then(|m| m.compound_timeline);
                match tid.filter(|t| self.project.timelines.iter().any(|x| x.id == *t)) {
                    Some(t) => {
                        self.stop();
                        self.project.current_timeline = t;
                        self.sel.clear();
                        self.notify(format!("Timeline „{}“ geöffnet – zurück über Spuren → Andere Timeline zeigen", self.tl().name));
                    }
                    None => self.notify("Der Clip ist kein zusammengesetzter Clip"),
                }
            }
            Action::DecomposeLayers => self.decompose_clips(),
            Action::ClipDuration => {
                if self.page == Page::Color {
                    self.run_action(ctx, Action::ToggleGradeNode);
                    return;
                }
                match self.target_clips().first().and_then(|id| self.tl().clip(*id)) {
                    Some(c) => self.x.dlg = Some(XDialog::Duration { text: fmt_tc(c.duration, fps), ripple: true }),
                    None => self.notify("Bitte einen Clip auswählen"),
                }
            }
            Action::SpeedReset | Action::Speed50 | Action::Speed200 => {
                let ns = match a {
                    Action::Speed50 => 0.5,
                    Action::Speed200 => 2.0,
                    _ => 1.0,
                };
                let ids = self.target_clips();
                if ids.is_empty() {
                    self.notify("Bitte einen Clip auswählen");
                    return;
                }
                for id in ids {
                    let Some(c) = self.tl().clip(id).cloned() else { continue };
                    let nd = ((c.duration as f64 * c.speed / ns).round() as i64).max(1);
                    let dd = nd - c.duration;
                    let (k, ti, _) = self.tl().find_clip(id).unwrap();
                    let end = c.end();
                    let t = &mut self.tlm().tracks_mut(k)[ti];
                    for o in t.clips.iter_mut() {
                        if o.id == id {
                            o.speed = ns;
                            o.duration = nd;
                            o.freeze = false;
                        } else if o.start >= end {
                            o.start += dd;
                        }
                    }
                }
                self.tlm().sort_clips();
                self.label("Cliptempo");
                self.notify(format!("Tempo {:.0} %", ns * 100.0));
            }
            Action::CompOpen => match self.current_clip() {
                Some(id) => {
                    self.sel.clear();
                    self.sel.insert(id);
                    self.page = Page::Fx;
                }
                None => self.notify("Bitte einen Videoclip auswählen"),
            },
            Action::CompCopy => match self.current_clip().and_then(|id| self.tl().clip(id)).cloned() {
                Some(c) => {
                    self.x.comp_clipboard = Some(c.comp.clone());
                    self.notify(format!("Komposition von „{}“ kopiert ({} Knoten)", c.name, c.comp.nodes.len()));
                }
                None => self.notify("Bitte einen Videoclip auswählen"),
            },
            Action::CompPaste => {
                let Some(g) = self.x.comp_clipboard.clone() else {
                    self.notify("Keine Komposition kopiert");
                    return;
                };
                let ids = self.target_clips();
                for id in &ids {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        c.comp = g.clone();
                    }
                }
                self.label("Komposition einfügen");
                self.notify(format!("Komposition in {} Clip(s) eingefügt", ids.len()));
            }
            Action::TakeSelector => match self.target_clips().first() {
                Some(_) => self.x.dlg = Some(XDialog::Takes),
                None => self.notify("Bitte einen Clip auswählen"),
            },
            Action::TakeFinalize => {
                let mut n = 0;
                for id in self.target_clips() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        if !c.ext.takes.is_empty() {
                            c.ext.takes.clear();
                            n += 1;
                        }
                    }
                }
                if n == 0 {
                    self.notify("Der Clip hat keine Takes");
                } else {
                    self.label("Gewählte Fassung übernehmen");
                    self.notify("Take finalisiert – die übrigen Takes wurden entfernt");
                }
            }
            Action::McModeAV | Action::McModeV | Action::McModeA => {
                self.x.mc_mode = match a {
                    Action::McModeAV => 0,
                    Action::McModeV => 1,
                    _ => 2,
                };
                self.notify(match self.x.mc_mode {
                    0 => "Kameraschnitt: Bild wird geschnitten, Ton läuft durchgehend vom Referenzton",
                    1 => "Nur Bild schneiden",
                    _ => "Kameraschnitt: nur Audio – 1–9 schalten den Ton der Kamera im Referenzton-Clip um",
                });
            }
            Action::CacheClip => self.cache_clip(),
            Action::ConformLock => {
                let ids = self.target_clips();
                if ids.is_empty() {
                    self.notify("Bitte einen Clip auswählen");
                    return;
                }
                let on = !self.tl().clip(ids[0]).is_some_and(|c| c.ext.conform_lock);
                for id in &ids {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        c.ext.conform_lock = on;
                    }
                }
                self.label("Conform-Zwang");
                self.notify(if on { "Conform-Zwang an: der Clip behält seine Mediendatei beim Reconforming" } else { "Conform-Zwang aus" });
            }
            Action::ConformToPool => {
                let Some(mid) = self.sel_media.iter().next().cloned() else {
                    self.notify("Bitte zuerst im Media Pool den neuen Quellclip auswählen");
                    return;
                };
                let ids: Vec<Id> = self.sel.iter().cloned().collect();
                if ids.is_empty() {
                    self.notify("Bitte in der Timeline die Clips auswählen, die neu verknüpft werden sollen");
                    return;
                }
                let name = self.project.media(mid).map(|m| m.name.clone()).unwrap_or_default();
                for id in &ids {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        c.media = mid;
                        c.name = name.clone();
                        c.ext.conform_lock = true;
                    }
                }
                self.label("Clip aus dem Media Pool zuordnen");
                self.notify(format!("{} Clip(s) mit „{name}“ verknüpft", ids.len()));
            }
            Action::FindInPool => match self.current_clip().and_then(|id| self.tl().clip(id)).map(|c| c.media) {
                Some(m) => {
                    let bin = self.project.media(m).map(|x| x.bin).unwrap_or(1);
                    self.current_bin = bin;
                    self.sel_media.clear();
                    self.sel_media.insert(m);
                    self.pool_search.clear();
                    self.show_pool = true;
                    if !matches!(self.page, Page::Edit | Page::Media | Page::Cut | Page::Audio) {
                        self.page = Page::Edit;
                    }
                    self.notify("Quellclip im Media Pool markiert");
                }
                None => self.notify("Kein Clip ausgewählt oder unter dem Playhead"),
            },
            Action::MatchFrameSource => {
                let Some(mid) = self.source.media else {
                    self.notify("Im Quell-Viewer ist kein Clip geladen");
                    return;
                };
                let t = self.source.pos;
                let hit = self.tl().all_clips().find(|c| c.media == mid && t >= c.source_in && t < c.source_in + c.source_len(fps)).cloned();
                match hit {
                    Some(c) => {
                        let f = c.start + ((t - c.source_in) * fps / c.speed.max(0.01)).round() as i64;
                        self.select_clip(c.id, false);
                        self.seek(f);
                        self.notify("Timeline zeigt dasselbe Bild wie der Quell-Viewer");
                    }
                    None => self.notify("Dieses Bild der Quelle wird in der Timeline nicht verwendet"),
                }
            }
            Action::AudioStereo | Action::AudioLeft | Action::AudioRight => {
                let ch = match a {
                    Action::AudioLeft => 1,
                    Action::AudioRight => 2,
                    _ => 0,
                };
                let mut ids = vec![];
                for id in self.target_clips() {
                    ids.extend(self.linked_of(id));
                }
                let audio: Vec<Id> = ids.into_iter().filter(|id| self.tl().find_clip(*id).is_some_and(|f| f.0 == TrackKind::Audio)).collect();
                if audio.is_empty() {
                    self.notify("Bitte einen Audioclip auswählen");
                    return;
                }
                for id in &audio {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        c.audio_channel = ch;
                    }
                }
                self.label("Audiokanal");
                self.notify(a.name());
            }
            // ------------------------------------------------ Markieren
            Action::MarkVideoIn | Action::MarkVideoOut | Action::MarkAudioIn | Action::MarkAudioOut => {
                let i = match a {
                    Action::MarkVideoIn => 0,
                    Action::MarkVideoOut => 1,
                    Action::MarkAudioIn => 2,
                    _ => 3,
                };
                self.x.split_marks[i] = Some(ph);
                // the normal in/out follows the outer range so playback/marking still works
                let m = self.x.split_marks;
                let ins: Vec<i64> = [m[0], m[2]].iter().flatten().cloned().collect();
                let outs: Vec<i64> = [m[1], m[3]].iter().flatten().cloned().collect();
                let tl = self.tlm();
                if let Some(x) = ins.iter().min() {
                    tl.mark_in = Some(*x);
                }
                if let Some(x) = outs.iter().max() {
                    tl.mark_out = Some(*x);
                }
                self.notify(format!("{} – Rücktaste löscht Bild und Ton getrennt (L-/J-Schnitt)", a.name()));
            }
            Action::ClearVideoInOut | Action::ClearAudioInOut => {
                let (x, y) = if a == Action::ClearVideoInOut { (0, 1) } else { (2, 3) };
                self.x.split_marks[x] = None;
                self.x.split_marks[y] = None;
                self.notify(a.name());
            }
            Action::InOutToDurMarker => {
                let tl = self.tl();
                let (Some(i), Some(o)) = (tl.mark_in, tl.mark_out) else {
                    self.notify("Bitte zuerst In und Out setzen");
                    return;
                };
                let n = tl.markers.len() + 1;
                let tl = self.tlm();
                tl.markers.retain(|m| m.frame != i);
                tl.markers.push(Marker { frame: i, name: format!("Bereich {n}"), note: String::new(), color: ClipColor::Teal, duration: (o - i).max(1) });
                tl.markers.sort_by_key(|m| m.frame);
                self.label("Zeitdauermarker");
                self.notify(format!("Zeitdauermarker über {} angelegt", fmt_tc(o - i, fps)));
            }
            Action::InOutFromDurMarker => {
                let m = self.tl().markers.iter().filter(|m| m.duration > 0).min_by_key(|m| if ph >= m.frame && ph < m.frame + m.duration { 0 } else { (m.frame - ph).abs() }).cloned();
                match m {
                    Some(m) => {
                        let tl = self.tlm();
                        tl.mark_in = Some(m.frame);
                        tl.mark_out = Some(m.frame + m.duration);
                        self.label("In/Out ab Zeitdauermarker");
                        self.notify(format!("In/Out aus „{}“ übernommen", m.name));
                    }
                    None => self.notify("Kein Marker mit Dauer vorhanden (Merker → Bereich und Marker → Aus Bereich einen Marker machen)"),
                }
            }
            Action::MarkSelection => {
                let tl = self.tl();
                let sel: Vec<&Clip> = tl.all_clips().filter(|c| self.sel.contains(&c.id)).collect();
                if sel.is_empty() {
                    self.notify("Keine Clips ausgewählt");
                    return;
                }
                let (i, o) = (sel.iter().map(|c| c.start).min().unwrap(), sel.iter().map(|c| c.end()).max().unwrap());
                let tl = self.tlm();
                tl.mark_in = Some(i);
                tl.mark_out = Some(o);
                self.label("Bereich um die Auswahl");
            }
            Action::CreateSubclip => self.create_subclip(),
            Action::AddKeyframe | Action::AddStaticKeyframe | Action::AddAudioKeyframe => {
                let hold = a == Action::AddStaticKeyframe;
                let mut ids = self.target_clips();
                if a == Action::AddAudioKeyframe {
                    let mut v = vec![];
                    for id in ids {
                        v.extend(self.linked_of(id));
                    }
                    ids = v.into_iter().filter(|id| self.tl().find_clip(*id).is_some_and(|f| f.0 == TrackKind::Audio)).collect();
                }
                let ids: Vec<Id> = ids.into_iter().filter(|id| self.tl().clip(*id).is_some_and(|c| ph >= c.start && ph < c.end())).collect();
                if ids.is_empty() {
                    self.notify("Unter dem Playhead liegt kein passender Clip");
                    return;
                }
                let params: Vec<KeyParam> = if a == Action::AddAudioKeyframe { vec![KeyParam::Volume] } else { vec![KeyParam::ZoomX, KeyParam::ZoomY, KeyParam::PosX, KeyParam::PosY, KeyParam::Rotation, KeyParam::Opacity] };
                for id in &ids {
                    let is_audio = self.tl().find_clip(*id).is_some_and(|f| f.0 == TrackKind::Audio);
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        let rel = ph - c.start;
                        let ps: Vec<KeyParam> = if is_audio { vec![KeyParam::Volume] } else { params.clone() };
                        for p in ps {
                            let v = c.value_rel(p, rel as f64);
                            if !c.is_animated(p) {
                                c.set_base_value(p, v);
                            }
                            c.set_key(p, rel, v);
                            if let Some(i) = c.key_at(p, rel) {
                                c.keys[i].hold = hold;
                            }
                        }
                    }
                }
                self.label(a.name());
                self.notify(format!("{} bei {}", a.name(), fmt_tc(ph + self.tl().start_tc, fps)));
            }
            Action::DeleteKeyframe => {
                let mut n = 0;
                for id in self.target_clips() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        let rel = ph - c.start;
                        let before = c.keys.len();
                        c.keys.retain(|k| k.frame != rel);
                        n += before - c.keys.len();
                    }
                }
                if n == 0 {
                    self.notify("Am Playhead liegt kein Keyframe");
                } else {
                    self.label("Keyframe löschen");
                    self.notify(format!("{n} Keyframe(s) gelöscht"));
                }
            }
            Action::DeleteAllKeyframes => {
                let mut n = 0;
                for id in self.target_clips() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        n += c.keys.len();
                        // keep the value at the playhead as static value
                        let rel = (ph - c.start).clamp(0, c.duration - 1) as f64;
                        let ps: Vec<KeyParam> = c.keys.iter().map(|k| k.param).collect();
                        for p in ps {
                            let v = c.value_rel(p, rel);
                            c.set_base_value(p, v);
                        }
                        c.keys.clear();
                    }
                }
                self.label("Alle Keyframes löschen");
                self.notify(format!("{n} Keyframe(s) gelöscht"));
            }
            Action::KfLeft | Action::KfRight | Action::KfUp | Action::KfDown => {
                let mut n = 0;
                let horiz = matches!(a, Action::KfLeft | Action::KfRight);
                let d: i64 = if a == Action::KfLeft { -1 } else { 1 };
                let up = a == Action::KfUp;
                for id in self.target_clips() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        let rel = ph - c.start;
                        let dur = c.duration;
                        for k in c.keys.iter_mut().filter(|k| k.frame == rel) {
                            if horiz {
                                k.frame = (k.frame + d).clamp(0, dur - 1);
                            } else {
                                let step = match k.param {
                                    KeyParam::Volume => 1.0,
                                    KeyParam::Opacity => 0.05,
                                    KeyParam::ZoomX | KeyParam::ZoomY => 0.01,
                                    KeyParam::Rotation => 1.0,
                                    KeyParam::PosX | KeyParam::PosY => 10.0,
                                    _ => 0.01,
                                };
                                k.value += if up { step } else { -step };
                                if k.param == KeyParam::Opacity {
                                    k.value = k.value.clamp(0.0, 1.0);
                                }
                            }
                            n += 1;
                        }
                    }
                }
                if n == 0 {
                    self.notify("Am Playhead liegt kein Keyframe (◂ ▸ im Inspektor springt zu Keyframes)");
                    return;
                }
                if horiz {
                    self.seek(ph + d);
                }
                self.label("Keyframes bewegen");
            }
            Action::AddMarkerEdit => {
                self.run_action(ctx, Action::AddMarker);
                let ph = self.tl().playhead;
                if let Some(m) = self.tl().markers.iter().find(|m| m.frame == ph).cloned() {
                    self.dialog = Some(Dialog::Marker { frame: m.frame, clip: None, name: m.name, note: m.note, color: m.color });
                }
            }
            Action::DeleteAllMarkers => {
                let n = self.tl().markers.len();
                self.tlm().markers.clear();
                self.label("Alle Marker löschen");
                self.notify(format!("{n} Marker gelöscht"));
            }
            Action::FlagRemove => {
                let mut n = 0;
                for id in self.target_clips() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.ext.flags.clear();
                        c.flagged = false;
                        n += 1;
                    }
                }
                for id in self.sel_media.clone() {
                    if let Some(m) = self.project.media_mut(id) {
                        m.ext.flags.clear();
                        m.flagged = false;
                        n += 1;
                    }
                }
                self.label("Fähnchen entfernen");
                self.notify(format!("Fähnchen von {n} Clip(s) entfernt"));
            }
            Action::FlagClearAll => self.clear_flags(None),
            other => self.run_view(ctx, other),
        }
    }

    fn create_subclip(&mut self) {
        let fps = self.fps();
        let (mid, a, b) = if let Some(m) = self.source.media.and_then(|id| self.project.media(id)).filter(|m| m.mark_in.is_some() || m.mark_out.is_some()) {
            (m.id, m.mark_in.unwrap_or(0.0), m.mark_out.unwrap_or(m.duration))
        } else if let Some(c) = self.current_clip().and_then(|id| self.tl().clip(id)) {
            (c.media, c.source_in, c.source_in + c.source_len(fps))
        } else {
            self.notify("Bitte im Quell-Viewer In/Out setzen oder einen Clip auswählen");
            return;
        };
        let Some(mut m) = self.project.media(mid).cloned() else { return };
        let id = self.project.id();
        m.id = id;
        m.name = format!("{} (Subclip {})", m.name, fmt_secs(a));
        m.mark_in = Some(a);
        m.mark_out = Some(b);
        m.ext.subclip_of = Some(mid);
        m.bin = self.current_bin;
        let name = m.name.clone();
        self.project.media.push(m);
        self.sel_media.clear();
        self.sel_media.insert(id);
        self.label("Bereich als eigenen Clip ablegen");
        self.notify(format!("Subclip „{name}“ im Media Pool angelegt"));
    }

    fn external_edit(&mut self) {
        let Some(c) = self.current_clip().and_then(|id| self.tl().clip(id).cloned()) else {
            self.notify("Bitte einen Clip auswählen");
            return;
        };
        let dir = data_dir().join("Extern");
        let _ = std::fs::create_dir_all(&dir);
        let mut r = self.project.render.clone();
        r.format = RenderFormat::Mp4H264;
        r.width = self.project.settings.width;
        r.height = self.project.settings.height;
        r.export_video = true;
        r.export_audio = true;
        r.range = Some((c.start, c.end()));
        r.individual_clips = false;
        r.file_name = format!("{}_extern_{}", c.name.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_"), c.id);
        r.location = dir.to_string_lossy().to_string();
        let id = self.project.id();
        let tl = self.project.current_timeline;
        self.project.jobs.push(RenderJob { id, timeline: tl, settings: r, status: JobStatus::Queued, progress: 0.0, message: "Wartet".into(), output: String::new() });
        self.render_all = true;
        self.start_next_job();
        let _ = !crate::dlg::headless() && std::process::Command::new("explorer").arg(&dir).spawn().is_ok();
        self.notify(format!("„{}“ wird für die externe Bearbeitung nach {} gerendert", c.name, dir.display()));
    }

    fn import_edl(&mut self) {
        let Some(f) = crate::dlg::file().add_filter("EDL", &["edl"]).pick_file() else {
            self.notify("Import abgebrochen");
            return;
        };
        let Ok(text) = std::fs::read_to_string(&f) else {
            self.notify("EDL konnte nicht gelesen werden");
            return;
        };
        self.import_edl_text(&text);
    }
    pub fn import_edl_text(&mut self, text: &str) {
        let fps = self.fps();
        struct Ev {
            src_in: i64,
            src_out: i64,
            rec_in: i64,
            rec_out: i64,
            video: bool,
            reel: String,
            name: String,
        }
        let mut evs: Vec<Ev> = vec![];
        let mut title = String::new();
        for line in text.lines() {
            let l = line.trim();
            if let Some(t) = l.strip_prefix("TITLE:") {
                title = t.trim().to_string();
                continue;
            }
            if let Some(n) = l.strip_prefix("* FROM CLIP NAME:") {
                if let Some(e) = evs.last_mut() {
                    e.name = n.trim().to_string();
                }
                continue;
            }
            let p: Vec<&str> = l.split_whitespace().collect();
            if p.len() >= 8 && p[0].chars().all(|c| c.is_ascii_digit()) {
                let tcs: Vec<i64> = p[p.len() - 4..].iter().filter_map(|t| parse_tc(t, fps)).collect();
                if tcs.len() == 4 {
                    evs.push(Ev { src_in: tcs[0], src_out: tcs[1], rec_in: tcs[2], rec_out: tcs[3], video: p[2].contains('V'), reel: p[1].to_string(), name: String::new() });
                }
            }
        }
        if evs.is_empty() {
            self.notify("In der EDL wurden keine Ereignisse gefunden");
            return;
        }
        let rec0 = evs.iter().map(|e| e.rec_in).min().unwrap_or(0);
        let tid = self.project.new_timeline(if title.is_empty() { "EDL-Import" } else { &title });
        let mut found = 0;
        let mut missing = 0;
        for e in &evs {
            let key = if e.name.is_empty() { e.reel.clone() } else { e.name.clone() };
            let stem = |s: &str| std::path::Path::new(s).file_stem().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            let m = self.project.media.iter().find(|m| m.name.eq_ignore_ascii_case(&key) || stem(&m.name) == stem(&key) || stem(&m.path) == stem(&key)).cloned();
            let Some(m) = m else {
                missing += 1;
                continue;
            };
            let mut c = edit_ops::new_clip(&mut self.project, &m, e.rec_in - rec0, (e.rec_out - e.rec_in).max(1), e.src_in as f64 / fps);
            c.name = m.name.clone();
            // different lengths of source and record mean a speed change
            let (s, r) = ((e.src_out - e.src_in) as f64, (e.rec_out - e.rec_in).max(1) as f64);
            if s > 0.0 && (s - r).abs() > 1.0 {
                c.speed = s / r;
            }
            let tl = self.project.timelines.iter_mut().find(|t| t.id == tid).unwrap();
            if e.video && m.has_video {
                tl.video[0].clips.push(c.clone());
            }
            if m.has_audio && !tl.audio.is_empty() {
                let mut ca = c;
                ca.id = u64::MAX / 2 + found as u64;
                tl.audio[0].clips.push(ca);
            }
            found += 1;
        }
        // real ids for audio copies
        let tl = self.project.timelines.iter().position(|t| t.id == tid).unwrap();
        let n = self.project.timelines[tl].audio.first().map(|t| t.clips.len()).unwrap_or(0);
        for i in 0..n {
            let id = self.project.id();
            let c = &mut self.project.timelines[tl].audio[0].clips[i];
            if c.id > u64::MAX / 4 {
                c.id = id;
            }
        }
        self.project.timelines[tl].sort_clips();
        self.project.current_timeline = tid;
        self.label("EDL importieren");
        self.notify(format!("EDL importiert: {found} Ereignis(se) verknüpft, {missing} ohne passende Medien (vorher importieren)"));
    }

    fn import_meta_csv(&mut self) {
        let Some(f) = crate::dlg::file().add_filter("CSV", &["csv", "txt"]).pick_file() else {
            self.notify("Import abgebrochen");
            return;
        };
        let Ok(text) = std::fs::read_to_string(&f) else {
            self.notify("Datei konnte nicht gelesen werden");
            return;
        };
        let mut lines = text.lines();
        let Some(head) = lines.next() else { return };
        let sep = if head.contains(';') { ';' } else { ',' };
        let cols: Vec<String> = split_csv(head, sep).into_iter().map(|c| c.to_lowercase()).collect();
        let idx = |names: &[&str]| cols.iter().position(|c| names.iter().any(|n| c == n));
        let (iname, iscene, itake, icom, ikw, ipeople) = (idx(&["dateiname", "file name", "name", "clipname"]), idx(&["szene", "scene"]), idx(&["take"]), idx(&["kommentar", "kommentare", "comments"]), idx(&["stichwörter", "stichworte", "keywords"]), idx(&["personen", "people"]));
        let Some(iname) = iname else {
            self.notify("Die CSV braucht eine Spalte „Dateiname“ oder „Name“");
            return;
        };
        let mut n = 0;
        for l in lines {
            let v = split_csv(l, sep);
            let Some(name) = v.get(iname) else { continue };
            let name_l = name.to_lowercase();
            for m in self.project.media.iter_mut() {
                let fname = std::path::Path::new(&m.path).file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
                if m.name.to_lowercase() == name_l || fname == name_l {
                    if let Some(x) = iscene.and_then(|i| v.get(i)) {
                        m.scene = x.clone();
                    }
                    if let Some(x) = itake.and_then(|i| v.get(i)) {
                        m.take = x.clone();
                    }
                    if let Some(x) = icom.and_then(|i| v.get(i)) {
                        m.comments = x.clone();
                    }
                    if let Some(x) = ikw.and_then(|i| v.get(i)) {
                        m.keywords = x.clone();
                    }
                    if let Some(x) = ipeople.and_then(|i| v.get(i)) {
                        m.ext.people = x.split(['/', '|']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                    }
                    n += 1;
                }
            }
        }
        self.label("Metadaten importieren");
        self.notify(format!("Metadaten für {n} Clip(s) übernommen"));
    }

    fn export_meta_csv(&mut self, timeline: bool) {
        let name = if timeline { format!("{} Metadaten.csv", self.tl().name) } else { "Media Pool Metadaten.csv".to_string() };
        let Some(p) = crate::dlg::file().add_filter("CSV", &["csv"]).set_file_name(name).save_file() else {
            self.notify("Export abgebrochen");
            return;
        };
        let fps = self.fps();
        let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        let mut out = String::new();
        if timeline {
            out += "Spur;Clipname;Dateiname;Anfang;Ende;Dauer;Quelle In;Szene;Take;Kommentar;Stichwörter;Fähnchen;Clipfarbe\n";
            let tl = self.tl();
            for (k, tracks) in [("V", &tl.video), ("A", &tl.audio)] {
                for (i, t) in tracks.iter().enumerate() {
                    for c in &t.clips {
                        let m = self.project.media(c.media);
                        let fname = m.map(|m| std::path::Path::new(&m.path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| m.name.clone())).unwrap_or_default();
                        let flags: Vec<&str> = c.ext.flags.iter().map(|f| f.name()).collect();
                        out += &format!(
                            "{k}{};{};{};{};{};{};{};{};{};{};{};{};{}\n",
                            i + 1,
                            q(&c.name),
                            q(&fname),
                            fmt_tc(c.start + tl.start_tc, fps),
                            fmt_tc(c.end() + tl.start_tc, fps),
                            fmt_tc(c.duration, fps),
                            fmt_tc((c.source_in * fps).round() as i64, fps),
                            q(m.map(|m| m.scene.as_str()).unwrap_or("")),
                            q(m.map(|m| m.take.as_str()).unwrap_or("")),
                            q(m.map(|m| m.comments.as_str()).unwrap_or("")),
                            q(m.map(|m| m.keywords.as_str()).unwrap_or("")),
                            q(&flags.join("/")),
                            q(c.color.name())
                        );
                    }
                }
            }
        } else {
            out += "Dateiname;Name;Typ;Dauer;Auflösung;Bildrate;Codec;Szene;Take;Kommentar;Stichwörter;Personen;Bewertung;Pfad\n";
            for m in &self.project.media {
                let fname = std::path::Path::new(&m.path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                out += &format!(
                    "{};{};{};{};{}x{};{:.3};{};{};{};{};{};{};{};{}\n",
                    q(&fname),
                    q(&m.name),
                    m.kind_name(),
                    fmt_secs(m.duration),
                    m.width,
                    m.height,
                    m.fps,
                    q(&m.codec),
                    q(&m.scene),
                    q(&m.take),
                    q(&m.comments),
                    q(&m.keywords),
                    q(&m.ext.people.join("/")),
                    m.rating,
                    q(&m.path)
                );
            }
        }
        match std::fs::write(&p, format!("\u{feff}{out}")) {
            Ok(_) => self.notify(format!("Metadaten exportiert: {}", p.display())),
            Err(e) => self.notify(format!("Export fehlgeschlagen: {e}")),
        }
    }
}

pub fn split_csv(line: &str, sep: char) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut inq = false;
    let mut chars = line.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if inq && chars.peek() == Some(&'"') {
                cur.push('"');
                chars.next();
            } else {
                inq = !inq;
            }
        } else if c == sep && !inq {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    out.push(cur.trim().to_string());
    out
}

pub fn walk_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                v.extend(walk_files(&p));
            } else {
                v.push(p);
            }
        }
    }
    v
}

/// gaps between clips of a track (from frame 0 to the last clip)
pub fn track_gaps(t: Option<&Track>) -> Vec<(i64, i64)> {
    let Some(t) = t else { return vec![] };
    let mut v = vec![];
    let mut pos = 0;
    let mut clips: Vec<&Clip> = t.clips.iter().collect();
    clips.sort_by_key(|c| c.start);
    for c in clips {
        if c.start > pos {
            v.push((pos, c.start));
        }
        pos = pos.max(c.end());
    }
    v
}
