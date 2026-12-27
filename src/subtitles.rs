//! Subtitle panel: list editor, style, SRT import/export.
use crate::app::*;
use crate::model::*;
use crate::widgets::*;
use egui::{RichText, Ui};

impl App {
    pub fn subtitle_panel(&mut self, ui: &mut Ui) {
        panel_title(ui, "Untertitel");
        let fps = self.fps();
        let ph = self.tl().playhead;
        let stc = self.tl().start_tc;
        let mut changed = false;
        let mut seek = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("＋ Am Playhead").on_hover_text("Neuen Untertitel (3 s) am Playhead anlegen").clicked() {
                self.queue.push(crate::actions::Action::AddSubtitle);
            }
            if ui.button("SRT importieren …").clicked() {
                self.queue.push(crate::actions::Action::ImportSrt);
            }
            if ui.button("SRT exportieren …").clicked() {
                self.queue.push(crate::actions::Action::ExportSrt);
            }
        });
        let tl = self.tlm();
        ui.horizontal(|ui| {
            changed |= ui.checkbox(&mut tl.sub_style.show, "Im Viewer zeigen").changed();
            changed |= ui.checkbox(&mut tl.sub_style.background, "Hintergrund").changed();
            changed |= ui.checkbox(&mut tl.sub_style.bold, "Fett").changed();
        });
        ui.horizontal(|ui| {
            ui.label("Größe");
            changed |= ui.add(egui::Slider::new(&mut tl.sub_style.size, 0.02..=0.12).show_value(false)).changed();
            ui.label("Höhe");
            changed |= ui.add(egui::Slider::new(&mut tl.sub_style.pos_y, 0.05..=0.95).show_value(false)).changed();
        });
        ui.horizontal(|ui| {
            ui.label("Schrift");
            changed |= color_edit_u8(ui, &mut tl.sub_style.color);
            ui.label("Hintergrund");
            changed |= color_edit_u8(ui, &mut tl.sub_style.bg_color);
        });
        ui.separator();
        let mut remove = None;
        tl.subtitles.sort_by_key(|s| s.start);
        let n = tl.subtitles.len();
        egui::ScrollArea::vertical().id_salt("subs").show(ui, |ui| {
            if n == 0 {
                ui.label(RichText::new("Noch keine Untertitel. „＋ Am Playhead“ oder eine SRT-Datei importieren.").color(TXT_DIM).size(11.0));
            }
            for (i, s) in tl.subtitles.iter_mut().enumerate() {
                let active = ph >= s.start && ph < s.end;
                egui::Frame::new().fill(if active { BG3 } else { BG2 }).corner_radius(3.0).inner_margin(4).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.small_button(format!("{}", i + 1)).on_hover_text("Zum Untertitel springen").clicked() {
                            seek = Some(s.start);
                        }
                        let mut a = s.start;
                        let mut b = s.end;
                        if ui.add(egui::DragValue::new(&mut a).custom_formatter(|v, _| fmt_tc(v as i64 + stc, fps)).custom_parser(|t| parse_tc(t, fps).map(|v| (v - stc) as f64))).on_hover_text("Anfang").changed() {
                            s.start = a.max(0).min(s.end - 1);
                            changed = true;
                        }
                        ui.label("→");
                        if ui.add(egui::DragValue::new(&mut b).custom_formatter(|v, _| fmt_tc(v as i64 + stc, fps)).custom_parser(|t| parse_tc(t, fps).map(|v| (v - stc) as f64))).on_hover_text("Ende").changed() {
                            s.end = b.max(s.start + 1);
                            changed = true;
                        }
                        if ui.small_button("⇤").on_hover_text("Anfang auf Playhead").clicked() {
                            s.start = ph.min(s.end - 1);
                            changed = true;
                        }
                        if ui.small_button("⇥").on_hover_text("Ende auf Playhead").clicked() {
                            s.end = ph.max(s.start + 1);
                            changed = true;
                        }
                        if ui.small_button("🗑").on_hover_text("Untertitel löschen").clicked() {
                            remove = Some(i);
                        }
                    });
                    changed |= ui.add(egui::TextEdit::multiline(&mut s.text).desired_rows(2).desired_width(f32::INFINITY)).changed();
                });
            }
        });
        if let Some(i) = remove {
            tl.subtitles.remove(i);
            changed = true;
        }
        if changed {
            self.label("Untertitel");
        }
        if let Some(f) = seek {
            self.seek(f);
        }
    }

    pub fn add_subtitle(&mut self) {
        let fps = self.fps();
        let id = self.project.id();
        let tl = self.tlm();
        let start = tl.playhead;
        let next = tl.subtitles.iter().filter(|s| s.start > start).map(|s| s.start).min().unwrap_or(i64::MAX);
        let end = (start + (3.0 * fps) as i64).min(next).max(start + 1);
        tl.subtitles.push(Subtitle { id, start, end, text: "Untertitel".into() });
        tl.subtitles.sort_by_key(|s| s.start);
        self.show_subtitles = true;
        self.label("Untertitel hinzufügen");
        self.notify("Untertitel angelegt – Text im Untertitel-Fenster bearbeiten");
    }

    pub fn import_srt(&mut self) {
        let Some(p) = rfd::FileDialog::new().add_filter("Untertitel (SRT)", &["srt"]).pick_file() else {
            self.notify("Import abgebrochen");
            return;
        };
        let text = match std::fs::read(&p) {
            Ok(b) => String::from_utf8(b.clone()).unwrap_or_else(|_| b.iter().map(|&c| c as char).collect()),
            Err(e) => {
                self.notify(format!("Datei nicht lesbar: {e}"));
                return;
            }
        };
        let items = parse_srt(&text);
        if items.is_empty() {
            self.notify("Keine Untertitel in der Datei gefunden");
            return;
        }
        let fps = self.fps();
        let n = items.len();
        for (a, b, t) in items {
            let id = self.project.id();
            self.tlm().subtitles.push(Subtitle { id, start: (a * fps).round() as i64, end: ((b * fps).round() as i64).max((a * fps).round() as i64 + 1), text: t });
        }
        self.tlm().subtitles.sort_by_key(|s| s.start);
        self.show_subtitles = true;
        self.label("SRT importieren");
        self.notify(format!("{n} Untertitel importiert"));
    }

    pub fn export_srt(&mut self) {
        if self.tl().subtitles.is_empty() {
            self.notify("Diese Timeline hat keine Untertitel");
            return;
        }
        let name = format!("{}.srt", self.tl().name);
        let Some(p) = rfd::FileDialog::new().add_filter("Untertitel (SRT)", &["srt"]).set_file_name(&name).save_file() else {
            self.notify("Export abgebrochen");
            return;
        };
        let fps = self.fps();
        let end = self.tl().end().max(self.tl().subtitles.iter().map(|s| s.end).max().unwrap_or(0));
        let srt = subtitles_to_srt(&self.tl().subtitles, fps, 0, end);
        match std::fs::write(&p, srt) {
            Ok(()) => self.notify(format!("Untertitel gespeichert: {}", p.display())),
            Err(e) => self.notify(format!("Speichern fehlgeschlagen: {e}")),
        }
    }
}
