//! Dialog windows.
use crate::actions::Action;
use crate::app::*;
use crate::edit_ops;
use crate::model::*;
use egui::{vec2, Color32, Context, RichText};
use std::collections::HashSet;
use std::path::PathBuf;

fn win(title: &str) -> egui::Window<'_> {
    egui::Window::new(title).collapsible(false).resizable(true).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
}

impl App {
    pub fn dialogs(&mut self, ctx: &Context) {
        let Some(mut d) = self.dialog.take() else { return };
        let mut keep = true;
        let fps = self.fps();
        match &mut d {
            Dialog::ProjectManager { selected, search, new_name, rename } => {
                win("Projektmanager").default_size([760.0, 480.0]).show(ctx, |ui| {
                    let _ = std::fs::create_dir_all(projects_dir());
                    let mut projects: Vec<(PathBuf, String, String, usize)> = std::fs::read_dir(projects_dir())
                        .map(|rd| {
                            rd.flatten()
                                .filter(|e| e.path().extension().is_some_and(|x| x == "swproj"))
                                .map(|e| {
                                    let p = e.path();
                                    let s = std::fs::read_to_string(&p).ok();
                                    let pr = s.and_then(|s| serde_json::from_str::<Project>(&s).ok());
                                    let name = pr.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| p.file_stem().unwrap().to_string_lossy().to_string());
                                    let modified = pr.as_ref().map(|p| p.modified.clone()).unwrap_or_default();
                                    let n = pr.map(|p| p.timelines.len()).unwrap_or(0);
                                    (p, name, modified, n)
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    projects.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Projekte").size(15.0).strong());
                        ui.add(egui::TextEdit::singleline(search).hint_text("🔍 Suchen").desired_width(180.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Importieren …").clicked() {
                                self.queue.push(Action::ImportProject);
                                keep = false;
                            }
                        });
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let q = search.to_lowercase();
                            for (p, name, modified, n) in &projects {
                                if !q.is_empty() && !name.to_lowercase().contains(&q) {
                                    continue;
                                }
                                let ps = p.to_string_lossy().to_string();
                                let is_sel = selected.as_deref() == Some(ps.as_str());
                                let is_open = self.project_path.as_ref() == Some(p);
                                let (rect, r) = ui.allocate_exact_size(vec2(160.0, 120.0), egui::Sense::click());
                                let pa = ui.painter_at(rect);
                                pa.rect_filled(rect, 4.0, if is_sel { BG3 } else { BG2 });
                                if is_sel {
                                    pa.rect_stroke(rect, 4.0, egui::Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
                                }
                                let ir = egui::Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(144.0, 66.0));
                                pa.rect_filled(ir, 2.0, Color32::from_rgb(24, 24, 28));
                                crate::app::draw_page_icon(&pa, Page::Edit, ir.center(), if is_open { ACCENT } else { TXT_DIM });
                                pa.text(rect.left_bottom() + vec2(8.0, -30.0), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(12.5), TXT);
                                pa.text(rect.left_bottom() + vec2(8.0, -13.0), egui::Align2::LEFT_CENTER, format!("{modified} · {n} Timeline(s)"), egui::FontId::proportional(9.5), TXT_DIM);
                                if r.clicked() {
                                    *selected = Some(ps.clone());
                                }
                                if r.double_clicked() {
                                    self.load_project(p.clone());
                                    keep = false;
                                }
                                r.context_menu(|ui| {
                                    if ui.button("Öffnen").clicked() {
                                        self.load_project(p.clone());
                                        keep = false;
                                        ui.close();
                                    }
                                    if ui.button("Umbenennen …").clicked() {
                                        *rename = Some((ps.clone(), name.clone()));
                                        ui.close();
                                    }
                                    if ui.button("Duplizieren").clicked() {
                                        let dest = projects_dir().join(format!("{} Kopie.swproj", p.file_stem().unwrap().to_string_lossy()));
                                        if let Ok(s) = std::fs::read_to_string(p) {
                                            if let Ok(mut pr) = serde_json::from_str::<Project>(&s) {
                                                pr.name = format!("{} Kopie", pr.name);
                                                let _ = std::fs::write(&dest, serde_json::to_string(&pr).unwrap_or_default());
                                            }
                                        }
                                        ui.close();
                                    }
                                    if ui.button("Exportieren …").clicked() {
                                        if let Some(dst) = crate::dlg::file().set_file_name(format!("{name}.swproj")).save_file() {
                                            let _ = std::fs::copy(p, dst);
                                        }
                                        ui.close();
                                    }
                                    if !is_open && ui.button("Löschen").clicked() {
                                        let _ = std::fs::remove_file(p);
                                        ui.close();
                                    }
                                });
                            }
                            if projects.is_empty() {
                                ui.label(RichText::new("Noch keine gespeicherten Projekte").color(TXT_DIM));
                            }
                        });
                    });
                    let mut clear_rename = false;
                    if let Some((path, nm)) = rename.as_mut() {
                        ui.horizontal(|ui| {
                            ui.label("Neuer Name:");
                            ui.text_edit_singleline(nm);
                            if ui.button("Umbenennen").clicked() {
                                let p = PathBuf::from(path.as_str());
                                if let Ok(s) = std::fs::read_to_string(&p) {
                                    if let Ok(mut pr) = serde_json::from_str::<Project>(&s) {
                                        pr.name = nm.clone();
                                        let _ = std::fs::write(&p, serde_json::to_string(&pr).unwrap_or_default());
                                        if self.project_path.as_ref() == Some(&p) {
                                            self.project.name = nm.clone();
                                        }
                                    }
                                }
                                clear_rename = true;
                            }
                        });
                    }
                    if clear_rename {
                        *rename = None;
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("Neues Projekt:");
                        ui.add(egui::TextEdit::singleline(new_name).hint_text("Projektname").desired_width(200.0));
                        if ui.add_enabled(!new_name.trim().is_empty(), egui::Button::new("Erstellen")).clicked() {
                            let n = new_name.trim().to_string();
                            self.new_project(&n);
                            keep = false;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Schließen").clicked() {
                                keep = false;
                            }
                            if let Some(s) = selected.clone() {
                                if ui.button(RichText::new("Öffnen").strong()).clicked() {
                                    self.load_project(PathBuf::from(s));
                                    keep = false;
                                }
                            }
                        });
                    });
                });
            }
            Dialog::ProjectSettings { tab, draft } => {
                win("Projekteinstellungen").default_size([640.0, 440.0]).show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(170.0);
                            for (i, t) in ["Master-Einstellungen", "Bildskalierung", "Farbmanagement", "Allgemeine Optionen", "Ton"].iter().enumerate() {
                                ui.selectable_value(tab, i, *t);
                            }
                        });
                        ui.separator();
                        ui.vertical(|ui| {
                            egui::Grid::new("ps").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| match *tab {
                                0 => {
                                    ui.label("Timeline-Auflösung");
                                    egui::ComboBox::from_id_salt("psres").selected_text(format!("{} × {}", draft.width, draft.height)).show_ui(ui, |ui| {
                                        for (w, h, n) in [(1280, 720, "720p HD"), (1920, 1080, "1080p HD"), (2560, 1440, "1440p"), (3840, 2160, "UHD 4K"), (4096, 2160, "DCI 4K"), (1080, 1920, "Hochkant 9:16"), (1080, 1080, "Quadrat 1:1"), (1080, 1350, "Hochformat 4:5")] {
                                            if ui.selectable_label(draft.width == w && draft.height == h, format!("{n} – {w}×{h}")).clicked() {
                                                draft.width = w;
                                                draft.height = h;
                                            }
                                        }
                                    });
                                    ui.end_row();
                                    ui.label("Benutzerdefiniert");
                                    ui.horizontal(|ui| {
                                        ui.add(egui::DragValue::new(&mut draft.width).range(16..=8192));
                                        ui.label("×");
                                        ui.add(egui::DragValue::new(&mut draft.height).range(16..=8192));
                                    });
                                    ui.end_row();
                                    ui.label("Timeline-Bildrate");
                                    egui::ComboBox::from_id_salt("psfps").selected_text(format!("{}", draft.fps)).show_ui(ui, |ui| {
                                        for f in [23.976, 24.0, 25.0, 29.97, 30.0, 48.0, 50.0, 59.94, 60.0] {
                                            ui.selectable_value(&mut draft.fps, f, format!("{f}"));
                                        }
                                    });
                                    ui.end_row();
                                    ui.label("Wiedergabe-Bildrate");
                                    ui.label(format!("{}", draft.fps));
                                    draft.playback_fps = draft.fps;
                                    ui.end_row();
                                    ui.label("Start-Timecode");
                                    ui.text_edit_singleline(&mut draft.start_timecode);
                                    ui.end_row();
                                }
                                1 => {
                                    ui.label("Bei abweichender Auflösung");
                                    egui::ComboBox::from_id_salt("psmm").selected_text(&draft.mismatch).show_ui(ui, |ui| {
                                        for m in ["Bildfüllend, an Ränder einpassen", "Mittig ohne Skalierung", "Auf volle Größe strecken"] {
                                            ui.selectable_value(&mut draft.mismatch, m.to_string(), m);
                                        }
                                    });
                                    ui.end_row();
                                    ui.label(RichText::new("Hinweis").color(TXT_DIM));
                                    ui.label(RichText::new("Clips werden eingepasst (Seitenverhältnis bleibt).").color(TXT_DIM));
                                    ui.end_row();
                                }
                                2 => {
                                    ui.label("Timeline-Farbraum");
                                    let hdr = draft.hdr();
                                    egui::ComboBox::from_id_salt("pstcs").width(230.0).selected_text(TL_SPACES[hdr as usize]).show_ui(ui, |ui| {
                                        for m in TL_SPACES {
                                            ui.selectable_value(&mut draft.timeline_colorspace, m.to_string(), m);
                                        }
                                    });
                                    ui.end_row();
                                    if hdr > 0 {
                                        ui.label("Hellster Punkt");
                                        ui.add(egui::DragValue::new(&mut draft.hdr_nits).range(400..=4000).speed(10).suffix(" Nits"));
                                        ui.end_row();
                                    }
                                    ui.label(RichText::new("Hinweis").color(TXT_DIM));
                                    ui.label(
                                        RichText::new(if hdr > 0 {
                                            "Alle Dateien, Titel und Untertitel werden selbst in den HDR-Farbraum gewandelt.\nDie Vorschau zeigt eine Umrechnung für normale Bildschirme.\nHDR-Ausgabe: H.265 10 Bit, AV1, ProRes oder DNxHR HQX. Andere Formate werden als SDR ausgegeben.\nBestehende Farbkorrekturen wirken in HDR anders und müssen neu beurteilt werden."
                                        } else {
                                            "Log-Material: im Inspektor unter „Datei“ angeben, worin aufgenommen wurde."
                                        })
                                        .color(TXT_DIM),
                                    );
                                    ui.end_row();
                                }
                                3 => {
                                    ui.label("Standdauer Standbilder");
                                    ui.add(egui::DragValue::new(&mut draft.default_still_secs).range(0.1..=600.0).suffix(" s"));
                                    ui.end_row();
                                    ui.label("Standard-Übergangsdauer");
                                    ui.add(egui::DragValue::new(&mut draft.default_transition_frames).range(1..=500).suffix(" Bilder"));
                                    ui.end_row();
                                    ui.label("Render-Cache");
                                    egui::ComboBox::from_id_salt("pscache").selected_text(&draft.cache_mode).show_ui(ui, |ui| {
                                        for m in ["Aus", "Smart", "Benutzer"] {
                                            ui.selectable_value(&mut draft.cache_mode, m.to_string(), m);
                                        }
                                    });
                                    ui.end_row();
                                    ui.label("Auflösung der Arbeitskopien");
                                    egui::ComboBox::from_id_salt("psproxy").selected_text(&draft.proxy_res).show_ui(ui, |ui| {
                                        for m in ["Voll", "Halb", "Viertel"] {
                                            ui.selectable_value(&mut draft.proxy_res, m.to_string(), m);
                                        }
                                    });
                                    ui.end_row();
                                }
                                _ => {
                                    ui.label("Abtastrate");
                                    ui.label(format!("{} Hz", draft.audio_sample_rate));
                                    ui.end_row();
                                    ui.label("Bittiefe");
                                    egui::ComboBox::from_id_salt("psbd").selected_text(format!("{} Bit", draft.audio_bit_depth)).show_ui(ui, |ui| {
                                        for b in [16, 24, 32] {
                                            ui.selectable_value(&mut draft.audio_bit_depth, b, format!("{b} Bit"));
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                        });
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                        if ui.button(RichText::new("Speichern").strong()).clicked() {
                            let old_fps = self.project.settings.fps;
                            self.project.settings = draft.clone();
                            if let Some(tc) = parse_tc(&draft.start_timecode, draft.fps) {
                                for t in self.project.timelines.iter_mut() {
                                    t.start_tc = tc;
                                }
                            }
                            if (old_fps - draft.fps).abs() > 1e-6 {
                                // rescale clip positions to keep their time
                                let k = draft.fps / old_fps;
                                for t in self.project.timelines.iter_mut() {
                                    for tr in t.video.iter_mut().chain(t.audio.iter_mut()) {
                                        for c in tr.clips.iter_mut() {
                                            c.start = (c.start as f64 * k).round() as i64;
                                            c.duration = (c.duration as f64 * k).round().max(1.0) as i64;
                                            c.fade_in = (c.fade_in as f64 * k) as i64;
                                            c.fade_out = (c.fade_out as f64 * k) as i64;
                                        }
                                    }
                                    for m in t.markers.iter_mut() {
                                        m.frame = (m.frame as f64 * k).round() as i64;
                                    }
                                    t.playhead = (t.playhead as f64 * k) as i64;
                                }
                            }
                            self.project.render.fps = draft.fps;
                            self.label("Projekteinstellungen");
                            self.notify("Projekteinstellungen gespeichert");
                            keep = false;
                        }
                    });
                });
            }
            Dialog::Preferences { tab } => {
                win("Einstellungen").default_size([600.0, 400.0]).show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(150.0);
                            for (i, t) in ["System", "Benutzer", "Bearbeiten", "Wiedergabe"].iter().enumerate() {
                                ui.selectable_value(tab, i, *t);
                            }
                        });
                        ui.separator();
                        ui.vertical(|ui| {
                            match *tab {
                                0 => {
                                    egui::Grid::new("pref0").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                                        ui.label("FFmpeg");
                                        if crate::ffmpeg_get::works() {
                                            ui.label("gefunden ✔").on_hover_text(crate::ffmpeg_get::path("ffmpeg").display().to_string());
                                        } else if ui.button("Fehlt – einrichten …").clicked() {
                                            self.x.service.show_ffmpeg = true;
                                        }
                                        ui.end_row();
                                        ui.label("Tonausgabe");
                                        ui.label(&self.engine.device_name);
                                        ui.end_row();
                                        ui.label("Ton aktiv");
                                        if ui.checkbox(&mut self.prefs.audio_enabled, "(Neustart nötig)").changed() {
                                            self.save_prefs();
                                        }
                                        ui.end_row();
                                        ui.label("Projektordner");
                                        ui.label(projects_dir().to_string_lossy().to_string());
                                        ui.end_row();
                                        ui.label("Cache-Ordner");
                                        ui.text_edit_singleline(&mut self.prefs.cache_folder);
                                        ui.end_row();
                                        ui.label("CPU-Kerne");
                                        ui.label(format!("{}", std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)));
                                        ui.end_row();
                                    });
                                    if ui.button("Projektordner öffnen").clicked() {
                                        let _ = std::fs::create_dir_all(projects_dir());
                                        let _ = !crate::dlg::headless() && std::process::Command::new("explorer").arg(projects_dir()).spawn().is_ok();
                                    }
                                }
                                1 => {
                                    egui::Grid::new("pref1").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                                        ui.label("Sprache");
                                        ui.label("Deutsch");
                                        ui.end_row();
                                        ui.label("Oberflächengröße");
                                        if ui.add(egui::Slider::new(&mut self.prefs.ui_scale, 0.7..=1.8).suffix("×")).changed() {
                                            ctx.set_zoom_factor(self.prefs.ui_scale);
                                        }
                                        ui.end_row();
                                        ui.label("Automatisch speichern");
                                        ui.add(egui::Slider::new(&mut self.prefs.autosave_minutes, 0..=60).suffix(" min").text("0 = aus"));
                                        ui.end_row();
                                        ui.label("Letztes Projekt öffnen");
                                        ui.checkbox(&mut self.prefs.open_last, "beim Start");
                                        ui.end_row();
                                        ui.label("Tooltips");
                                        ui.checkbox(&mut self.prefs.tooltips, "anzeigen");
                                        ui.end_row();
                                    });
                                }
                                2 => {
                                    egui::Grid::new("pref2").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                                        ui.label("Miniaturen in Timeline");
                                        ui.checkbox(&mut self.prefs.show_thumbs, "");
                                        ui.end_row();
                                        ui.label("Wellenformen in Timeline");
                                        ui.checkbox(&mut self.prefs.show_waveforms, "");
                                        ui.end_row();
                                        ui.label("Einrasten");
                                        ui.checkbox(&mut self.snapping, "");
                                        ui.end_row();
                                        ui.label("Verknüpfte Auswahl");
                                        ui.checkbox(&mut self.linked_sel, "");
                                        ui.end_row();
                                    });
                                }
                                _ => {
                                    egui::Grid::new("pref3").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                                        ui.label("Endlosschleife standardmäßig");
                                        ui.checkbox(&mut self.prefs.loop_default, "");
                                        ui.end_row();
                                        ui.label("Wiedergabeauflösung");
                                        egui::ComboBox::from_id_salt("pres").selected_text(match self.play_res {
                                            1 => "Voll",
                                            2 => "Halb",
                                            _ => "Viertel",
                                        })
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(&mut self.play_res, 1, "Voll");
                                            ui.selectable_value(&mut self.play_res, 2, "Halb");
                                            ui.selectable_value(&mut self.play_res, 4, "Viertel");
                                        });
                                        ui.end_row();
                                    });
                                }
                            }
                        });
                    });
                    ui.separator();
                    if ui.button(RichText::new("Speichern und schließen").strong()).clicked() {
                        self.save_prefs();
                        keep = false;
                    }
                });
            }
            Dialog::Keyboard { search, capturing } => {
                win("Tastaturbelegung").default_size([620.0, 520.0]).show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(search).hint_text("🔍 Befehl suchen").desired_width(240.0));
                        if ui.button("Alle auf Standard").clicked() {
                            self.prefs.keymap.clear();
                            self.save_prefs();
                        }
                        if ui.button("Schließen").clicked() {
                            keep = false;
                        }
                    });
                    if let Some(a) = capturing {
                        ui.label(RichText::new(format!("Neue Taste für „{}“ drücken … (Esc = abbrechen)", a.name())).color(ACCENT));
                    }
                    ui.separator();
                    let q = search.to_lowercase();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        egui::Grid::new("keys").striped(true).num_columns(3).show(ui, |ui| {
                            for a in Action::ALL {
                                if !q.is_empty() && !a.name().to_lowercase().contains(&q) {
                                    continue;
                                }
                                ui.label(a.name());
                                let sc = self.shortcut_for(*a).map(|s| s.label()).unwrap_or_else(|| "–".into());
                                ui.label(RichText::new(sc).monospace().color(TXT));
                                ui.horizontal(|ui| {
                                    if ui.small_button("Ändern").clicked() {
                                        *capturing = Some(*a);
                                    }
                                    if ui.small_button("Entfernen").clicked() {
                                        self.prefs.keymap.insert(a.id(), None);
                                        self.save_prefs();
                                    }
                                    if self.prefs.keymap.contains_key(&a.id()) && ui.small_button("Standard").clicked() {
                                        self.prefs.keymap.remove(&a.id());
                                        self.save_prefs();
                                    }
                                });
                                ui.end_row();
                            }
                        });
                    });
                });
            }
            Dialog::Speed { clip, pct, reverse, freeze, ripple } => {
                win("Geschwindigkeit ändern").show(ctx, |ui| {
                    let c = self.tl().clip(*clip).cloned();
                    let Some(c) = c else {
                        keep = false;
                        return;
                    };
                    egui::Grid::new("speed").num_columns(2).show(ui, |ui| {
                        ui.label("Geschwindigkeit");
                        ui.add(egui::DragValue::new(pct).range(1.0..=10000.0).suffix(" %").speed(1.0));
                        ui.end_row();
                        ui.label("Bilder pro Sekunde");
                        let mut f = *pct / 100.0 * fps;
                        if ui.add(egui::DragValue::new(&mut f).range(0.1..=2400.0).speed(0.5)).changed() {
                            *pct = f / fps * 100.0;
                        }
                        ui.end_row();
                        ui.label("Neue Dauer");
                        let nd = (c.source_len(fps) / (*pct / 100.0) * fps).round() as i64;
                        ui.label(fmt_tc(nd, fps));
                        ui.end_row();
                        ui.label("Rückwärts");
                        ui.checkbox(reverse, "");
                        ui.end_row();
                        ui.label("Standbild");
                        ui.checkbox(freeze, "");
                        ui.end_row();
                        ui.label("Folgende Clips verschieben");
                        ui.checkbox(ripple, "Ripple");
                        ui.end_row();
                    });
                    ui.horizontal(|ui| {
                        for p in [25.0, 50.0, 100.0, 200.0, 400.0] {
                            if ui.small_button(format!("{p:.0} %")).clicked() {
                                *pct = p;
                            }
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                        if ui.button(RichText::new("Ändern").strong()).clicked() {
                            let speed = (*pct / 100.0).max(0.01);
                            let old_end = c.end();
                            let len = c.source_len(fps);
                            let nd = if *freeze { c.duration } else { ((len / speed) * fps).round().max(1.0) as i64 };
                            let diff = nd - c.duration;
                            let link = c.link;
                            let rip = *ripple;
                            let (rev, frz) = (*reverse, *freeze);
                            let tl = self.tlm();
                            let mut ids: HashSet<Id> = HashSet::new();
                            ids.insert(c.id);
                            if let Some(l) = link {
                                for x in tl.all_clips() {
                                    if x.link == Some(l) {
                                        ids.insert(x.id);
                                    }
                                }
                            }
                            for id in &ids {
                                if let Some(x) = tl.clip_mut(*id) {
                                    x.speed = if frz { 1.0 } else { speed };
                                    x.duration = nd;
                                    x.reverse = rev;
                                    x.freeze = frz;
                                }
                            }
                            if rip && diff != 0 {
                                for t in tl.video.iter_mut().chain(tl.audio.iter_mut()) {
                                    if t.locked {
                                        continue;
                                    }
                                    for x in t.clips.iter_mut() {
                                        if !ids.contains(&x.id) && x.start >= old_end {
                                            x.start += diff;
                                        }
                                    }
                                }
                            } else if diff > 0 {
                                let mut next = self.project.next_id;
                                let mut idf = || {
                                    next += 1;
                                    next
                                };
                                edit_ops::commit_move(self.project.timeline_mut().unwrap(), &ids, fps, &mut idf);
                                self.project.next_id = next;
                            }
                            self.label("Geschwindigkeit ändern");
                            keep = false;
                        }
                    });
                });
            }
            Dialog::GoTo { text } => {
                win("Gehe zu Timecode").show(ctx, |ui| {
                    ui.label("Timecode (HH:MM:SS:FF) – absolut oder +/− relativ:");
                    let r = ui.add(egui::TextEdit::singleline(text).font(egui::TextStyle::Monospace));
                    r.request_focus();
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                        if ui.button("Gehe zu").clicked() || enter {
                            let t = text.trim();
                            let ph = self.tl().playhead;
                            let start = self.tl().start_tc;
                            let target = if let Some(rest) = t.strip_prefix('+') {
                                parse_tc(rest, fps).map(|v| ph + v)
                            } else if let Some(rest) = t.strip_prefix('-') {
                                parse_tc(rest, fps).map(|v| ph - v)
                            } else {
                                parse_tc(t, fps).map(|v| if v >= start { v - start } else { v })
                            };
                            match target {
                                Some(f) => self.seek(f.max(0)),
                                None => self.notify("Ungültiger Timecode"),
                            }
                            keep = false;
                        }
                    });
                });
            }
            Dialog::NewTimeline { name, v, a, from_selection } => {
                win("Neue Timeline").show(ctx, |ui| {
                    egui::Grid::new("nt").num_columns(2).show(ui, |ui| {
                        ui.label("Name");
                        ui.text_edit_singleline(name);
                        ui.end_row();
                        ui.label("Videospuren");
                        ui.add(egui::DragValue::new(v).range(1..=20));
                        ui.end_row();
                        ui.label("Audiospuren");
                        ui.add(egui::DragValue::new(a).range(0..=24));
                        ui.end_row();
                        ui.label("Mit ausgewählten Clips");
                        ui.add_enabled(!self.sel_media.is_empty(), egui::Checkbox::new(from_selection, format!("{} Clip(s)", self.sel_media.len())));
                        ui.end_row();
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                        if ui.button(RichText::new("Erstellen").strong()).clicked() {
                            self.stop();
                            let id = self.project.new_timeline(name);
                            self.project.current_timeline = id;
                            let tl = self.project.timeline_mut().unwrap();
                            tl.video.truncate(1);
                            tl.audio.clear();
                            for i in 1..*v {
                                let tid = id * 100 + i as u64;
                                tl.video.push(Track::new(tid, TrackKind::Video, i));
                            }
                            for i in 0..*a {
                                let tid = id * 100 + 50 + i as u64;
                                tl.audio.push(Track::new(tid, TrackKind::Audio, i));
                            }
                            self.target_v = 0;
                            self.target_a = 0;
                            if *from_selection {
                                let mut ids: Vec<Id> = self.sel_media.iter().cloned().collect();
                                ids.sort();
                                for mid in ids {
                                    if let Err(e) = edit_ops::edit_media(&mut self.project, mid, edit_ops::EditMode::Append, 0, 0, None) {
                                        self.notify(e);
                                    }
                                }
                            }
                            self.sel.clear();
                            self.label("Neue Timeline");
                            keep = false;
                        }
                    });
                });
            }
            Dialog::Rename { what, text } => {
                win("Umbenennen").show(ctx, |ui| {
                    let r = ui.text_edit_singleline(text);
                    r.request_focus();
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                        if ui.button("OK").clicked() || enter {
                            let t = text.clone();
                            match what.clone() {
                                RenameTarget::Clip(id) => {
                                    if let Some(c) = self.tlm().clip_mut(id) {
                                        c.name = t;
                                    }
                                }
                                RenameTarget::Media(id) => {
                                    if let Some(m) = self.project.media_mut(id) {
                                        m.name = t;
                                    }
                                }
                                RenameTarget::Bin(id) => {
                                    if let Some(b) = self.project.bins.iter_mut().find(|b| b.id == id) {
                                        b.name = t;
                                    }
                                }
                                RenameTarget::Timeline(id) => {
                                    if let Some(tl) = self.project.timelines.iter_mut().find(|x| x.id == id) {
                                        tl.name = t;
                                    }
                                }
                                RenameTarget::Track(k, i) => {
                                    if let Some(tr) = self.tlm().tracks_mut(k).get_mut(i) {
                                        tr.name = t;
                                    }
                                }
                                RenameTarget::GradeNode(cid, i) => {
                                    let n = if cid == 0 { self.grade_mut().and_then(|g| g.nodes.get_mut(i)) } else { self.tlm().clip_mut(cid).and_then(|c| c.grade.nodes.get_mut(i)) };
                                    if let Some(n) = n {
                                        n.label = t;
                                    }
                                }
                                RenameTarget::GradeGroup(id) => {
                                    if let Some(g) = self.project.ext.groups.iter_mut().find(|g| g.id == id) {
                                        g.name = t;
                                    }
                                }
                                RenameTarget::CompNode(cid, nid) => {
                                    if let Some(n) = self.tlm().clip_mut(cid).and_then(|c| c.comp.nodes.iter_mut().find(|n| n.id == nid)) {
                                        n.name = t;
                                    }
                                }
                                RenameTarget::Still(sid) => {
                                    if let Some(s) = self.project.stills.iter_mut().find(|s| s.id == sid) {
                                        s.name = t;
                                    }
                                }
                            }
                            self.label("Umbenennen");
                            keep = false;
                        }
                    });
                });
            }
            Dialog::Marker { frame, clip, name, note, color } => {
                win("Marker").show(ctx, |ui| {
                    egui::Grid::new("mk").num_columns(2).show(ui, |ui| {
                        ui.label("Position");
                        ui.label(fmt_tc(*frame, fps));
                        ui.end_row();
                        ui.label("Name");
                        ui.text_edit_singleline(name);
                        ui.end_row();
                        ui.label("Notiz");
                        ui.add(egui::TextEdit::multiline(note).desired_rows(3));
                        ui.end_row();
                        ui.label("Farbe");
                        ui.horizontal_wrapped(|ui| {
                            for c in ClipColor::ALL.iter().skip(1) {
                                let [r, g, b] = c.rgb();
                                if ui.add(egui::Button::new(RichText::new("■").color(Color32::from_rgb(r, g, b))).selected(*color == *c)).on_hover_text(c.name()).clicked() {
                                    *color = *c;
                                }
                            }
                        });
                        ui.end_row();
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Löschen").clicked() {
                            let f = *frame;
                            self.tlm().markers.retain(|m| m.frame != f);
                            self.label("Marker löschen");
                            keep = false;
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                        if ui.button(RichText::new("OK").strong()).clicked() {
                            let f = *frame;
                            let _ = clip;
                            if let Some(m) = self.tlm().markers.iter_mut().find(|m| m.frame == f) {
                                m.name = name.clone();
                                m.note = note.clone();
                                m.color = *color;
                            }
                            self.label("Marker bearbeiten");
                            keep = false;
                        }
                    });
                });
            }
            Dialog::Normalize { target_db } => {
                win("Audiopegel normalisieren").show(ctx, |ui| {
                    ui.label("Setzt die Lautstärke der ausgewählten Audioclips so, dass ihre Spitze den Zielpegel erreicht.");
                    ui.add(egui::Slider::new(target_db, -30.0..=0.0).text("Ziel-Spitzenpegel (dBFS)"));
                    ui.horizontal(|ui| {
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                        if ui.button(RichText::new("Normalisieren").strong()).clicked() {
                            let ids = self.target_clips();
                            let mut n = 0;
                            let mut waiting = 0;
                            for id in ids {
                                let Some(c) = self.tl().clip(id).cloned() else { continue };
                                let Some(m) = self.project.media(c.media).cloned() else { continue };
                                if self.tl().find_clip(id).map(|x| x.0) != Some(TrackKind::Audio) {
                                    continue;
                                }
                                match self.audio_cache.get(&m) {
                                    Some(buf) => {
                                        let a = (c.source_in * 100.0) as usize;
                                        let b = ((c.source_in + c.source_len(fps)) * 100.0) as usize;
                                        let peak = buf.peaks[a.min(buf.peaks.len())..b.min(buf.peaks.len())].iter().cloned().fold(0.0, f32::max);
                                        if peak > 0.0 {
                                            let g = *target_db - crate::audio::gain_to_db(peak);
                                            if let Some(x) = self.tlm().clip_mut(id) {
                                                x.volume_db = g.clamp(-60.0, 24.0);
                                            }
                                            n += 1;
                                        }
                                    }
                                    None => waiting += 1,
                                }
                            }
                            if n > 0 {
                                self.label("Normalisieren");
                            }
                            if waiting > 0 {
                                self.notify(format!("{n} Clip(s) normalisiert, {waiting} wird/werden noch geladen – bitte gleich erneut versuchen"));
                            } else if n == 0 {
                                self.notify("Bitte Audioclips in der Timeline auswählen");
                            } else {
                                self.notify(format!("{n} Clip(s) normalisiert"));
                            }
                            keep = false;
                        }
                    });
                });
            }
            Dialog::History => {
                win("Verlauf").default_size([360.0, 420.0]).show(ctx, |ui| {
                    ui.label(RichText::new("Klick auf einen Schritt springt dorthin zurück.").color(TXT_DIM));
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        let n = self.undo.len();
                        let mut target = None;
                        for (i, (l, _)) in self.undo.iter().enumerate() {
                            if ui.selectable_label(false, format!("{:3}. {l}", i + 1)).clicked() {
                                target = Some(i);
                            }
                        }
                        ui.label(RichText::new(format!("→ Aktueller Stand ({} Schritte)", n)).color(ACCENT));
                        for (l, _) in self.redo.iter().rev() {
                            ui.label(RichText::new(format!("   ↷ {l}")).color(TXT_DIM));
                        }
                        if let Some(t) = target {
                            for _ in t..n {
                                self.do_undo();
                            }
                        }
                    });
                    if ui.button("Schließen").clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::Console => {
                win("Meldungen").default_size([520.0, 360.0]).show(ctx, |ui| {
                    egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                        for l in &self.log {
                            ui.label(RichText::new(l).monospace().size(11.0));
                        }
                        if self.log.is_empty() {
                            ui.label(RichText::new("Keine Meldungen").color(TXT_DIM));
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Leeren").clicked() {
                            self.log.clear();
                        }
                        if ui.button("Schließen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Dialog::Message { title, text } => {
                win(title).show(ctx, |ui| {
                    ui.label(text.as_str());
                    if ui.button("OK").clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::ConfirmQuit => {
                win("Beenden").show(ctx, |ui| {
                    ui.label("Ungespeicherte Änderungen speichern?");
                    ui.horizontal(|ui| {
                        if ui.button("Speichern und beenden").clicked() {
                            self.save_project();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            keep = false;
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Dialog::QuickExport { preset, loud } => {
                let mut go = false;
                win("Schnell ausgeben").show(ctx, |ui| {
                    ui.label(RichText::new("Die ganze Timeline mit einer Voreinstellung ausgeben.").color(TXT_DIM));
                    for (i, p) in crate::pages_audio::PRESETS.iter().enumerate().skip(1) {
                        ui.radio_value(preset, i, p.0);
                    }
                    ui.checkbox(loud, "Lautheit auf −14 LUFS bringen (Streaming)");
                    ui.horizontal(|ui| {
                        if ui.button(RichText::new("Exportieren …").strong()).clicked() {
                            go = true;
                        }
                        if ui.button("Abbrechen").clicked() {
                            keep = false;
                        }
                    });
                });
                if go {
                    keep = false;
                    let (p, l) = (*preset, *loud);
                    self.quick_export(p, l);
                }
            }
            Dialog::About => {
                win("Über Schnittwerk").show(ctx, |ui| {
                    ui.label(RichText::new("◈ Schnittwerk").size(22.0).strong());
                    ui.label("Schnitt, Farbe, Effekte, Ton und Ausgabe in einem Programm.");
                    ui.label(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).color(TXT_DIM));
                    ui.label(RichText::new(format!("FFmpeg: {}", if crate::ffmpeg_get::works() { "gefunden" } else { "nicht gefunden" })).color(TXT_DIM));
                    ui.label(RichText::new(format!("Tonausgabe: {}", self.engine.device_name)).color(TXT_DIM));
                    if ui.button("OK").clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::Manual { section } => {
                win("Handbuch").default_size([720.0, 500.0]).show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(150.0);
                            for (i, t) in MANUAL.iter().enumerate() {
                                ui.selectable_value(section, i, t.0);
                            }
                        });
                        ui.separator();
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            ui.label(RichText::new(MANUAL[*section].0).size(16.0).strong());
                            ui.label(MANUAL[*section].1);
                        });
                    });
                    if ui.button("Schließen").clicked() {
                        keep = false;
                    }
                });
            }
        }
        if keep && self.dialog.is_none() {
            self.dialog = Some(d);
        }
    }
}

const MANUAL: &[(&str, &str)] = &[
    (
        "Überblick",
        "Schnittwerk ist in acht Seiten aufgeteilt, die unten in der Leiste gewechselt werden (Umschalt+2 … Umschalt+8):\n\n• Medien – Dateien suchen, importieren, sichten, In/Out setzen, Metadaten pflegen.\n• Foto – Standbilder sichten und bearbeiten.\n• Schnitt – schneller Schnitt mit Übersichts- und Detail-Timeline.\n• Edit – klassischer Schnitt mit Quell- und Timeline-Viewer, Effektbibliothek, Inspektor.\n• Effekte – Knoten-Komposition pro Clip (Text, Masken, Unschärfe, Zusammenführen …).\n• Farbe – Farbkorrektur mit Nodes, Farbrädern, Kurven, Qualifier, Fenstern, LUTs und Scopes.\n• Ton – große Wellenformen, Mischpult mit EQ, Kompressor, Panorama, Aufnahme.\n• Ausgabe – Render-Einstellungen, Voreinstellungen und Renderwarteschlange.\n\nProjekte werden automatisch gespeichert (Einstellungen → Benutzer).",
    ),
    (
        "Medien",
        "Links: Medienspeicher (Laufwerke, Ordner, Favoriten). Doppelklick auf eine Datei importiert sie, „Alle importieren“ holt den ganzen Ordner.\nDateien können auch direkt aus dem Explorer ins Fenster gezogen werden.\nUnten: Bins und Media Pool. Klick zeigt den Clip im Viewer; I/O setzen In- und Out-Punkt.\nRechtsklick auf Clips: Umbenennen, Clipfarbe, In Bin verschieben, Flagge, Neue Timeline mit Auswahl.",
    ),
    (
        "Schneiden",
        "Clips aus dem Media Pool in die Timeline ziehen oder mit F9 (Einschieben), F10 (Überschreiben), F11 (Austauschen), F12 (Auf freie Spur darüber legen), Umschalt+F12 (Hinten anhängen) einsetzen.\n\nWerkzeuge: A Auswahl, T Kürzen mit Aufrücken, W Kürzen nach Mausposition, B Schere.\nStrg+B teilt am Playhead, Rücktaste löscht mit Lücke, Entf löscht mit Ripple.\nKanten ziehen = trimmen, obere Ecken ziehen = Blenden, Übergänge über Rechtsklick oder Effektbibliothek.\nN schaltet Einrasten, Strg+Umschalt+L die verknüpfte Auswahl.\nJ/K/L spulen, Leertaste spielt, Pfeiltasten gehen bildweise, ↑/↓ von Schnitt zu Schnitt, M setzt Marker.",
    ),
    (
        "Farbe",
        "Der Clip unter dem Playhead wird bearbeitet. Jeder Clip hat eine Kette aus Nodes (Alt+S fügt einen hinzu).\nFarbräder: Lift (Schatten), Gamma (Mitteltöne), Gain (Lichter), Offset (alles). Puck ziehen = Farbe, Leiste darunter = Helligkeit, Umschalt = fein.\nTipp: Helligkeit über Gamma anheben, Gain niedrig halten, damit Gesichter nicht zu hell werden.\nKurven, Qualifier (Farbbereich auswählen), Fenster (Kreis/Rechteck/Linear), Weichzeichner, Rauschminderung, RGB-Mixer und LUTs (.cube oder eingebaut, z. B. S-Log3 → Rec.709).\nStandbild aufnehmen speichert den Grade in der Galerie; Doppelklick wendet ihn an. „=“ übernimmt den Grade des vorherigen Clips.\nScopes: Waveform, Parade, Vektorskop, Histogramm.",
    ),
    (
        "Effekte",
        "Jeder Videoclip hat eine Knoten-Komposition: MediaIn → … → MediaOut.\nKnoten über die Leiste oder Rechtsklick hinzufügen, Ausgang (orange) auf einen Eingang ziehen, um zu verbinden. Klick auf einen belegten Eingang trennt ihn.\nDoppelklick auf einen Knoten zeigt sein Ergebnis im Viewer.",
    ),
    (
        "Ton",
        "Im Mischpult je Spur: EQ (Tief/Mitte/Hoch), Dynamik (Kompressor), Panorama, Fader, Stumm (M), Solo (S), Aufnahme (R).\nDie weiße Linie im Audioclip regelt die Clip-Lautstärke; obere Ecken ziehen = Ein-/Ausblenden.\nAufnehmen: Spur mit R scharf schalten, dann „● Aufnehmen“ (Alt+Leertaste).",
    ),
    (
        "Ausgabe",
        "Links eine Voreinstellung wählen (z. B. YouTube 1080p, H.264 Master, ProRes), Dateiname und Speicherort festlegen, dann „Zur Renderwarteschlange hinzufügen“.\nRechts „Alle rendern“ starten; Fortschritt, Restzeit und „Rendern stoppen“ werden angezeigt.\nRenderbereich: ganze Timeline oder nur zwischen In und Out.\nRegister „Datei“: als eine Datei oder als einzelne Clips ausgeben, Untertitel einbrennen oder als SRT mitgeben, Timecode und Clipname für Abnahme-Versionen einblenden.\nRegister „Audio“: Lautheit auf −14, −16 oder −23 LUFS bringen (zweistufige Messung).",
    ),
    (
        "Mehrkamera",
        "Ton-Sync: zwei oder mehr Clips in der Timeline auswählen (z. B. Kamera und externer Recorder), dann Material → Kameras zusammenführen → „Clips über den Ton ausrichten“ (Strg+Alt+S). Die Clips werden über den Ton aufeinander ausgerichtet.\n\nMehrkamera-Clip: im Media Pool die Kamera-Clips (und ggf. den Recorder-Ton) auswählen, Rechtsklick → „Mehrkamera-Clip aus Auswahl erstellen“. Die Kameras werden über den Ton synchronisiert und als ein Clip am Playhead eingefügt; der Ton der Referenz liegt darunter.\n\nSchneiden: Auf der Edit-Seite zeigt der linke Viewer alle Winkel. Klick auf einen Winkel oder die Tasten 1–9 schneiden am Playhead auf diesen Winkel – auch während der Wiedergabe. Alt+1–9 (oder Alt+Klick) wechselt den Winkel ohne Schnitt. Der Clip zeigt „W1“, „W2“ … in der Timeline.",
    ),
    (
        "Animation",
        "Im Inspektor hat jeder Wert für Zoom, Position, Drehung, Beschneiden, Deckkraft und Pegel eine Raute ◇. Klick setzt am Playhead einen Keyframe; ab dann setzt jede Änderung am Playhead einen weiteren. ◂ ▸ springen zwischen Keyframes, „weich“ macht den Übergang sanft. Eine gefüllte Raute ◆ entfernt den Keyframe.\n„Dynamischer Zoom“ erzeugt ein langsames Hineinzoomen über den ganzen Clip.\nLautstärke: Alt+Klick auf die Lautstärkelinie eines Audioclips setzt Keyframes, die Punkte lassen sich ziehen.",
    ),
    (
        "Untertitel",
        "Spuren → Untertitel → „Untertitel-Fenster“ (oder „▭ Untertitel“ oben auf der Edit-Seite). „+ Am Playhead“ (Strg+Alt+T) legt einen Untertitel an; Anfang/Ende per Ziehen, Eingabe oder ⇤ ⇥ (auf Playhead). SRT-Dateien lassen sich importieren und exportieren. Schrift, Größe, Höhe und Hintergrund gelten für die ganze Timeline. Untertitel erscheinen als gelbe Balken unter dem Lineal.",
    ),
    (
        "Werkzeuge",
        "Medien klonen (Menü „Material“ oder „⧉ Klonen“ auf der Medien-Seite): Kamerakarte gleichzeitig auf mehrere Platten kopieren, jede Kopie wird per Prüfsumme kontrolliert; in jedem Ziel liegt ein Klonbericht.\nArbeitskopien (Material → Arbeitskopien oder Rechtsklick im Media Pool): kleine Arbeitskopien für flüssige Wiedergabe von 4K-Material. Gerendert wird immer vom Original.\nClip → Lage im Bild: verwackelte Aufnahmen beruhigen. Ton → Rauschen mindern (leicht/stark): Rauschen in Interviews mindern. Das Ergebnis wird als neue Datei angelegt, das Original bleibt erhalten.\nFarbe: Clips mit Strg+Klick in der Clipleiste auswählen, Rechtsklick auf den Referenzclip → „Ausgewählte Clips an diesen angleichen“. „Automatische Balance“ (Alt+B) entfernt Farbstiche. Beides legt einen eigenen Node an.",
    ),
];
