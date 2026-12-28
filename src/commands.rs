//! What every action does.
use crate::actions::Action;
use crate::app::*;
use crate::edit_ops::{self, EditMode};
use crate::model::*;
use egui::Context;
use std::collections::HashSet;

impl App {
    pub fn run_action(&mut self, ctx: &Context, a: Action) {
        let fps = self.fps();
        match a {
            // ---------------- Datei
            Action::NewProject => {
                self.dialog = Some(Dialog::ProjectManager { selected: None, search: String::new(), new_name: "Neues Projekt".into(), rename: None });
            }
            Action::ProjectManager => {
                self.dialog = Some(Dialog::ProjectManager { selected: None, search: String::new(), new_name: String::new(), rename: None });
            }
            Action::SaveProject => self.save_project(),
            Action::SaveProjectAs => {
                if let Some(p) = crate::dlg::file().add_filter("Schnittwerk-Projekt", &["swproj"]).set_file_name(format!("{}.swproj", self.project.name)).save_file() {
                    if let Some(stem) = p.file_stem() {
                        self.project.name = stem.to_string_lossy().to_string();
                    }
                    self.team_leave();
                    self.project.ext.collab = false;
                    self.project_path = Some(p);
                    self.save_project();
                }
            }
            Action::ImportMedia => {
                if let Some(files) = crate::dlg::file()
                    .add_filter("Medien", &[crate::media::VIDEO_EXT, crate::media::AUDIO_EXT, crate::media::IMAGE_EXT].concat())
                    .add_filter("Alle Dateien", &["*"])
                    .pick_files()
                {
                    self.import_files(files);
                } else {
                    self.notify("Import abgebrochen");
                }
            }
            Action::ImportFolder => {
                if let Some(d) = crate::dlg::file().pick_folder() {
                    // create a bin named after the folder
                    let id = self.project.id();
                    let name = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or("Ordner".into());
                    self.project.bins.push(Bin { id, name, parent: Some(1), smart: false });
                    self.current_bin = id;
                    self.import_files(vec![d]);
                }
            }
            Action::ImportProject => {
                if let Some(f) = crate::dlg::file().add_filter("Schnittwerk-Projekt", &["swproj", "json"]).pick_file() {
                    // copy into the project library, then open
                    let _ = std::fs::create_dir_all(projects_dir());
                    let dest = projects_dir().join(f.file_name().unwrap_or_default());
                    let _ = std::fs::copy(&f, &dest);
                    self.load_project(dest);
                }
            }
            Action::ExportProject => {
                if let Some(p) = crate::dlg::file().add_filter("Schnittwerk-Projekt", &["swproj"]).set_file_name(format!("{}.swproj", self.project.name)).save_file() {
                    match serde_json::to_string_pretty(&self.project).map_err(|e| e.to_string()).and_then(|s| std::fs::write(&p, s).map_err(|e| e.to_string())) {
                        Ok(_) => self.notify(format!("Projekt exportiert: {}", p.display())),
                        Err(e) => self.notify(format!("Export fehlgeschlagen: {e}")),
                    }
                }
            }
            Action::ExportEdl => {
                if let Some(p) = crate::dlg::file().add_filter("EDL", &["edl"]).set_file_name(format!("{}.edl", self.tl().name)).save_file() {
                    let s = edit_ops::export_edl(&self.project, self.tl());
                    match std::fs::write(&p, s) {
                        Ok(_) => self.notify(format!("EDL exportiert: {}", p.display())),
                        Err(e) => self.notify(format!("Export fehlgeschlagen: {e}")),
                    }
                }
            }
            Action::ExportFrame => {
                if let Some(p) = crate::dlg::file().add_filter("PNG", &["png"]).add_filter("JPEG", &["jpg"]).set_file_name("Standbild.png").save_file() {
                    let (w, h) = (self.project.settings.width as usize, self.project.settings.height as usize);
                    self.busy = Some(("Standbild wird gerechnet …".into(), std::time::Instant::now()));
                    let proj = self.project.clone();
                    let tl = self.tl().clone();
                    let f = tl.playhead;
                    let r = crate::render::Renderer::new(&proj, w, h, Default::default());
                    let mut src = crate::render::ExportSources::new(w, h);
                    let img = r.render(&tl, f, &mut src);
                    let rgba = img.to_rgba8();
                    self.busy = None;
                    match image::RgbaImage::from_raw(w as u32, h as u32, rgba).map(|i| image::DynamicImage::ImageRgba8(i).to_rgb8().save(&p)) {
                        Some(Ok(_)) => self.notify(format!("Standbild gespeichert: {}", p.display())),
                        _ => self.notify("Standbild konnte nicht gespeichert werden"),
                    }
                }
            }
            Action::NewTimeline => {
                let n = self.project.timelines.len() + 1;
                self.dialog = Some(Dialog::NewTimeline { name: format!("Timeline {n}"), v: 1, a: 2, from_selection: !self.sel_media.is_empty() });
            }
            Action::DuplicateTimeline => {
                let mut t = self.tl().clone();
                t.id = self.project.id();
                t.name = format!("{} Kopie", t.name);
                let id = t.id;
                self.project.timelines.push(t);
                self.project.current_timeline = id;
                self.label("Timeline duplizieren");
                self.notify("Timeline dupliziert");
            }
            Action::NewBin => {
                let id = self.project.id();
                let n = self.project.bins.len();
                let parent = Some(self.current_bin);
                self.project.bins.push(Bin { id, name: format!("Bin {n}"), parent, smart: false });
                self.current_bin = id;
                self.label("Neuer Bin");
                self.dialog = Some(Dialog::Rename { what: RenameTarget::Bin(id), text: format!("Bin {n}") });
            }
            Action::ProjectSettings => {
                self.dialog = Some(Dialog::ProjectSettings { tab: 0, draft: self.project.settings.clone() });
            }
            Action::Preferences => self.dialog = Some(Dialog::Preferences { tab: 0 }),
            Action::KeyboardCustomize => self.dialog = Some(Dialog::Keyboard { search: String::new(), capturing: None }),
            Action::RelinkMedia => {
                let offline: Vec<Id> = self
                    .project
                    .media
                    .iter()
                    .filter(|m| !m.path.is_empty() && !std::path::Path::new(&m.path).exists())
                    .map(|m| m.id)
                    .collect();
                let targets: Vec<Id> = if !self.sel_media.is_empty() { self.sel_media.iter().cloned().collect() } else { offline };
                if targets.is_empty() {
                    self.notify("Alle Medien sind verknüpft");
                } else if let Some(dir) = crate::dlg::file().set_title("Ordner mit den Mediendateien wählen").pick_folder() {
                    if self.x.task.is_some() {
                        self.notify("Es läuft bereits ein Hintergrundvorgang");
                        return;
                    }
                    let want: Vec<MediaItem> = targets.iter().filter_map(|id| self.project.media(*id)).filter(|m| !m.path.is_empty()).cloned().collect();
                    self.x.task = Some(crate::extras::BgTask::spawn("Fehlende Medien suchen", self.page, move |set, cancelled| crate::extras::BgResult::Relinked(crate::places::search(&dir, &want, set, cancelled))));
                }
            }
            Action::Quit => {
                if self.dirty {
                    self.save_project();
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            // ---------------- Bearbeiten
            Action::Undo => self.do_undo(),
            Action::Redo => self.do_redo(),
            Action::History => self.dialog = Some(Dialog::History),
            Action::Copy | Action::Cut => {
                let tl = self.tl();
                let mut v = vec![];
                for kind in [TrackKind::Video, TrackKind::Audio] {
                    for (ti, t) in tl.tracks(kind).iter().enumerate() {
                        for c in &t.clips {
                            if self.sel.contains(&c.id) {
                                v.push((kind, ti, c.clone()));
                            }
                        }
                    }
                }
                if v.is_empty() {
                    self.notify("Keine Clips ausgewählt");
                    return;
                }
                let n = v.len();
                self.clipboard = v;
                if a == Action::Cut {
                    let sel = self.sel.clone();
                    edit_ops::delete_clips(self.tlm(), &sel, false);
                    self.sel.clear();
                    self.label("Ausschneiden");
                }
                self.notify(format!("{n} Clip(s) in der Zwischenablage"));
            }
            Action::Paste | Action::PasteInsert => {
                if self.clipboard.is_empty() {
                    self.notify("Zwischenablage ist leer");
                    return;
                }
                let min = self.clipboard.iter().map(|c| c.2.start).min().unwrap_or(0);
                let max = self.clipboard.iter().map(|c| c.2.end()).max().unwrap_or(0);
                let ph = self.tl().playhead;
                let clips = self.clipboard.clone();
                if a == Action::PasteInsert {
                    let mut next = self.project.next_id;
                    let mut ids = || {
                        next += 1;
                        next
                    };
                    let tl = self.project.timeline_mut().unwrap();
                    edit_ops::insert_gap(tl, ph, max - min, fps, &mut ids);
                    self.project.next_id = next;
                }
                let mut link_map = std::collections::HashMap::new();
                self.sel.clear();
                for (kind, ti, mut c) in clips {
                    c.id = self.project.id();
                    c.start = ph + (c.start - min);
                    if let Some(l) = c.link {
                        let nl = *link_map.entry(l).or_insert_with(|| self.project.id());
                        c.link = Some(nl);
                    }
                    self.sel.insert(c.id);
                    let tl = self.tlm();
                    while tl.tracks(kind).len() <= ti {
                        let n = tl.tracks(kind).len();
                        let id = tl.id * 1000 + n as u64 + 7;
                        tl.tracks_mut(kind).push(Track::new(id, kind, n));
                    }
                    let mut moved = HashSet::new();
                    moved.insert(c.id);
                    let (s, e) = (c.start, c.end());
                    let mut next = 0u64;
                    let mut nid = || {
                        next += 1;
                        u64::MAX / 2 + next
                    };
                    edit_ops::clear_range(&mut tl.tracks_mut(kind)[ti], s, e, fps, &mut nid, &moved);
                    tl.tracks_mut(kind)[ti].clips.push(c);
                }
                self.fix_temp_ids();
                self.tlm().sort_clips();
                self.tlm().playhead = ph + (max - min);
                self.label("Einfügen");
            }
            Action::PasteAttributes => {
                if self.clipboard.is_empty() {
                    self.notify("Zwischenablage ist leer – zuerst einen Clip kopieren (Strg+C)");
                    return;
                }
                if self.sel.is_empty() {
                    self.notify("Bitte die Zielclips auswählen");
                    return;
                }
                self.x.dlg = Some(crate::extras::XDialog::Attributes { paste: true, transform: true, grade: true, fx: true, audio: true, speed: false, keys: true });
            }
            Action::PasteAttributesAll => {
                let Some((_, _, src)) = self.clipboard.first().cloned() else {
                    self.notify("Zwischenablage ist leer");
                    return;
                };
                let sel = self.sel.clone();
                for id in sel {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.transform = src.transform.clone();
                        c.set_grade(src.grade.clone());
                        c.fx = src.fx.clone();
                        c.volume_db = src.volume_db;
                        c.pan = src.pan;
                        c.speed = src.speed;
                    }
                }
                self.label("Attribute einfügen");
                self.notify("Attribute (Transformation, Grade, Effekte, Ton, Tempo) eingefügt");
            }
            Action::Delete | Action::RippleDelete => {
                let a = if a == Action::Delete && self.prefs.x.ripple_delete { Action::RippleDelete } else { a };
                if let Some(ts) = self.x.sel_transitions.take().filter(|t| !t.is_empty()) {
                    let mut n = 0;
                    for id in &ts {
                        if let Some(c) = self.tlm().clip_mut(*id) {
                            n += c.transition_in.take().is_some() as usize + c.transition_out.take().is_some() as usize;
                        }
                    }
                    self.label("Übergänge löschen");
                    self.notify(format!("{n} Übergang/Übergänge gelöscht"));
                    return;
                }
                if self.sel.is_empty() {
                    // delete marked in/out range
                    let tl = self.tl();
                    if let (Some(i), Some(o)) = (tl.mark_in, tl.mark_out) {
                        if o > i {
                            let mut next = self.project.next_id;
                            let mut ids = || {
                                next += 1;
                                next
                            };
                            let tl = self.project.timeline_mut().unwrap();
                            if a == Action::RippleDelete {
                                edit_ops::ripple_remove(tl, i, o, fps, &mut ids);
                            } else {
                                let none = HashSet::new();
                                for t in tl.video.iter_mut().chain(tl.audio.iter_mut()) {
                                    if !t.locked && !t.ext.no_auto_select {
                                        edit_ops::clear_range(t, i, o, fps, &mut ids, &none);
                                    }
                                }
                            }
                            self.project.next_id = next;
                            self.label("Bereich löschen");
                            return;
                        }
                    }
                    if let Some(f) = self.sel_marker.take() {
                        self.tlm().markers.retain(|m| m.frame != f);
                        self.label("Marker löschen");
                        return;
                    }
                    if self.page == Page::Media || !self.sel_media.is_empty() && self.page != Page::Edit {
                        self.delete_selected_media();
                        return;
                    }
                    self.notify("Nichts ausgewählt");
                    return;
                }
                let sel = self.sel.clone();
                edit_ops::delete_clips(self.tlm(), &sel, a == Action::RippleDelete);
                self.sel.clear();
                self.label(if a == Action::RippleDelete { "Ripple-Löschen" } else { "Löschen" });
            }
            Action::SelectAll => {
                if self.page == Page::Media {
                    self.sel_media = self.project.media.iter().filter(|m| m.bin == self.current_bin).map(|m| m.id).collect();
                } else {
                    self.sel = self.tl().all_clips().map(|c| c.id).collect();
                }
            }
            Action::DeselectAll => {
                self.sel.clear();
                self.sel_media.clear();
            }
            Action::SelectForward => {
                let ph = self.tl().playhead;
                self.sel = self.tl().all_clips().filter(|c| c.end() > ph).map(|c| c.id).collect();
            }
            Action::Duplicate => {
                self.queue.push(Action::Copy);
                let end = self.tl().all_clips().filter(|c| self.sel.contains(&c.id)).map(|c| c.end()).max().unwrap_or(0);
                self.tlm().playhead = end;
                self.queue.push(Action::Paste);
            }
            Action::InsertEdit => self.do_edit(EditMode::Insert),
            Action::OverwriteEdit => self.do_edit(EditMode::Overwrite),
            Action::ReplaceEdit => self.do_edit(EditMode::Replace),
            Action::PlaceOnTop => self.do_edit(EditMode::PlaceOnTop),
            Action::AppendEdit => self.do_edit(EditMode::Append),
            Action::RippleOverwrite => self.do_edit(EditMode::RippleOverwrite),
            Action::FitToFill => self.do_edit(EditMode::FitToFill),
            Action::SmartInsert => self.do_edit(EditMode::SmartInsert),
            Action::SourceOverwrite => self.do_edit(EditMode::SourceOverwrite),
            // ---------------- Trimmen
            Action::ToolSelect | Action::ToolTrim | Action::ToolDynamic | Action::ToolBlade => {
                self.tool = match a {
                    Action::ToolSelect => Tool::Select,
                    Action::ToolTrim => Tool::Trim,
                    Action::ToolDynamic => Tool::Dynamic,
                    _ => Tool::Blade,
                };
                self.x.focus_tool = false;
                self.x.range_tool = false;
                self.notify(a.name());
            }
            Action::TrimStart | Action::TrimEnd | Action::ExtendEdit => {
                let ph = self.tl().playhead;
                let targets: Vec<Id> = if self.sel.is_empty() {
                    self.tl().all_clips().filter(|c| ph > c.start && ph < c.end()).map(|c| c.id).collect()
                } else {
                    self.sel.iter().cloned().collect()
                };
                if targets.is_empty() {
                    self.notify("Kein Clip am Playhead");
                    return;
                }
                let media: Vec<(Id, f64, bool)> = self.project.media.iter().map(|m| (m.id, m.duration, m.is_still())).collect();
                for id in targets {
                    let Some(c) = self.tlm().clip_mut(id) else { continue };
                    let (dur, still) = media.iter().find(|m| m.0 == c.media).map(|m| (m.1, m.2)).unwrap_or((0.0, true));
                    match a {
                        Action::TrimStart if ph > c.start && ph < c.end() => {
                            let d = ph - c.start;
                            edit_ops::trim_head(c, d, fps);
                        }
                        Action::TrimEnd if ph > c.start && ph < c.end() => {
                            let d = c.end() - ph;
                            edit_ops::trim_tail(c, d, fps);
                        }
                        Action::ExtendEdit => {
                            if ph > c.end() {
                                let maxd = if still { i64::MAX } else { ((dur - c.source_in) * fps / c.speed) as i64 };
                                c.duration = (ph - c.start).min(maxd).max(1);
                            } else if ph < c.start {
                                let back = ((c.source_in * fps / c.speed) as i64).min(c.start - ph);
                                let back = if still { c.start - ph } else { back };
                                c.start -= back;
                                c.duration += back;
                                c.source_in = (c.source_in - back as f64 / fps * c.speed).max(0.0);
                            } else if ph > c.start {
                                let d = c.end() - ph;
                                edit_ops::trim_tail(c, d, fps);
                            }
                        }
                        _ => {}
                    }
                }
                self.label(a.name());
            }
            Action::NudgeLeft | Action::NudgeRight | Action::NudgeLeft5 | Action::NudgeRight5 => {
                let d = match a {
                    Action::NudgeLeft => -1,
                    Action::NudgeRight => 1,
                    Action::NudgeLeft5 => -5,
                    _ => 5,
                };
                if self.sel.is_empty() {
                    if let Some(ep) = self.x.edit_point {
                        // a selected edit point is trimmed by the nudge keys
                        self.trim_edit_point(d, ep.side);
                        return;
                    }
                    let f = self.tl().playhead + d;
                    self.seek(f);
                    return;
                }
                let sel = self.sel.clone();
                for id in &sel {
                    if let Some(c) = self.tlm().clip_mut(*id) {
                        c.start = (c.start + d).max(0);
                    }
                }
                let mut next = self.project.next_id;
                let mut ids = || {
                    next += 1;
                    next
                };
                edit_ops::commit_move(self.project.timeline_mut().unwrap(), &sel, fps, &mut ids);
                self.project.next_id = next;
                self.label("Verschieben");
            }
            // ---------------- Timeline
            Action::Split => {
                let ph = self.tl().playhead;
                let only = if self.sel.is_empty() { None } else { Some(self.sel.clone()) };
                let mut next = self.project.next_id;
                let mut ids = || {
                    next += 1;
                    next
                };
                let n = edit_ops::split_at(self.project.timeline_mut().unwrap(), ph, fps, &mut ids, only.as_ref());
                self.project.next_id = next;
                if n == 0 {
                    self.notify("Am Playhead liegt kein Clip zum Teilen");
                } else {
                    self.label("Teilen");
                }
            }
            Action::ToggleSnapping => {
                self.snapping = !self.snapping;
                self.notify(if self.snapping { "Einrasten an" } else { "Einrasten aus" });
            }
            Action::ToggleLinkedSel => {
                self.linked_sel = !self.linked_sel;
                self.notify(if self.linked_sel { "Verknüpfte Auswahl an" } else { "Verknüpfte Auswahl aus" });
            }
            Action::AddVideoTrack | Action::AddAudioTrack => {
                let kind = if a == Action::AddVideoTrack { TrackKind::Video } else { TrackKind::Audio };
                let id = self.project.id();
                let tl = self.tlm();
                let n = tl.tracks(kind).len();
                tl.tracks_mut(kind).push(Track::new(id, kind, n));
                self.label("Spur hinzufügen");
            }
            Action::DeleteEmptyTracks => {
                let tl = self.tlm();
                let before = tl.video.len() + tl.audio.len();
                let keep_v = tl.video.iter().any(|t| !t.clips.is_empty());
                tl.video.retain(|t| !t.clips.is_empty());
                tl.audio.retain(|t| !t.clips.is_empty());
                if !keep_v && tl.video.is_empty() {
                    let id = tl.id + 77;
                    tl.video.push(Track::new(id, TrackKind::Video, 0));
                }
                let n = before - (tl.video.len() + tl.audio.len());
                self.target_v = 0;
                self.target_a = 0;
                self.label("Leere Spuren löschen");
                self.notify(format!("{n} leere Spur(en) gelöscht"));
            }
            Action::AddTransition | Action::AddVideoTransition | Action::AddAudioTransition => {
                let ph = self.tl().playhead;
                let len = self.project.settings.default_transition_frames.max(1);
                let tl = self.tlm();
                let mut n = 0;
                let kinds: Vec<TrackKind> = match a {
                    Action::AddVideoTransition => vec![TrackKind::Video],
                    Action::AddAudioTransition => vec![TrackKind::Audio],
                    _ => vec![TrackKind::Video, TrackKind::Audio],
                };
                for kind in kinds {
                    for t in tl.tracks_mut(kind).iter_mut() {
                        if t.locked {
                            continue;
                        }
                        // nearest edit point within 1 second of the playhead
                        let mut best: Option<(usize, i64)> = None;
                        for (i, c) in t.clips.iter().enumerate() {
                            let d = (c.start - ph).abs();
                            if d <= fps as i64 && best.is_none_or(|b| d < b.1) {
                                best = Some((i, d));
                            }
                        }
                        if let Some((i, _)) = best {
                            let kindt = if kind == TrackKind::Audio { TransitionKind::AudioCrossfade } else { TransitionKind::CrossDissolve };
                            let c = &mut t.clips[i];
                            c.transition_in = Some(Transition { kind: kindt, frames: len.min(c.duration) });
                            if kind == TrackKind::Audio {
                                c.fade_in = len.min(c.duration);
                            }
                            n += 1;
                        }
                    }
                }
                if n == 0 {
                    // apply to selected clips
                    let sel = self.sel.clone();
                    for id in sel {
                        if let Some(c) = self.tlm().clip_mut(id) {
                            c.transition_in = Some(Transition { kind: TransitionKind::CrossDissolve, frames: len.min(c.duration) });
                            n += 1;
                        }
                    }
                }
                if n == 0 {
                    self.notify("Kein Schnittpunkt in der Nähe des Playheads");
                } else {
                    self.label("Übergang einsetzen");
                }
            }
            Action::CloseGaps => {
                edit_ops::close_gaps(self.tlm());
                self.label("Lücken schließen");
            }
            Action::DeleteGap => {
                let ph = self.tl().playhead;
                let mut ok = false;
                let nv = self.tl().video.len();
                let na = self.tl().audio.len();
                for ti in 0..nv {
                    ok |= edit_ops::delete_gap_at(self.tlm(), TrackKind::Video, ti, ph);
                }
                for ti in 0..na {
                    ok |= edit_ops::delete_gap_at(self.tlm(), TrackKind::Audio, ti, ph);
                }
                if ok {
                    self.label("Lücke löschen");
                } else {
                    self.notify("Am Playhead ist keine Lücke");
                }
            }
            Action::ZoomIn | Action::ZoomOut | Action::ZoomFit => {
                let keys: Vec<String> = self.views.keys().cloned().collect();
                let end = self.tl().end().max(fps as i64 * 10) as f32;
                for k in keys {
                    let v = self.views.get_mut(&k).unwrap();
                    match a {
                        Action::ZoomIn => v.ppf = (v.ppf * 1.5).min(60.0),
                        Action::ZoomOut => v.ppf = (v.ppf / 1.5).max(0.005),
                        _ => {
                            v.ppf = (1100.0 / end).clamp(0.005, 60.0);
                            v.scroll = 0.0;
                        }
                    }
                }
            }
            Action::DetectScenes => self.start_scene_detect(),
            // ---------------- Clip
            Action::ToggleClipEnabled => {
                let sel = self.target_clips();
                for id in sel {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.enabled = !c.enabled;
                    }
                }
                self.label("Clip aktivieren/deaktivieren");
            }
            Action::ChangeSpeed => {
                if let Some(id) = self.target_clips().first().cloned() {
                    let c = self.tl().clip(id).unwrap();
                    self.dialog = Some(Dialog::Speed { clip: id, pct: c.speed * 100.0, reverse: c.reverse, freeze: c.freeze, ripple: true });
                } else {
                    self.notify("Bitte einen Clip auswählen");
                }
            }
            Action::FreezeFrame => {
                let ids = self.target_clips();
                let ph = self.tl().playhead;
                for id in ids {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        if ph >= c.start && ph < c.end() {
                            c.source_in = c.source_time(ph, fps);
                        }
                        c.freeze = !c.freeze;
                        c.speed = 1.0;
                    }
                }
                self.label("Standbild");
            }
            Action::ReverseClip => {
                for id in self.target_clips() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.reverse = !c.reverse;
                    }
                }
                self.label("Rückwärts");
            }
            Action::SyncByAudio => self.start_sync_timeline(),
            Action::AutoBalance => self.auto_balance(),
            Action::DecomposeClip => self.decompose_clips(),
            Action::QuickExport => {
                if self.tl().end() == 0 {
                    self.notify("Die Timeline ist leer – nichts zu exportieren");
                } else {
                    self.dialog = Some(Dialog::QuickExport { preset: 3, loud: false });
                }
            }
            Action::StabilizeClip => self.start_process(crate::process::ProcKind::Stabilize, 0.5),
            Action::DenoiseLight => self.start_process(crate::process::ProcKind::Denoise, 0.3),
            Action::DenoiseStrong => self.start_process(crate::process::ProcKind::Denoise, 0.8),
            Action::CloneMedia => self.open_clone(),
            Action::ToggleProxies => {
                self.prefs.use_proxies = !self.prefs.use_proxies;
                self.save_prefs();
                self.tex_keys.clear();
                self.notify(if self.prefs.use_proxies { "Wiedergabe mit Arbeitskopien (falls vorhanden)" } else { "Wiedergabe mit Originalmedien" });
            }
            Action::CreateProxies => self.create_proxies(false),
            Action::CreateProxiesAll => self.create_proxies(true),
            Action::DeleteProxies => self.delete_proxies(),
            Action::AddSubtitle => self.add_subtitle(),
            Action::ImportSrt => self.import_srt(),
            Action::ExportSrt => self.export_srt(),
            Action::ToggleSubtitles => {
                self.show_subtitles = !self.show_subtitles;
                if self.show_subtitles && self.page != Page::Edit {
                    self.page = Page::Edit;
                }
            }
            Action::CreateMulticam => self.start_multicam(),
            Action::ToggleMulticamView => {
                self.mc_view = !self.mc_view;
                self.notify(if self.mc_view { "Mehrkamera-Ansicht an" } else { "Mehrkamera-Ansicht aus" });
            }
            Action::Angle1 | Action::Angle2 | Action::Angle3 | Action::Angle4 | Action::Angle5 | Action::Angle6 | Action::Angle7 | Action::Angle8 | Action::Angle9 => {
                let n = [Action::Angle1, Action::Angle2, Action::Angle3, Action::Angle4, Action::Angle5, Action::Angle6, Action::Angle7, Action::Angle8, Action::Angle9].iter().position(|x| *x == a).unwrap_or(0);
                self.multicam_angle(n, true);
            }
            Action::SwitchAngle1 | Action::SwitchAngle2 | Action::SwitchAngle3 | Action::SwitchAngle4 | Action::SwitchAngle5 | Action::SwitchAngle6 | Action::SwitchAngle7 | Action::SwitchAngle8 | Action::SwitchAngle9 => {
                let n = [Action::SwitchAngle1, Action::SwitchAngle2, Action::SwitchAngle3, Action::SwitchAngle4, Action::SwitchAngle5, Action::SwitchAngle6, Action::SwitchAngle7, Action::SwitchAngle8, Action::SwitchAngle9].iter().position(|x| *x == a).unwrap_or(0);
                self.multicam_angle(n, false);
            }
            Action::LinkClips => {
                let l = self.project.id();
                let sel = self.sel.clone();
                if sel.len() < 2 {
                    self.notify("Zum Verknüpfen mindestens zwei Clips auswählen");
                    return;
                }
                for id in sel {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.link = Some(l);
                    }
                }
                self.label("Verknüpfen");
            }
            Action::UnlinkClips => {
                for id in self.sel.clone() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.link = None;
                    }
                }
                self.label("Clips trennen");
            }
            Action::NewCompound => self.make_compound(),
            Action::NormalizeAudio => self.dialog = Some(Dialog::Normalize { target_db: -1.0 }),
            Action::RenameClip => {
                if let Some(id) = self.target_clips().first().cloned() {
                    let name = self.tl().clip(id).map(|c| c.name.clone()).unwrap_or_default();
                    self.dialog = Some(Dialog::Rename { what: RenameTarget::Clip(id), text: name });
                } else if let Some(id) = self.sel_media.iter().next().cloned() {
                    let name = self.project.media(id).map(|m| m.name.clone()).unwrap_or_default();
                    self.dialog = Some(Dialog::Rename { what: RenameTarget::Media(id), text: name });
                } else {
                    self.notify("Bitte einen Clip auswählen");
                }
            }
            Action::FlagClip => {
                let ids = self.target_clips();
                if ids.is_empty() {
                    for id in self.sel_media.clone() {
                        if let Some(m) = self.project.media_mut(id) {
                            m.flagged = !m.flagged;
                        }
                    }
                }
                for id in ids {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.flagged = !c.flagged;
                    }
                }
                self.label("Flagge");
            }
            Action::MatchFrame => {
                if let Some(id) = self.current_clip() {
                    let c = self.tl().clip(id).cloned().unwrap();
                    let ph = self.tl().playhead.clamp(c.start, c.end() - 1);
                    self.source.media = Some(c.media);
                    self.source.pos = c.source_time(ph, fps);
                    self.sel_media.clear();
                    self.sel_media.insert(c.media);
                    self.show_source = true;
                    self.notify("Quelle zeigt das passende Bild");
                } else {
                    self.notify("Kein Clip am Playhead");
                }
            }
            Action::ResetTransform => {
                for id in self.target_clips() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.transform = Transform::default();
                    }
                }
                self.label("Transformation zurücksetzen");
            }
            // ---------------- Markieren
            Action::MarkIn | Action::MarkOut => {
                if self.plays_source(ctx) {
                    let pos = self.source.pos;
                    if let Some(m) = self.source.media.and_then(|id| self.project.media_mut(id)) {
                        if a == Action::MarkIn {
                            m.mark_in = Some(pos);
                        } else {
                            m.mark_out = Some(pos);
                        }
                    }
                } else {
                    let ph = self.tl().playhead;
                    let tl = self.tlm();
                    if a == Action::MarkIn {
                        tl.mark_in = Some(ph);
                    } else {
                        tl.mark_out = Some(ph);
                    }
                }
                self.label(a.name());
            }
            Action::MarkClip => {
                if let Some(id) = self.current_clip() {
                    let c = self.tl().clip(id).cloned().unwrap();
                    let tl = self.tlm();
                    tl.mark_in = Some(c.start);
                    tl.mark_out = Some(c.end());
                    self.label("Bereich um den Clip");
                }
            }
            Action::ClearIn | Action::ClearOut | Action::ClearInOut => {
                if self.page == Page::Media {
                    if let Some(m) = self.source.media.and_then(|id| self.project.media_mut(id)) {
                        if a != Action::ClearOut {
                            m.mark_in = None;
                        }
                        if a != Action::ClearIn {
                            m.mark_out = None;
                        }
                    }
                } else {
                    let tl = self.tlm();
                    if a != Action::ClearOut {
                        tl.mark_in = None;
                    }
                    if a != Action::ClearIn {
                        tl.mark_out = None;
                    }
                }
                self.label(a.name());
            }
            Action::GoToIn => {
                if let Some(i) = self.tl().mark_in {
                    self.seek(i);
                }
            }
            Action::GoToOut => {
                if let Some(o) = self.tl().mark_out {
                    self.seek(o);
                }
            }
            Action::AddMarker => {
                let ph = self.tl().playhead;
                let n = self.tl().markers.len() + 1;
                if self.page == Page::Media {
                    let pos = self.source.pos;
                    if let Some(m) = self.source.media.and_then(|id| self.project.media_mut(id)) {
                        m.markers.push(Marker { frame: (pos * fps) as i64, name: format!("Marker {n}"), note: String::new(), color: ClipColor::Blue, duration: 0 });
                    }
                } else if let Some(id) = self.sel.iter().next().cloned().filter(|id| self.tl().clip(*id).is_some_and(|c| ph >= c.start && ph < c.end())) {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        let f = ph - c.start;
                        c.markers.push(Marker { frame: f, name: format!("Marker {n}"), note: String::new(), color: ClipColor::Green, duration: 0 });
                    }
                } else {
                    let tl = self.tlm();
                    tl.markers.retain(|m| m.frame != ph);
                    tl.markers.push(Marker { frame: ph, name: format!("Marker {n}"), note: String::new(), color: ClipColor::Blue, duration: 0 });
                    tl.markers.sort_by_key(|m| m.frame);
                }
                self.label("Marker hinzufügen");
            }
            Action::EditMarker => {
                let ph = self.tl().playhead;
                let m = self.tl().markers.iter().min_by_key(|m| (m.frame - ph).abs()).cloned();
                match m {
                    Some(m) => self.dialog = Some(Dialog::Marker { frame: m.frame, clip: None, name: m.name, note: m.note, color: m.color }),
                    None => self.notify("Keine Marker in der Timeline"),
                }
            }
            Action::DeleteMarker => {
                let ph = self.tl().playhead;
                let tl = self.tlm();
                let before = tl.markers.len();
                if let Some(m) = tl.markers.iter().min_by_key(|m| (m.frame - ph).abs()).map(|m| m.frame) {
                    tl.markers.retain(|x| x.frame != m);
                }
                if before != self.tl().markers.len() {
                    self.label("Marker löschen");
                } else {
                    self.notify("Kein Marker vorhanden");
                }
            }
            Action::NextMarker | Action::PrevMarker => {
                let ph = self.tl().playhead;
                let tl = self.tl();
                let mut frames: Vec<i64> = tl.markers.iter().map(|m| m.frame).collect();
                for c in tl.all_clips() {
                    frames.extend(c.markers.iter().map(|m| c.start + m.frame));
                }
                frames.sort();
                let t = if a == Action::NextMarker { frames.into_iter().find(|f| *f > ph) } else { frames.into_iter().rev().find(|f| *f < ph) };
                match t {
                    Some(f) => self.seek(f),
                    None => self.notify("Kein weiterer Marker"),
                }
            }
            // ---------------- Ansicht
            Action::CinemaViewer => self.cinema = !self.cinema,
            Action::ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            }
            Action::ToggleScopes => self.show_scopes_win = !self.show_scopes_win,
            Action::ToggleSafeArea => self.safe_area = !self.safe_area,
            Action::ToggleMediaPool => self.show_pool = !self.show_pool,
            Action::ToggleEffects => self.show_fx_lib = !self.show_fx_lib,
            Action::ToggleEditIndex => self.show_edit_index = !self.show_edit_index,
            Action::ToggleInspector => {
                if self.page == Page::Audio {
                    self.show_inspector_audio = !self.show_inspector_audio;
                } else {
                    self.show_inspector = !self.show_inspector;
                }
            }
            Action::ToggleMixer => {
                if self.page == Page::Audio {
                    self.show_mixer_audio = !self.show_mixer_audio;
                } else {
                    self.show_mixer = !self.show_mixer;
                }
            }
            Action::ToggleMetadata => self.show_metadata = !self.show_metadata,
            Action::ToggleSourceViewer => self.show_source = !self.show_source,
            Action::ToggleSplitView => {
                self.color.split = !self.color.split;
                self.notify(if self.color.split { "Vorher/Nachher-Ansicht an (links: vorher)" } else { "Vorher/Nachher-Ansicht aus" });
            }
            // ---------------- Wiedergabe
            Action::PlayPause => {
                let source = self.plays_source(ctx);
                self.toggle_play(source);
            }
            Action::Stop => self.stop(),
            Action::PlayForward => self.shuttle(1.0),
            Action::PlayReverse => self.shuttle(-1.0),
            Action::PrevFrame | Action::NextFrame | Action::PrevSecond | Action::NextSecond => {
                let d = match a {
                    Action::PrevFrame => -1,
                    Action::NextFrame => 1,
                    Action::PrevSecond => -(fps.round() as i64),
                    _ => fps.round() as i64,
                };
                if self.plays_source(ctx) {
                    let p = self.source.pos + d as f64 / fps;
                    self.seek_source(p);
                } else {
                    let f = self.tl().playhead + d;
                    self.seek(f);
                }
            }
            Action::PrevEdit | Action::NextEdit => {
                if self.page == Page::Color {
                    self.queue.push(if a == Action::PrevEdit { Action::PrevClip } else { Action::NextClip });
                    return;
                }
                let ph = self.tl().playhead;
                let pts = edit_ops::edit_points(self.tl());
                let t = if a == Action::NextEdit { pts.into_iter().find(|f| *f > ph) } else { pts.into_iter().rev().find(|f| *f < ph) };
                if let Some(f) = t {
                    self.seek(f);
                }
            }
            Action::GoStart => {
                if self.page == Page::Media {
                    self.seek_source(0.0);
                } else {
                    self.seek(0);
                }
            }
            Action::GoEnd => {
                if self.page == Page::Media {
                    let d = self.source.media.and_then(|id| self.project.media(id)).map(|m| m.duration).unwrap_or(0.0);
                    self.seek_source(d);
                } else {
                    let e = self.tl().end();
                    self.seek(e);
                }
            }
            Action::ToggleLoop => {
                self.looping = !self.looping;
                self.notify(if self.looping { "Endlosschleife an" } else { "Endlosschleife aus" });
            }
            Action::PlayInOut => {
                let tl = self.tl();
                let (i, o) = (tl.mark_in.unwrap_or(0), tl.mark_out.unwrap_or(tl.end()));
                self.stop();
                self.tlm().playhead = i;
                self.start_play(1.0, false);
                if let Some(p) = &mut self.play {
                    p.in_out = Some((i, o));
                }
            }
            Action::GoToTimecode => {
                let tc = fmt_tc(self.tl().playhead + self.tl().start_tc, fps);
                self.dialog = Some(Dialog::GoTo { text: tc });
            }
            Action::ResFull => self.play_res = 1,
            Action::ResHalf => self.play_res = 2,
            Action::ResQuarter => self.play_res = 4,
            // ---------------- Effekte
            Action::CompAddTransform => self.comp_add(CompNodeKind::Transform),
            Action::CompAddBlur => self.comp_add(CompNodeKind::Blur),
            Action::CompAddColor => self.comp_add(CompNodeKind::ColorCorrect),
            Action::CompAddBrightness => self.comp_add(CompNodeKind::Brightness),
            Action::CompAddGlow => self.comp_add(CompNodeKind::Glow),
            Action::CompAddText => self.comp_add(CompNodeKind::Text),
            Action::CompAddBackground => self.comp_add(CompNodeKind::Background),
            Action::CompAddMerge => self.comp_add(CompNodeKind::Merge),
            Action::CompAddEllipse => self.comp_add(CompNodeKind::Ellipse),
            Action::CompAddRect => self.comp_add(CompNodeKind::Rectangle),
            Action::CompAddMedia => self.comp_add(CompNodeKind::Media),
            Action::CompAddEffect => self.comp_add(CompNodeKind::Effect),
            Action::CompAddPlane3D => self.comp_add(CompNodeKind::Plane3D),
            Action::CompAddNoise => self.comp_add(CompNodeKind::Noise),
            Action::CompAddParticles => self.comp_add(CompNodeKind::Particles),
            Action::CompAddScene3D => self.comp_add(CompNodeKind::Scene3D),
            Action::CompDeleteNode => self.comp_delete_selected(),
            Action::CompReset => {
                if let Some(id) = self.current_clip() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.comp = CompGraph::default();
                    }
                    self.fx.selected = None;
                    self.label("Komposition zurücksetzen");
                }
            }
            // ---------------- Farbe
            Action::AddSerialNode | Action::AddNodeBefore | Action::AddParallelNode | Action::AddLayerNode => {
                let ni = self.color.node;
                let Some(g) = self.grade_mut() else {
                    self.notify(self.grade_missing());
                    return;
                };
                let n = g.nodes.len();
                let mut at = if a == Action::AddNodeBefore { ni.min(n) } else { (ni + 1).min(n) };
                if a == Action::AddSerialNode {
                    // behind the parallel nodes that belong to the current one
                    while at < n && g.nodes[at].x.mix != NodeMix::Serial {
                        at += 1;
                    }
                }
                let mut node = GradeNode::new("");
                node.x.mix = match a {
                    Action::AddParallelNode => NodeMix::Parallel,
                    Action::AddLayerNode => NodeMix::Layer,
                    _ => NodeMix::Serial,
                };
                if at == 0 {
                    node.x.mix = NodeMix::Serial;
                } else if a == Action::AddNodeBefore && at < n {
                    // takes over the connection of the node it is put in front of
                    node.x.mix = std::mem::take(&mut g.nodes[at].x.mix);
                }
                g.nodes.insert(at, node);
                for (i, nd) in g.nodes.iter_mut().enumerate() {
                    if nd.label.is_empty() || nd.label.chars().all(|ch| ch.is_ascii_digit()) {
                        nd.label = format!("{:02}", i + 1);
                    }
                }
                self.color.node = at;
                self.label("Node hinzufügen");
            }
            Action::DeleteGradeNode => {
                let ni = self.color.node;
                let Some(g) = self.grade_mut() else {
                    self.notify(self.grade_missing());
                    return;
                };
                if g.nodes.len() > 1 && ni < g.nodes.len() {
                    let old = g.nodes.remove(ni);
                    // the next parallel node takes the place of a deleted serial one
                    if old.x.mix == NodeMix::Serial {
                        if let Some(n) = g.nodes.get_mut(ni) {
                            n.x.mix = NodeMix::Serial;
                        }
                    }
                } else {
                    g.nodes = vec![GradeNode::new("01")];
                }
                self.color.node = ni.saturating_sub(1);
                self.label("Node löschen");
            }
            Action::ToggleGradeNode => {
                let ni = self.color.node;
                match self.grade_mut().and_then(|g| g.nodes.get_mut(ni)) {
                    Some(n) => n.enabled = !n.enabled,
                    None => {
                        self.notify(self.grade_missing());
                        return;
                    }
                }
                self.label("Node ein/aus");
            }
            Action::ResetGradeNode => {
                let ni = self.color.node;
                match self.grade_mut().and_then(|g| g.nodes.get_mut(ni)) {
                    Some(n) => {
                        let (label, mix) = (n.label.clone(), n.x.mix);
                        *n = GradeNode::new(&label);
                        n.x.mix = mix;
                    }
                    None => {
                        self.notify(self.grade_missing());
                        return;
                    }
                }
                self.label("Node zurücksetzen");
            }
            Action::OpenBackup | Action::ImportExchange | Action::ExportOtio | Action::ExportXml | Action::SpeechSubtitles | Action::AddAdjustment | Action::RampSlowMiddle | Action::RampFaster | Action::RampSlower | Action::RampRemove | Action::MasterStrip => self.run_new(a),
            Action::GradeKeyToggle => self.grade_key_toggle(),
            Action::GradeKeyPrev => self.grade_key_jump(false),
            Action::GradeKeyNext => self.grade_key_jump(true),
            Action::GradeKeysClear => self.grade_keys_clear(),
            Action::GroupNew => self.group_new(),
            Action::GroupLeave => self.group_assign(None),
            Action::ExportCube => self.export_cube(),
            Action::NextGradeTarget => {
                use crate::grade_ui::GradeTarget;
                let i = GradeTarget::ALL.iter().position(|t| *t == self.color.target).unwrap_or(0);
                self.page = Page::Color;
                self.set_grade_target(GradeTarget::ALL[(i + 1) % 4]);
            }
            Action::ResetGrade if self.page == Page::Color && self.color.target != crate::grade_ui::GradeTarget::Clip => {
                match self.grade_mut() {
                    Some(g) => *g = Grade::default(),
                    None => {
                        self.notify(self.grade_missing());
                        return;
                    }
                }
                self.color.node = 0;
                self.label("Grade verwerfen");
                self.notify(format!("Farbe zurückgesetzt: {}", self.color.target.name()));
            }
            Action::ResetGrade => {
                let ids: Vec<Id> = if self.sel.is_empty() { self.color_clip().into_iter().collect() } else { self.sel.iter().cloned().collect() };
                for id in ids {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.set_grade(Grade::default());
                    }
                }
                self.color.node = 0;
                self.label("Grade zurücksetzen");
            }
            Action::GrabStill => self.grab_still(),
            Action::ApplyPrevGrade => {
                let Some(id) = self.color_clip() else { return };
                let list: Vec<(Id, Grade)> = self.tl().video_clips_ordered().iter().map(|c| (c.id, c.grade.clone())).collect();
                if let Some(pos) = list.iter().position(|c| c.0 == id) {
                    if pos > 0 {
                        let g = list[pos - 1].1.clone();
                        if let Some(c) = self.tlm().clip_mut(id) {
                            c.set_grade(g);
                        }
                        self.label("Grade übernehmen");
                        self.notify("Grade vom vorherigen Clip übernommen");
                    } else {
                        self.notify("Kein vorheriger Clip");
                    }
                }
            }
            Action::CopyGrade => {
                self.grade_clipboard = self.grade_ref().cloned().or(self.grade_clipboard.take());
                self.notify(if self.grade_ref().is_some() { "Grade kopiert" } else { self.grade_missing() });
            }
            Action::PasteGrade => {
                let Some(g) = self.grade_clipboard.clone() else {
                    self.notify("Kein Grade kopiert");
                    return;
                };
                if self.page == Page::Color && self.color.target != crate::grade_ui::GradeTarget::Clip {
                    match self.grade_mut() {
                        Some(x) => *x = g,
                        None => {
                            self.notify(self.grade_missing());
                            return;
                        }
                    }
                    self.color.node = 0;
                    self.label("Grade einfügen");
                    self.notify(format!("Grade eingefügt: {}", self.color.target.name()));
                    return;
                }
                let ids: Vec<Id> = if self.sel.is_empty() { self.color_clip().into_iter().collect() } else { self.sel.iter().cloned().collect() };
                for id in ids {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.set_grade(g.clone());
                    }
                }
                self.label("Grade einfügen");
            }
            Action::BypassGrades => {
                let any = self.tl().all_clips().any(|c| c.grade.bypass);
                let tl = self.tlm();
                for t in tl.video.iter_mut() {
                    for c in t.clips.iter_mut() {
                        c.grade.bypass = !any;
                    }
                }
                self.notify(if any { "Grades wieder aktiv" } else { "Alle Grades umgangen" });
                self.label("Grades umgehen");
            }
            Action::PrevClip | Action::NextClip => {
                let ph = self.tl().playhead;
                let clips: Vec<(Id, i64)> = self.tl().video_clips_ordered().iter().map(|c| (c.id, c.start)).collect();
                let cur = self.color_clip();
                let idx = cur.and_then(|c| clips.iter().position(|x| x.0 == c));
                let t = match (a, idx) {
                    (Action::NextClip, Some(i)) => clips.get(i + 1),
                    (Action::PrevClip, Some(i)) if i > 0 => clips.get(i - 1),
                    (Action::NextClip, None) => clips.iter().find(|c| c.1 > ph),
                    (Action::PrevClip, None) => clips.iter().rev().find(|c| c.1 < ph),
                    _ => None,
                };
                if let Some((id, s)) = t.cloned() {
                    self.sel.clear();
                    self.sel.insert(id);
                    self.seek(s);
                    self.color.node = 0;
                }
            }
            Action::ApplyLut => {
                if let Some(f) = crate::dlg::file().add_filter("3D-LUT", &["cube"]).pick_file() {
                    let p = f.to_string_lossy().to_string();
                    match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| crate::color::Lut3d::parse(&t)) {
                        Ok(_) => {
                            crate::color::lut_cache().lock().unwrap().remove(&p);
                            self.set_lut(Some(p));
                        }
                        Err(e) => self.notify(format!("LUT nicht lesbar: {e}")),
                    }
                }
            }
            Action::RemoveLut => self.set_lut(None),
            Action::ToggleMatte => {
                if self.color.target != crate::grade_ui::GradeTarget::Clip {
                    self.notify("Die Maske lässt sich nur beim Bearbeiten eines Clips zeigen (oben „Bearbeiten: Clip“)");
                    return;
                }
                let ni = self.color.node;
                let Some(n) = self.grade_mut().and_then(|g| g.nodes.get_mut(ni)) else {
                    self.notify(self.grade_missing());
                    return;
                };
                n.qualifier.show_matte = !n.qualifier.show_matte;
                let (on, q) = (n.qualifier.show_matte, n.qualifier.enabled || n.x.ai.enabled);
                self.notify(match (on, q) {
                    (true, false) => "Matte wird gezeigt, sobald der Qualifier oder eine KI-Maske aktiv ist",
                    (true, true) => "Maske in Schwarzweiß an",
                    _ => "Maske in Schwarzweiß aus",
                });
            }
            // ---------------- Ton
            Action::ToggleRecord => self.toggle_record(),
            Action::MuteSelected => {
                for id in self.target_clips() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.volume_db = if c.volume_db <= -95.0 { 0.0 } else { -100.0 };
                    }
                }
                self.label("Clip stumm");
            }
            Action::ResetMixer => {
                let tl = self.tlm();
                for t in tl.audio.iter_mut() {
                    t.volume_db = 0.0;
                    t.pan = 0.0;
                    t.mute = false;
                    t.solo = false;
                    t.eq = Eq3::default();
                    t.dynamics = Dynamics::default();
                }
                tl.master_db = 0.0;
                self.label("Mischpult zurücksetzen");
            }
            Action::AudioFadeIn | Action::AudioFadeOut => {
                let f = fps.round() as i64;
                for id in self.target_clips() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        if a == Action::AudioFadeIn {
                            c.fade_in = f.min(c.duration);
                        } else {
                            c.fade_out = f.min(c.duration);
                        }
                    }
                }
                self.label(a.name());
            }
            // ---------------- Arbeitsbereich
            Action::PageMedia => self.page = Page::Media,
            Action::PageCut => self.page = Page::Cut,
            Action::PageEdit => self.page = Page::Edit,
            Action::PageFx => self.page = Page::Fx,
            Action::PageColor => self.page = Page::Color,
            Action::PageAudio => self.page = Page::Audio,
            Action::PageDeliver => self.page = Page::Deliver,
            Action::ResetLayout => {
                self.show_pool = true;
                self.show_fx_lib = false;
                self.show_edit_index = false;
                self.show_inspector = true;
                self.show_inspector_audio = false;
                self.show_mixer = false;
                self.show_mixer_audio = true;
                self.show_metadata = false;
                self.show_source = true;
                self.views.clear();
                self.splits.clear();
                ctx.memory_mut(|m| *m = Default::default());
                self.notify("Oberfläche zurückgesetzt");
            }
            Action::ShowConsole => self.dialog = Some(Dialog::Console),
            Action::Manual => self.dialog = Some(Dialog::Manual { section: 0 }),
            Action::ShortcutList => self.dialog = Some(Dialog::Keyboard { search: String::new(), capturing: None }),
            Action::About => self.dialog = Some(Dialog::About),
            other => self.run_more(ctx, other),
        }
    }

    /// whether the source viewer should receive transport keys (pointer over it)
    pub fn source_focus(&self, ctx: &Context) -> bool {
        ctx.memory(|m| m.data.get_temp::<bool>(egui::Id::new("source_hover")).unwrap_or(false) || m.data.get_temp::<bool>(egui::Id::new("source_force")).unwrap_or(false))
            || (self.x.single_viewer && self.x.viewer_source)
    }

    pub fn target_clips(&self) -> Vec<Id> {
        if !self.sel.is_empty() {
            let mut v: Vec<Id> = self.sel.iter().cloned().collect();
            v.sort();
            return v;
        }
        self.current_clip().into_iter().collect()
    }

    /// assign real ids to temporary split ids (from paste)
    fn fix_temp_ids(&mut self) {
        let mut todo = vec![];
        for (k, t) in [(TrackKind::Video, &self.project.timeline().unwrap().video), (TrackKind::Audio, &self.project.timeline().unwrap().audio)] {
            for (ti, tr) in t.iter().enumerate() {
                for (ci, c) in tr.clips.iter().enumerate() {
                    if c.id > u64::MAX / 2 {
                        todo.push((k, ti, ci));
                    }
                }
            }
        }
        for (k, ti, ci) in todo {
            let id = self.project.id();
            self.tlm().tracks_mut(k)[ti].clips[ci].id = id;
        }
    }

    pub fn delete_selected_media(&mut self) {
        let sel = self.sel_media.clone();
        if sel.is_empty() {
            return;
        }
        let used: HashSet<Id> = self.project.timelines.iter().flat_map(|t| t.all_clips().map(|c| c.media)).collect();
        let in_use = sel.iter().filter(|id| used.contains(id)).count();
        self.project.media.retain(|m| !sel.contains(&m.id));
        for t in self.project.timelines.iter_mut() {
            for tr in t.video.iter_mut().chain(t.audio.iter_mut()) {
                tr.clips.retain(|c| !sel.contains(&c.media));
            }
        }
        if self.source.media.is_some_and(|m| sel.contains(&m)) {
            self.source.media = None;
        }
        self.sel_media.clear();
        self.label("Clips aus Media Pool entfernen");
        if in_use > 0 {
            self.notify(format!("{in_use} verwendete(r) Clip(s) wurden auch aus Timelines entfernt"));
        }
    }

    pub fn comp_add(&mut self, kind: CompNodeKind) {
        let Some(id) = self.current_clip() else {
            self.notify("Kein Clip am Playhead – Komposition braucht einen Clip");
            return;
        };
        let sel = self.fx.selected;
        let mut new_sel = None;
        if let Some(c) = self.tlm().clip_mut(id) {
            let g = &mut c.comp;
            g.next_id += 1;
            let nid = g.next_id;
            // insert after selected node (or before MediaOut)
            let out_id = g.nodes.iter().find(|n| n.kind == CompNodeKind::MediaOut).map(|n| n.id);
            let after = sel.filter(|s| Some(*s) != out_id).or_else(|| out_id.and_then(|o| g.node(o).and_then(|n| n.inputs.first().cloned().flatten())));
            let (x, y) = after.and_then(|a| g.node(a)).map(|n| (n.x + 110.0, n.y)).unwrap_or((200.0, 120.0));
            let mut n = CompNode::new(nid, kind, x, y);
            if kind.inputs() > 0 {
                if let Some(a) = after {
                    n.inputs[0] = Some(a);
                    // whoever used `after` now uses the new node
                    for other in g.nodes.iter_mut() {
                        for inp in other.inputs.iter_mut() {
                            if *inp == Some(a) && other.kind != CompNodeKind::Merge {
                                *inp = Some(nid);
                            }
                        }
                    }
                }
            } else if let Some(a) = after {
                // generator: merge it over the current stream
                g.next_id += 1;
                let mid = g.next_id;
                let mut m = CompNode::new(mid, CompNodeKind::Merge, x + 110.0, y);
                m.inputs[0] = Some(a);
                m.inputs[1] = Some(nid);
                n.y += 90.0;
                for other in g.nodes.iter_mut() {
                    for inp in other.inputs.iter_mut() {
                        if *inp == Some(a) {
                            *inp = Some(mid);
                        }
                    }
                }
                g.nodes.push(m);
            }
            // move the output node right
            let maxx = g.nodes.iter().filter(|n| n.kind != CompNodeKind::MediaOut).map(|n| n.x).fold(0.0, f32::max);
            for o in g.nodes.iter_mut() {
                if o.kind == CompNodeKind::MediaOut && o.x < maxx + 110.0 {
                    o.x = maxx + 130.0;
                }
            }
            g.nodes.push(n);
            new_sel = Some(nid);
        }
        self.fx.selected = new_sel;
        self.label(&format!("Knoten {}", kind.name()));
    }

    pub fn comp_delete_selected(&mut self) {
        let Some(id) = self.current_clip() else { return };
        let Some(sel) = self.fx.selected else {
            self.notify("Kein Knoten ausgewählt");
            return;
        };
        if let Some(c) = self.tlm().clip_mut(id) {
            let g = &mut c.comp;
            let Some(n) = g.node(sel).cloned() else { return };
            if matches!(n.kind, CompNodeKind::MediaIn | CompNodeKind::MediaOut) {
                return;
            }
            let upstream = n.inputs.first().cloned().flatten();
            g.nodes.retain(|x| x.id != sel);
            for o in g.nodes.iter_mut() {
                for inp in o.inputs.iter_mut() {
                    if *inp == Some(sel) {
                        *inp = upstream;
                    }
                }
            }
        }
        self.fx.selected = None;
        self.label("Knoten löschen");
    }

    pub fn grab_still(&mut self) {
        let Some(id) = self.color_clip() else {
            self.notify("Kein Clip am Playhead");
            return;
        };
        let grade = self.tl().clip(id).map(|c| c.grade.clone()).unwrap_or_default();
        let (tw, th) = (160u32, 90u32);
        let thumb = match &self.last_img {
            Some(img) => {
                let s = img.resized(tw as usize, th as usize);
                s.px.iter().flat_map(|p| [(p[0].clamp(0.0, 1.0) * 255.0) as u8, (p[1].clamp(0.0, 1.0) * 255.0) as u8, (p[2].clamp(0.0, 1.0) * 255.0) as u8]).collect()
            }
            None => vec![40; (tw * th * 3) as usize],
        };
        let sid = self.project.id();
        let n = self.project.stills.len() + 1;
        self.project.stills.push(Still { id: sid, name: format!("1.{n}.1"), grade, thumb_rgb: thumb, tw, th });
        self.label("Standbild aufnehmen");
        self.notify("Standbild in der Galerie gespeichert");
    }

    pub fn make_compound(&mut self) {
        let sel = self.sel.clone();
        if sel.is_empty() {
            self.notify("Bitte Clips auswählen");
            return;
        }
        let tl = self.tl().clone();
        let min = tl.all_clips().filter(|c| sel.contains(&c.id)).map(|c| c.start).min().unwrap_or(0);
        let max = tl.all_clips().filter(|c| sel.contains(&c.id)).map(|c| c.end()).max().unwrap_or(0);
        let nid = self.project.id();
        let mut sub = tl.clone();
        sub.id = nid;
        sub.name = format!("Zusammengesetzter Clip {}", self.project.timelines.len());
        sub.markers.clear();
        sub.mark_in = None;
        sub.mark_out = None;
        for t in sub.video.iter_mut().chain(sub.audio.iter_mut()) {
            t.clips.retain(|c| sel.contains(&c.id));
            for c in t.clips.iter_mut() {
                c.start -= min;
            }
        }
        let has_video = sub.video.iter().any(|t| !t.clips.is_empty());
        let has_audio = sub.audio.iter().any(|t| !t.clips.is_empty());
        // the mix settings of the outer timeline stay outside
        sub.master_db = 0.0;
        sub.ext = Default::default();
        sub.subtitles.clear();
        sub.blanking = 0.0;
        for t in sub.audio.iter_mut() {
            *t = Track { clips: std::mem::take(&mut t.clips), ..Track::new(t.id, TrackKind::Audio, 0) };
        }
        let mid = self.project.id();
        let fps = self.fps();
        let name = sub.name.clone();
        self.project.timelines.push(sub);
        self.project.media.push(MediaItem {
            id: mid,
            name: name.clone(),
            path: String::new(),
            kind: MediaKind::Compound,
            bin: self.current_bin,
            duration: (max - min) as f64 / fps,
            fps,
            width: self.project.settings.width,
            height: self.project.settings.height,
            has_video,
            has_audio,
            audio_channels: if has_audio { 2 } else { 0 },
            sample_rate: if has_audio { 48000 } else { 0 },
            codec: "Zusammengesetzt".into(),
            audio_codec: String::new(),
            file_size: 0,
            color: ClipColor::Olive,
            generator: None,
            title: None,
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
            compound_timeline: Some(nid),
            multicam: false,
            proxy: None,
        });
        // the clips move inside; picture and sound of the compound take their place (linked)
        let low = |ts: &[Track]| ts.iter().position(|t| t.clips.iter().any(|c| sel.contains(&c.id))).unwrap_or(0);
        let (lv, la) = (low(&tl.video), low(&tl.audio));
        let ids: HashSet<Id> = tl.all_clips().filter(|c| sel.contains(&c.id)).map(|c| c.id).collect();
        edit_ops::delete_clips(self.tlm(), &ids, false);
        let m = self.project.media(mid).cloned().unwrap();
        let link = if has_video && has_audio { Some(self.project.id()) } else { None };
        let mut made = vec![];
        for (on, video) in [(has_video, true), (has_audio, false)] {
            if !on {
                continue;
            }
            let mut c = edit_ops::new_clip(&mut self.project, &m, min, max - min, 0.0);
            c.link = link;
            made.push(c.id);
            let tl = self.tlm();
            if video {
                tl.video[lv].clips.push(c);
            } else {
                tl.audio[la].clips.push(c);
            }
        }
        self.tlm().sort_clips();
        self.sel.clear();
        self.sel.extend(made);
        self.label("Zusammengesetzter Clip");
        self.notify(format!("„{name}“ erstellt"));
    }

    pub fn toggle_record(&mut self) {
        if let Some((rec, start, track)) = self.recorder.take() {
            self.stop();
            let samples = rec.finish();
            if samples.len() < 200 {
                self.notify("Aufnahme war zu kurz");
                return;
            }
            let dir = data_dir().join("Aufnahmen");
            let _ = std::fs::create_dir_all(&dir);
            let n = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0) + 1;
            let path = dir.join(format!("Aufnahme_{n:03}.wav"));
            if let Err(e) = crate::media::write_wav(&path.to_string_lossy(), &samples, crate::media::SR) {
                self.notify(format!("Aufnahme konnte nicht gespeichert werden: {e}"));
                return;
            }
            let secs = samples.len() as f64 / 2.0 / crate::media::SR as f64;
            let id = self.project.id();
            let bin = self.current_bin;
            let mut m = crate::media::probe(&path.to_string_lossy()).unwrap_or_else(|_| {
                let mut m = MediaItem::blank(&path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), MediaKind::Audio);
                m.path = path.to_string_lossy().to_string();
                m.duration = secs;
                m
            });
            m.id = id;
            m.bin = bin;
            m.color = ClipColor::Pink;
            self.audio_cache.insert(id, crate::media::make_audio_buf(samples));
            self.project.media.push(m.clone());
            let fps = self.fps();
            let dur = (secs * fps).round() as i64;
            let c = edit_ops::new_clip(&mut self.project, &m, start, dur, 0.0);
            let none = HashSet::new();
            let mut next = self.project.next_id;
            let mut ids = || {
                next += 1;
                next
            };
            let tl = self.project.timeline_mut().unwrap();
            let ti = track.min(tl.audio.len().saturating_sub(1));
            if let Some(t) = tl.audio.get_mut(ti) {
                edit_ops::clear_range(t, start, start + dur, fps, &mut ids, &none);
                t.clips.push(c);
                t.clips.sort_by_key(|c| c.start);
            }
            self.project.next_id = next;
            self.label("Aufnahme");
            self.notify(format!("Aufnahme gespeichert ({:.1} s)", secs));
        } else {
            let track = self.tl().audio.iter().position(|t| t.armed).unwrap_or(self.target_a);
            match crate::audio::Recorder::start(&self.prefs.x.input_device.clone()) {
                Ok(r) => {
                    let ph = self.tl().playhead;
                    self.recorder = Some((r, ph, track));
                    self.start_play(1.0, false);
                    self.notify(format!("Aufnahme auf Audio {} läuft – erneut drücken zum Stoppen", track + 1));
                }
                Err(e) => self.notify(format!("Aufnahme nicht möglich: {e}")),
            }
        }
    }

    pub fn start_scene_detect(&mut self) {
        let Some(id) = self.current_clip() else {
            self.notify("Bitte einen Videoclip auswählen");
            return;
        };
        let Some(c) = self.tl().clip(id).cloned() else { return };
        let Some(m) = self.project.media(c.media).cloned() else { return };
        if m.kind != MediaKind::Video {
            self.notify("Szenenerkennung funktioniert nur mit Videodateien");
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let fps = self.fps();
        let a = c.source_in;
        let b = c.source_in + c.source_len(fps);
        let thr = if self.prefs.x.scene_threshold > 0.0 { self.prefs.x.scene_threshold } else { 0.35 };
        self.busy = Some(("Szenenschnitte werden gesucht …".into(), std::time::Instant::now()));
        std::thread::spawn(move || {
            let i = crate::media::Input::picture(&m, 180, a, b);
            let out = crate::media::ffmpeg_cmd("ffmpeg")
                .args(["-v", "info", "-nostdin"])
                .args(&i.args)
                .args(["-an", "-vf", &format!("scale=320:-2,select='gt(scene,{thr:.2})',showinfo"), "-f", "null", "-"])
                .stdin(i.stdin())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .and_then(|mut c| {
                    i.send(&mut c);
                    c.wait_with_output()
                });
            match out {
                Ok(o) => {
                    let s = String::from_utf8_lossy(&o.stderr);
                    let mut times = vec![];
                    for l in s.lines() {
                        if let Some(i) = l.find("pts_time:") {
                            let rest = &l[i + 9..];
                            let v: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                            if let Ok(t) = v.parse::<f64>() {
                                times.push(t);
                            }
                        }
                    }
                    let _ = tx.send(Ok((id, times)));
                }
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                }
            }
        });
        self.scene_job = Some(rx);
    }

    pub fn poll_scenes(&mut self) {
        let Some(rx) = &self.scene_job else { return };
        let Ok(r) = rx.try_recv() else { return };
        self.scene_job = None;
        self.busy = None;
        match r {
            Ok((id, times)) => {
                let fps = self.fps();
                let Some(c) = self.tl().clip(id).cloned() else { return };
                let mut n = 0;
                for t in times {
                    let f = c.start + (t * fps / c.speed).round() as i64;
                    let mut next = self.project.next_id;
                    let mut ids = || {
                        next += 1;
                        next
                    };
                    let mut only = HashSet::new();
                    // split every clip of this link group at f
                    let tl = self.project.timeline().unwrap();
                    for x in tl.all_clips() {
                        if x.id == id || (c.link.is_some() && x.link == c.link) || (x.start < f && x.end() > f && x.media == c.media) {
                            only.insert(x.id);
                        }
                    }
                    n += edit_ops::split_at(self.project.timeline_mut().unwrap(), f, fps, &mut ids, Some(&only));
                    self.project.next_id = next;
                }
                if n > 0 {
                    self.label("Szenenschnitte");
                }
                self.notify(format!("Szenenerkennung: {n} Schnitt(e) gesetzt"));
            }
            Err(e) => self.notify(format!("Szenenerkennung fehlgeschlagen: {e}")),
        }
    }

    pub fn poll_jobs(&mut self) {
        let mut finished = vec![];
        for (i, j) in self.jobs.iter().enumerate() {
            let p = j.progress.lock().unwrap();
            if let Some(job) = self.project.jobs.iter().find(|x| x.id == j.job_id) {
                let _ = job;
            }
            if p.done {
                finished.push((i, p.clone()));
            }
        }
        // update progress in project jobs (not counted as edits)
        for j in &self.jobs {
            let p = j.progress.lock().unwrap().clone();
            if let Some(job) = self.project.jobs.iter_mut().find(|x| x.id == j.job_id) {
                job.progress = p.frac;
                job.status = JobStatus::Rendering;
                job.message = p.stage.clone();
            }
        }
        for (i, p) in finished.into_iter().rev() {
            let j = self.jobs.remove(i);
            if let Some(job) = self.project.jobs.iter_mut().find(|x| x.id == j.job_id) {
                job.output = p.output.clone();
                match &p.error {
                    Some(e) if e == "Abgebrochen" => {
                        job.status = JobStatus::Cancelled;
                        job.message = "Abgebrochen".into();
                    }
                    Some(e) => {
                        job.status = JobStatus::Failed;
                        job.message = e.clone();
                    }
                    None => {
                        job.status = JobStatus::Done;
                        job.progress = 1.0;
                        let secs = p.started.map(|s| s.elapsed().as_secs_f32()).unwrap_or(0.0);
                        job.message = format!("Fertig in {:.0} s", secs);
                    }
                }
            }
            match p.error {
                Some(e) => self.notify(format!("Rendern: {e}")),
                None => {
                    self.notify(format!("Rendern abgeschlossen: {}", p.output));
                    if self.project.jobs.iter().any(|j| j.id == j.id && j.settings.open_folder_after) {
                        if let Some(dir) = std::path::Path::new(&p.output).parent() {
                            let _ = !crate::dlg::headless() && std::process::Command::new("explorer").arg(dir).spawn().is_ok();
                        }
                    }
                }
            }
            if self.render_all {
                self.start_next_job();
            }
        }
        // keep job state edits out of undo
        if !self.jobs.is_empty() {
            self.undo_base.jobs = self.project.jobs.clone();
            self.undo_hash = project_hash(&self.project);
        }
    }

    pub fn start_next_job(&mut self) {
        if !self.jobs.is_empty() {
            return;
        }
        if let Some(job) = self.project.jobs.iter().find(|j| j.status == JobStatus::Queued).cloned() {
            if !crate::ffmpeg_get::works() {
                self.notify("Zum Ausgeben fehlt noch FFmpeg – der Auftrag bleibt in der Warteschlange");
                self.x.service.show_ffmpeg = true;
                self.render_all = false;
                return;
            }
            let rj = crate::export::start_job(self.project.clone(), job, self.audio_cache.clone());
            self.jobs.push(rj);
        } else {
            self.render_all = false;
        }
    }
}
