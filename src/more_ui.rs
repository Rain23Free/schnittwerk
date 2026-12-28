//! Channel strips, exchange files, backups, speech subtitles, adjustment clips, speed ramps.
use crate::actions::Action;
use crate::app::*;
use crate::edit_ops::EditMode;
use crate::extras::{BgResult, BgTask};
use crate::model::*;
use crate::widgets::*;
use egui::{Color32, Context, RichText, Ui};
use std::path::{Path, PathBuf};

const KEEP_BACKUPS: usize = 30;

pub fn safe_name(n: &str) -> String {
    let s: String = n.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { '_' } else { c }).collect();
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() { "Unbenannt".into() } else { s }
}
pub fn backup_dir(project: &Path) -> PathBuf {
    let stem = project.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    // two projects of the same name in different folders keep separate backups
    let h = crate::extras::ext_hash(project.to_string_lossy().to_lowercase().as_bytes(), 0) as u32;
    data_dir().join("Sicherungen").join(format!("{} {h:08x}", safe_name(&stem)))
}
/// Writes a file so that a crash or a full disk never leaves half a project behind. The previous
/// state goes into `backups` (the newest ones are kept).
pub fn write_project(path: &Path, text: &str, backups: Option<&Path>) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    if let (Some(dir), true) = (backups, path.exists()) {
        // a missing backup must not stop saving
        let _ = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(dir)?;
            let stamp: String = now_string().chars().map(|c| if c == ':' { '-' } else { c }).collect();
            let mut to = dir.join(format!("{}.swproj", safe_name(&stamp)));
            let mut n = 2;
            while to.exists() {
                to = dir.join(format!("{} ({n}).swproj", safe_name(&stamp)));
                n += 1;
            }
            std::fs::copy(path, to)?;
            let mut v: Vec<_> = std::fs::read_dir(dir)?.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "swproj")).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
            v.sort();
            for (_, p) in v.iter().take(v.len().saturating_sub(KEEP_BACKUPS)) {
                std::fs::remove_file(p)?;
            }
            Ok(())
        })();
    }
    let tmp = path.with_extension("swproj-neu");
    let r = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

impl App {
    // ------------------------------------------------------------ backups
    pub fn open_backup(&mut self) {
        let Some(cur) = self.project_path.clone() else {
            self.notify("Das Projekt wurde noch nie gespeichert – es gibt keine früheren Stände");
            return;
        };
        let dir = backup_dir(&cur);
        if !dir.is_dir() {
            self.notify("Noch keine früheren Stände vorhanden – sie entstehen ab dem zweiten Speichern");
            return;
        }
        let Some(f) = crate::dlg::file().set_title("Früheren Stand öffnen").set_directory(&dir).add_filter("Schnittwerk-Projekt", &["swproj"]).pick_file() else {
            self.notify("Abgebrochen");
            return;
        };
        self.load_backup(&f, cur);
    }
    pub fn load_backup(&mut self, f: &Path, cur: PathBuf) {
        match std::fs::read_to_string(f).map_err(|e| e.to_string()).and_then(|s| serde_json::from_str::<Project>(&s).map_err(|e| e.to_string())) {
            Ok(p) => {
                // the present state becomes a backup itself
                if self.dirty {
                    self.save_project();
                }
                self.stop();
                self.color.snaps.clear();
                self.project = p;
                self.after_project_switch();
                self.project_path = Some(cur);
                self.dirty = true;
                self.notify("Früherer Stand geöffnet – erst beim Speichern ersetzt er das Projekt");
            }
            Err(e) => self.notify(format!("Stand konnte nicht geöffnet werden: {e}")),
        }
    }

    // ------------------------------------------------------------ exchange
    pub fn export_exchange(&mut self, otio: bool) {
        let name = safe_name(&self.tl().name);
        let (n, ext) = if otio { ("OpenTimelineIO", "otio") } else { ("Final Cut Pro 7 XML", "xml") };
        let Some(p) = crate::dlg::file().add_filter(n, &[ext]).set_file_name(format!("{name}.{ext}")).save_file() else {
            self.notify("Export abgebrochen");
            return;
        };
        let s = if otio { crate::interchange::to_otio(&self.project, self.tl()) } else { crate::interchange::to_fcp7(&self.project, self.tl()) };
        match std::fs::write(&p, s) {
            Ok(_) => self.notify(format!("Timeline gespeichert: {} (Schnitt, Tempo, Blenden, Marker – Farbe und Effekte bleiben im Projekt)", p.display())),
            Err(e) => self.notify(format!("Export fehlgeschlagen: {e}")),
        }
    }
    pub fn import_exchange(&mut self) {
        let Some(f) = crate::dlg::file().add_filter("Timeline", &["otio", "xml"]).pick_file() else {
            self.notify("Import abgebrochen");
            return;
        };
        self.import_exchange_file(&f);
    }
    pub fn import_exchange_file(&mut self, f: &Path) {
        if self.x.task.is_some() {
            self.notify("Es läuft bereits ein Hintergrundvorgang – bitte warten oder abbrechen");
            return;
        }
        let text = match std::fs::read(f) {
            Ok(b) => String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string(),
            Err(e) => {
                self.notify(format!("Datei nicht lesbar: {e}"));
                return;
            }
        };
        let r = if f.extension().is_some_and(|e| e.eq_ignore_ascii_case("otio")) { crate::interchange::from_otio(&text) } else { crate::interchange::from_fcp7(&text) };
        let imp = match r {
            Ok(i) if i.clips.is_empty() => {
                self.notify("In der Datei sind keine Clips");
                return;
            }
            Ok(i) => i,
            Err(e) => {
                self.notify(format!("Timeline nicht lesbar: {e}"));
                return;
            }
        };
        let mut need: Vec<String> = imp.clips.iter().filter(|c| !c.path.is_empty() && crate::interchange::find_media(&self.project, c).is_none()).map(|c| c.path.clone()).collect();
        need.sort();
        need.dedup();
        // reading the files can take a while
        self.x.task = Some(BgTask::spawn("Timeline importieren", self.page, move |set, cancelled| {
            let mut v = vec![];
            for (i, p) in need.iter().enumerate() {
                if cancelled() {
                    return BgResult::Failed("abgebrochen".into());
                }
                set(i as f32 / need.len() as f32, &format!("{} von {}: {p}", i + 1, need.len()));
                if Path::new(p).exists() {
                    if let Ok(m) = crate::media::probe(p) {
                        v.push(m);
                    }
                }
            }
            BgResult::Exchange(imp, v)
        }));
    }
    pub fn finish_exchange(&mut self, imp: crate::interchange::Import, files: Vec<MediaItem>) {
        let (id, n, missing) = crate::interchange::build(&mut self.project, &imp, files);
        self.project.current_timeline = id;
        self.sel.clear();
        self.label("Timeline importieren");
        let list = missing.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        self.notify(if missing.is_empty() {
            format!("„{}“ importiert: {n} Clip(s)", self.tl().name)
        } else {
            format!("„{}“ importiert: {n} Clip(s), {} Datei(en) fehlen: {list}{}", self.tl().name, missing.len(), if missing.len() > 3 { " …" } else { "" })
        });
    }

    // ------------------------------------------------------------ subtitles from speech
    pub fn speech_dialog(&mut self, ui: &mut Ui) -> bool {
        let mut keep = true;
        ui.set_width(460.0);
        ui.label("Schnittwerk hört den Ton der Timeline ab und schreibt die Untertitel selbst. Alles geschieht auf diesem Rechner.");
        ui.add_space(4.0);
        egui::Grid::new("speech").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("Sprachmodell");
            ui.horizontal(|ui| {
                let m = &self.prefs.x.speech_model;
                let n = Path::new(m).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "– noch keines gewählt –".into());
                ui.label(n).on_hover_text(m);
                if ui.button("Wählen …").clicked() {
                    if let Some(f) = crate::dlg::file().set_title("Whisper-Modell wählen").add_filter("Whisper-Modell (ggml)", &["bin"]).pick_file() {
                        self.prefs.x.speech_model = f.to_string_lossy().to_string();
                        self.save_prefs();
                    }
                }
            });
            ui.end_row();
            ui.label("Sprache");
            let cur = crate::speech::LANGS.iter().find(|l| l.0 == self.prefs.x.speech_lang).unwrap_or(&crate::speech::LANGS[0]);
            egui::ComboBox::from_id_salt("speechlang").selected_text(cur.1).show_ui(ui, |ui| {
                for (k, n) in crate::speech::LANGS {
                    if ui.selectable_label(cur.0 == k, n).clicked() {
                        self.prefs.x.speech_lang = k.into();
                        self.save_prefs();
                    }
                }
            });
            ui.end_row();
        });
        ui.label(RichText::new("Gebraucht wird einmalig eine Modelldatei im ggml-Format, zum Beispiel „ggml-large-v3-turbo.bin“ aus dem Projekt whisper.cpp. Größere Modelle verstehen mehr und brauchen länger.").size(11.0).color(TXT_DIM));
        let n = self.tl().subtitles.len();
        if n > 0 {
            ui.label(RichText::new(format!("Die {n} vorhandenen Untertitel dieser Timeline werden ersetzt (mit „Rückgängig“ wiederherstellbar).")).size(11.0).color(ACCENT));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let ok = !self.prefs.x.speech_model.is_empty();
            if ui.add_enabled(ok, egui::Button::new(RichText::new("Untertitel erzeugen").strong())).on_disabled_hover_text("Bitte zuerst eine Modelldatei wählen").clicked() {
                keep = false;
                self.start_speech();
            }
            if ui.button("Abbrechen").clicked() {
                keep = false;
            }
        });
        keep
    }
    fn start_speech(&mut self) {
        if self.x.task.is_some() {
            self.notify("Es läuft bereits ein Hintergrundvorgang – bitte warten oder abbrechen");
            return;
        }
        let (p, tl, cache) = (self.project.clone(), self.tl().clone(), self.audio_cache.clone());
        let model = self.prefs.x.speech_model.clone();
        let lang = if self.prefs.x.speech_lang.is_empty() { "auto".to_string() } else { self.prefs.x.speech_lang.clone() };
        self.x.task = Some(BgTask::spawn("Untertitel aus Sprache", self.page, move |set, cancelled| match crate::speech::run(&p, &tl, &cache, &model, &lang, set, cancelled) {
            Ok(v) if v.is_empty() => BgResult::Failed("Es wurde keine Sprache erkannt".into()),
            Ok(v) => BgResult::Subtitles(tl.id, v),
            Err(e) => BgResult::Failed(e),
        }));
    }
    pub fn finish_speech(&mut self, tid: Id, v: Vec<(f64, f64, String)>) {
        let fps = self.fps();
        let n = v.len();
        let mut subs = vec![];
        for (a, b, text) in v {
            let start = (a * fps).round() as i64;
            subs.push(Subtitle { id: self.project.id(), start, end: ((b * fps).round() as i64).max(start + 1), text });
        }
        if let Some(t) = self.project.timelines.iter_mut().find(|t| t.id == tid) {
            t.subtitles = subs;
            t.sub_style.show = true;
        }
        self.show_subtitles = true;
        self.label("Untertitel aus Sprache");
        self.notify(format!("{n} Untertitel erzeugt – bitte Korrektur lesen"));
    }

    // ------------------------------------------------------------ clips
    pub fn add_adjustment(&mut self) {
        let mid = match self.project.media.iter().find(|m| m.generator == Some(GeneratorKind::Adjustment)) {
            Some(m) => m.id,
            None => self.add_generated_media(MediaKind::Generator, Some(GeneratorKind::Adjustment), None),
        };
        self.sel_media.clear();
        self.sel_media.insert(mid);
        let saved = self.source.media.take();
        self.do_edit(EditMode::PlaceOnTop);
        self.source.media = saved;
        self.label("Anpassungsclip");
        self.notify("Anpassungsclip eingesetzt: Seine Farbe und Effekte wirken auf alles, was darunter liegt");
    }
    /// 0 slow in the middle, 1 getting faster, 2 getting slower, 3 remove
    pub fn speed_ramp(&mut self, kind: u8) {
        let ids: Vec<Id> = self.target_clips();
        let mut n = 0;
        for id in ids {
            let Some(c) = self.tlm().clip_mut(id) else { continue };
            c.keys.retain(|k| k.param != KeyParam::Speed);
            let l = (c.duration - 1).max(1);
            let s = c.speed as f32;
            let pts: &[(f32, f32)] = match kind {
                0 => &[(0.0, 1.0), (0.3, 1.0), (0.42, 0.3), (0.62, 0.3), (0.74, 1.0), (1.0, 1.0)],
                1 => &[(0.0, 0.5), (1.0, 1.5)],
                2 => &[(0.0, 1.5), (1.0, 0.5)],
                _ => &[],
            };
            for (t, v) in pts {
                c.keys.push(Keyframe { param: KeyParam::Speed, frame: (t * l as f32).round() as i64, value: s * v, ease: true, hold: false });
            }
            n += 1;
        }
        self.label("Tempo-Rampe");
        self.notify(match (n, kind) {
            (0, _) => "Bitte einen Clip auswählen".to_string(),
            (_, 3) => "Tempo-Rampe entfernt".into(),
            _ => "Tempo-Rampe gesetzt – im Inspektor unter „Tempo“ lassen sich die Punkte ändern".into(),
        });
    }

    // ------------------------------------------------------------ channel strip
    /// window with all effects of a track (or of the sum)
    pub fn strip_window(&mut self, ctx: &Context) {
        let Some(ti) = self.x.strip else { return };
        let names: Vec<String> = self.tl().audio.iter().enumerate().map(|(i, t)| format!("A{} {}", i + 1, t.name)).collect();
        let master = ti >= names.len();
        if master && ti != usize::MAX {
            self.x.strip = None;
            return;
        }
        let (m, s, i) = {
            let g = self.engine.shared.lock().unwrap();
            (g.mixer.loud.momentary(), g.mixer.loud.short_term(), g.mixer.loud.integrated())
        };
        let mut open = true;
        let mut changed = false;
        let mut say = vec![];
        let title = if master { "Kanalzug – Summe".to_string() } else { format!("Kanalzug – {}", names[ti]) };
        egui::Window::new(title).id(egui::Id::new("strip_win")).open(&mut open).resizable(false).default_pos([560.0, 170.0]).default_width(470.0).show(ctx, |ui| {
            let tl = self.tlm();
            let fx = if master { &mut tl.ext.master_fx } else { &mut tl.audio[ti].ext.fx };
            section(ui, "Klangregelung");
            ui.horizontal(|ui| {
                changed |= knob(ui, "Tiefen ab", &mut fx.low_cut, 0.0, 400.0, 0.0, " Hz");
                for (k, b) in fx.bands.iter_mut().enumerate() {
                    ui.vertical(|ui| {
                        changed |= ui.checkbox(&mut b.on, format!("Band {}", k + 1)).changed();
                        ui.add_enabled_ui(b.on, |ui| {
                            let step = b.freq as f64 / 100.0;
                            changed |= ui.add(egui::DragValue::new(&mut b.freq).range(20.0..=20000.0).speed(step).max_decimals(0).suffix(" Hz")).changed();
                            changed |= ui.add(egui::DragValue::new(&mut b.db).range(-18.0..=18.0).speed(0.1).max_decimals(1).suffix(" dB")).changed();
                            changed |= ui.add(egui::DragValue::new(&mut b.q).range(0.1..=12.0).speed(0.02).max_decimals(2).prefix("Q ")).changed();
                        });
                    });
                }
                changed |= knob(ui, "Höhen ab", &mut fx.high_cut, 0.0, 20000.0, 0.0, " Hz");
            });
            ui.label(RichText::new("0 Hz = aus. Doppelklick auf einen Regler stellt ihn zurück.").size(10.5).color(TXT_DIM));
            section(ui, "Sprache und Pegel");
            egui::Grid::new("stripdyn").num_columns(3).spacing([12.0, 4.0]).show(ui, |ui| {
                changed |= ui.checkbox(&mut fx.gate, "Rauschtor").changed();
                changed |= ui.add_enabled(fx.gate, egui::Slider::new(&mut fx.gate_db, -80.0..=-10.0).suffix(" dB")).changed();
                ui.label(RichText::new("darunter wird stumm geschaltet").size(10.5).color(TXT_DIM));
                ui.end_row();
                changed |= ui.checkbox(&mut fx.deess, "Zischlaute dämpfen").changed();
                changed |= ui.add_enabled(fx.deess, egui::Slider::new(&mut fx.deess_db, -60.0..=0.0).suffix(" dB")).changed();
                ui.label(RichText::new("ab diesem Pegel oberhalb von 5 kHz").size(10.5).color(TXT_DIM));
                ui.end_row();
                changed |= ui.checkbox(&mut fx.limiter, "Begrenzer").changed();
                changed |= ui.add_enabled(fx.limiter, egui::Slider::new(&mut fx.ceiling_db, -24.0..=0.0).suffix(" dB")).changed();
                ui.label(RichText::new("lauter wird es nie").size(10.5).color(TXT_DIM));
                ui.end_row();
                if !master {
                    let mut on = fx.duck_by.is_some();
                    if ui.checkbox(&mut on, "Leiser, wenn").changed() {
                        fx.duck_by = on.then(|| if ti == 0 { 1 } else { 0 });
                        if fx.duck_db == 0.0 {
                            fx.duck_db = -12.0;
                        }
                        changed = true;
                    }
                    ui.add_enabled_ui(on, |ui| {
                        let cur = fx.duck_by.and_then(|d| names.get(d).cloned()).unwrap_or_else(|| "–".into());
                        egui::ComboBox::from_id_salt("duck").selected_text(cur).show_ui(ui, |ui| {
                            for (k, n) in names.iter().enumerate().filter(|(k, _)| *k != ti) {
                                changed |= ui.selectable_value(&mut fx.duck_by, Some(k), n).changed();
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("spricht, um");
                        changed |= ui.add_enabled(on, egui::DragValue::new(&mut fx.duck_db).range(-40.0..=0.0).speed(0.2).max_decimals(1).suffix(" dB")).changed();
                    });
                    ui.end_row();
                }
            });
            section(ui, "VST3-Effekte");
            changed |= crate::vst_ui::effects(ui, &mut fx.vst, if master { usize::MAX } else { ti }, &mut say);
            section(ui, "Raum");
            ui.horizontal(|ui| {
                changed |= knob(ui, "Hall", &mut fx.reverb, 0.0, 1.0, 0.0, "");
                changed |= knob(ui, "Größe", &mut fx.reverb_size, 0.0, 1.0, 0.5, "");
                changed |= knob(ui, "Echo", &mut fx.delay, 0.0, 1.0, 0.0, "");
                changed |= knob(ui, "Echozeit", &mut fx.delay_ms, 20.0, 1500.0, 350.0, " ms");
            });
            if master {
                section(ui, "Lautheit (EBU R128)");
                let f = |v: f32| if v < -69.0 { "–".to_string() } else { format!("{v:.1} LUFS") };
                ui.horizontal(|ui| {
                    for (n, v) in [("Momentan", m), ("Kurzzeit (3 s)", s), ("Gesamt", i)] {
                        ui.label(RichText::new(n).size(11.0).color(TXT_DIM));
                        ui.label(RichText::new(f(v)).monospace().color(if v > -9.0 { Color32::from_rgb(240, 100, 90) } else { TXT }));
                    }
                });
            }
            ui.add_space(4.0);
            if ui.button("Kanalzug zurücksetzen").clicked() {
                *fx = AudioFx::default();
                changed = true;
            }
        });
        if changed {
            self.poll_vst();
            self.label("Kanalzug");
            let tl = self.tl().clone();
            self.engine.shared.lock().unwrap().mixer.update_params(&tl);
        }
        for t in say {
            self.notify(t);
        }
        if !open {
            self.x.strip = None;
        }
    }

    /// true if the transport keys belong to the source clip (the one the viewer shows)
    pub fn plays_source(&self, ctx: &Context) -> bool {
        match self.page {
            Page::Media => true,
            Page::Cut => self.show_source && self.source.media.is_some(),
            Page::Edit => self.source_focus(ctx),
            _ => false,
        }
    }
    // ------------------------------------------------------------ no command without a reaction
    /// everything a command can change apart from the project
    fn view_sig(&self) -> u64 {
        let mut sel: Vec<_> = self.sel.iter().collect();
        sel.sort();
        let mut sm: Vec<_> = self.sel_media.iter().collect();
        sm.sort();
        let t = (
            (sel, sm, self.sel_marker, self.current_bin, self.page as usize, self.tool as usize, self.snapping, self.linked_sel, self.looping),
            (self.dialog.is_some(), self.x.dlg.is_some(), self.x.task.is_some(), self.x.strip, self.play.as_ref().map(|p| (p.rate as i64, p.source)), self.jobs.len(), self.recorder.is_some(), self.clipboard.len(), self.queue.len()),
            (self.cinema, self.mc_view, self.fx.selected, self.x.wipe, self.x.active_ph, self.audio_sel_track, self.target_v, self.target_a, self.undo.len()),
            (self.source.media, self.source.pos.to_bits(), self.dirty, self.project_path.clone(), self.x.edit_point.is_some(), self.x.sel_transitions.as_ref().map(|s| s.len()), self.x.sel_still),
        );
        crate::extras::ext_hash(format!("{t:?}").as_bytes(), 0)
    }
    /// Runs a command. If nothing changed and nothing was said, the program says why.
    pub fn do_action(&mut self, ctx: &Context, a: Action) {
        // things that were deleted (or undone) can no longer be selected
        if !self.sel.is_empty() {
            let have: std::collections::HashSet<Id> = self.tl().all_clips().map(|c| c.id).collect();
            self.sel.retain(|i| have.contains(i));
        }
        if !self.sel_media.is_empty() {
            let have: std::collections::HashSet<Id> = self.project.media.iter().map(|m| m.id).collect();
            self.sel_media.retain(|i| have.contains(i));
        }
        let (log, sig, proj) = (self.log.len(), self.view_sig(), project_hash(&self.project));
        let targets = !self.target_clips().is_empty();
        self.run_action(ctx, a);
        if self.log.len() != log {
            return;
        }
        if let Some(t) = self.toggle_text(a) {
            self.notify(t);
            return;
        }
        if self.view_sig() != sig || project_hash(&self.project) != proj {
            return;
        }
        let n = a.name().trim_end_matches(['…', ' ']);
        let empty = self.tl().end() == 0;
        let why = match a {
            Action::CheckUpdates | Action::ReportError => return,
            _ if a.name().ends_with('…') => "abgebrochen".into(),
            Action::PageMedia | Action::PagePhoto | Action::PageCut | Action::PageEdit | Action::PageFx | Action::PageColor | Action::PageAudio | Action::PageDeliver => "Diese Seite ist bereits offen".into(),
            Action::Stop => "Es läuft gerade nichts".into(),
            Action::GoToIn | Action::ClearIn => "Es ist kein Anfang (In) gesetzt".into(),
            Action::GoToOut | Action::ClearOut => "Es ist kein Ende (Out) gesetzt".into(),
            Action::ClearInOut => "Es ist kein Bereich gesetzt".into(),
                        _ if empty => "Die Timeline ist noch leer".into(),
            Action::PrevFrame | Action::PrevSecond | Action::PrevEdit | Action::PrevClip | Action::GoStart => "Weiter zurück geht es nicht".into(),
            Action::NextEdit | Action::NextClip | Action::GoEnd => "Weiter vor geht es nicht".into(),
            _ if !targets => "Es ist kein Clip ausgewählt oder unter dem Playhead".to_string(),
            _ => "Hier gibt es gerade nichts zu ändern".into(),
        };
        self.notify(format!("{n}: {why}"));
    }
    /// switches whose effect may lie on another page
    fn toggle_text(&self, a: Action) -> Option<String> {
        let audio = self.page == Page::Audio;
        let on = match a {
            Action::ToggleFullscreen => self.fullscreen,
            Action::ToggleScopes => self.show_scopes_win,
            Action::ToggleSafeArea => self.safe_area,
            Action::ToggleMediaPool => self.show_pool,
            Action::ToggleEffects => self.show_fx_lib,
            Action::ToggleEditIndex => self.show_edit_index,
            Action::ToggleSubtitles => self.show_subtitles,
            Action::ToggleInspector => if audio { self.show_inspector_audio } else { self.show_inspector },
            Action::ToggleMixer => if audio { self.show_mixer_audio } else { self.show_mixer },
            Action::ToggleMetadata => self.show_metadata,
            Action::ToggleSourceViewer => self.show_source,
            Action::SelectAll | Action::SelectForward => return Some(match self.sel.len() {
                0 => format!("{}: Hier sind keine Clips", a.name()),
                1 => "1 Clip ausgewählt".into(),
                n => format!("{n} Clips ausgewählt"),
            }),
            Action::PlayReverse | Action::PlayForward | Action::PlayPause if self.page == Page::Media && self.source.media.is_none() => return Some("Bitte zuerst einen Clip im Media Pool anklicken".into()),
            Action::PlayReverse | Action::PlayForward | Action::PlayPause | Action::PlayInOut | Action::PlayToEnd if self.page == Page::Photo => return Some("Die Timeline läuft – zu sehen ist sie auf den Seiten Schnitt, Edit und Farbe".into()).filter(|_| self.play.is_some()),
            Action::PlayInOut | Action::PlayToEnd if self.page == Page::Media => return Some("Die Timeline läuft – zu sehen ist sie auf den Seiten Schnitt, Edit und Farbe".into()).filter(|_| self.play.is_some()),
            Action::DeselectAll => return Some("Auswahl aufgehoben".into()),
            Action::CompOpen if !self.target_clips().is_empty() => return Some("Clip auf der Effekte-Seite geöffnet".into()),
            Action::CompReset => return Some(if self.target_clips().is_empty() { format!("{}: Es ist kein Clip ausgewählt oder unter dem Playhead", a.name()) } else { "Komposition ist leer".into() }),
            Action::PlayReverse | Action::PlayForward | Action::PlayPause | Action::PlayInOut if self.page != Page::Media && self.tl().end() == 0 && self.source.media.is_none() => return Some("Die Timeline ist noch leer – es gibt nichts abzuspielen".into()),
            _ => {
                let lane = matches!(self.page, Page::Edit | Page::Cut | Page::Audio);
                return match a {
                    Action::ZoomIn | Action::ZoomOut | Action::ZoomFit if !lane => Some(format!("{} – zu sehen auf den Seiten Schnitt, Edit und Ton", a.name())),
                    _ if a.name().starts_with("Wiedergabe: ") && a.name().ends_with("Auflösung") => Some(a.name().to_string()),
                    _ => None,
                };
            }
        };
        Some(format!("{}: {}", a.name(), if on { "an" } else { "aus" }))
    }

    pub fn run_new(&mut self, a: Action) {
        match a {
            Action::OpenBackup => self.open_backup(),
            Action::ExportOtio => self.export_exchange(true),
            Action::ExportXml => self.export_exchange(false),
            Action::ImportExchange => self.import_exchange(),
            Action::SpeechSubtitles => self.x.dlg = Some(crate::extras::XDialog::Speech),
            Action::AddAdjustment => self.add_adjustment(),
            Action::RampSlowMiddle => self.speed_ramp(0),
            Action::RampFaster => self.speed_ramp(1),
            Action::RampSlower => self.speed_ramp(2),
            Action::RampRemove => self.speed_ramp(3),
            Action::MasterStrip => self.x.strip = if self.x.strip == Some(usize::MAX) { None } else { Some(usize::MAX) },
            _ => self.notify("Diese Funktion ist hier nicht verfügbar"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saving_keeps_backups_and_never_half_a_file() {
        let d = std::env::temp_dir().join(format!("sw-sicherung-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (f, b) = (d.join("P.swproj"), d.join("b"));
        for i in 0..KEEP_BACKUPS + 5 {
            write_project(&f, &format!("Stand {i}"), Some(&b)).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&f).unwrap(), format!("Stand {}", KEEP_BACKUPS + 4));
        assert_eq!(std::fs::read_dir(&b).unwrap().count(), KEEP_BACKUPS);
        // target cannot be written: the old file stays as it is
        let block = d.join("ordner.swproj");
        std::fs::create_dir_all(block.join("x")).unwrap();
        assert!(write_project(&block, "neu", None).is_err());
        assert!(!d.join("ordner.swproj-neu").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn names_become_valid_file_names() {
        assert_eq!(safe_name("a/b: c?."), "a_b_ c_");
        assert_eq!(safe_name(" . "), "Unbenannt");
    }
}
