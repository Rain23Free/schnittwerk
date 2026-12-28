//! Color page and the compositing (Effekte) page.
use crate::actions::Action;
use crate::app::*;
use crate::model::*;
use crate::render::{RenderOpts, Renderer, ViewerSources};
use crate::timeline_ui::TlCfg;
use crate::widgets::*;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};

/// name and number (fixed, used by `palette_ui`) in the order of the tabs
const PALETTES: [(&str, usize); 14] = [
    ("Farbräder", 0),
    ("Balken", 1),
    ("Log-Räder", 10),
    ("Zonen", 11),
    ("Kurven", 2),
    ("Farbton-Kurven", 9),
    ("Qualifier", 3),
    ("Fenster", 4),
    ("Weichz./Schärfe", 5),
    ("Rauschminderung", 6),
    ("RGB-Mixer", 7),
    ("Farbraum", 12),
    ("KI-Maske", 13),
    ("Größe", 8),
];

impl App {
    pub fn page_color(&mut self, ui: &mut Ui) {
        let total_h = ui.available_height();
        self.bottom_split(ui, "color_palettes", 0.36, 260.0, BG1, |this, ui| {
            ui.horizontal_wrapped(|ui| {
                for (p, i) in PALETTES {
                    if ui.selectable_label(this.color.palette == i, RichText::new(p).size(11.5)).clicked() {
                        this.color.palette = i;
                    }
                }
            });
            ui.separator();
            if this.color.show_scope {
                egui::SidePanel::right("color_scope").resizable(true).default_width(380.0).width_range(80.0..=(380.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
                    panel_title(ui, "Scopes");
                    let sz = vec2(ui.available_width(), (ui.available_height() - 26.0).max(100.0));
                    this.scope_ui(ui, sz);
                });
            }
            egui::CentralPanel::default().frame(egui::Frame::new().fill(BG1).inner_margin(6)).show_inside(ui, |ui| {
                let h = ui.available_height();
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("palette_h"), h));
                egui::ScrollArea::both().id_salt("palette").show(ui, |ui| this.palette_ui(ui));
            });
        });
        egui::TopBottomPanel::bottom("color_clips").resizable(false).exact_height(150.0).frame(egui::Frame::new().fill(BG1)).show_inside(ui, |ui| {
            self.clip_strip(ui);
            ui.allocate_ui(vec2(ui.available_width(), ui.available_height()), |ui| {
                self.timeline_ui(ui, &TlCfg { id: "color_tl", video: true, audio: false, header_w: 40.0, scale_h: 0.4, fit: true, edit: false, big_wave: false });
            });
        });
        egui::SidePanel::left("color_left").resizable(true).default_width(240.0).width_range(80.0..=(240.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| match self.color.left_tab {
            0 => self.gallery(ui),
            1 => self.lut_browser(ui),
            _ => self.media_pool(ui, true),
        });
        egui::SidePanel::right("color_nodes").resizable(true).default_width(380.0).width_range(80.0..=(380.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
            self.grade_nodes(ui);
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG0).inner_margin(4)).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                let cid = self.color_clip();
                let name = cid.and_then(|c| self.tl().clip(c)).map(|c| c.name.clone()).unwrap_or_else(|| "Kein Clip".into());
                ui.label(RichText::new(name).color(TXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let on = self.color.split;
                    if ui.selectable_label(on, "◧ Vorher/Nachher").clicked() {
                        self.color.split = !on;
                    }
                    if ui.button("⊙ Standbild").on_hover_text("Standbild aufnehmen").clicked() {
                        self.queue.push(Action::GrabStill);
                    }
                    let byp = self.tl().all_clips().any(|c| c.grade.bypass);
                    if ui.selectable_label(byp, "⊘ Umgehen").on_hover_text("Ohne Farbkorrektur zeigen (Umschalt+D)").clicked() {
                        self.queue.push(Action::BypassGrades);
                    }
                    let hl = self.color_clip().and_then(|_| self.grade_ref()).and_then(|g| g.nodes.get(self.color.node)).map(|n| n.qualifier.show_matte).unwrap_or(false);
                    if ui.selectable_label(hl, "◩ Matte").on_hover_text("Qualifier-Matte anzeigen (Umschalt+H)").clicked() {
                        self.queue.push(Action::ToggleMatte);
                    }
                });
            });
            self.timeline_viewer_panel(ui, "color_view");
        });
    }

    fn clip_strip(&mut self, ui: &mut Ui) {
        let fps = self.fps();
        let clips: Vec<Clip> = self.tl().video_clips_ordered().into_iter().cloned().collect();
        let cur = self.color_clip();
        let ctx = ui.ctx().clone();
        egui::ScrollArea::horizontal().id_salt("clipstrip").max_height(84.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, c) in clips.iter().enumerate() {
                    let (rect, r) = ui.allocate_exact_size(vec2(104.0, 76.0), Sense::click());
                    let p = ui.painter_at(rect);
                    let on = cur == Some(c.id);
                    p.rect_filled(rect, 3.0, if on { BG3 } else { BG2 });
                    if on {
                        p.rect_stroke(rect, 3.0, Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
                    }
                    p.text(rect.left_top() + vec2(4.0, 2.0), Align2::LEFT_TOP, format!("{:02}", i + 1), FontId::proportional(10.0), TXT_DIM);
                    p.text(rect.right_top() + vec2(-4.0, 2.0), Align2::RIGHT_TOP, fmt_tc(c.start, fps), FontId::monospace(9.0), TXT_DIM);
                    let ir = Rect::from_min_size(rect.min + vec2(4.0, 14.0), vec2(96.0, 46.0));
                    p.rect_filled(ir, 0.0, Color32::BLACK);
                    if let Some(m) = self.project.media(c.media).cloned() {
                        if let Some(t) = self.thumb(&ctx, &m) {
                            p.image(t, crate::viewer::fit_rect(ir, 16.0 / 9.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                    }
                    let name: String = c.name.chars().take(16).collect();
                    p.text(pos2(rect.left() + 4.0, rect.bottom() - 8.0), Align2::LEFT_CENTER, name, FontId::proportional(9.5), TXT);
                    if !c.grade.is_identity() {
                        p.circle_filled(pos2(rect.right() - 8.0, rect.bottom() - 8.0), 3.0, ACCENT);
                    }
                    if r.clicked() {
                        if ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                            if !self.sel.remove(&c.id) {
                                self.sel.insert(c.id);
                            }
                        } else {
                            self.sel.clear();
                            self.sel.insert(c.id);
                            self.seek(c.start);
                            self.color.node = 0;
                        }
                    }
                    if self.sel.contains(&c.id) && cur != Some(c.id) {
                        p.rect_stroke(rect, 3.0, egui::Stroke::new(1.5, ACCENT.gamma_multiply(0.6)), egui::StrokeKind::Inside);
                    }
                    let cid = c.id;
                    r.context_menu(|ui| {
                        let others = self.sel.iter().filter(|x| **x != cid).count();
                        if ui.add_enabled(others > 0, egui::Button::new(format!("Ausgewählte Clips an diesen angleichen ({others})"))).on_disabled_hover_text("Erst andere Clips mit Strg+Klick auswählen").on_hover_text("Farbe und Kontrast der ausgewählten Clips an diesen Referenzclip anpassen").clicked() {
                            self.shot_match_to(cid);
                            ui.close();
                        }
                        if ui.button("Automatische Balance").clicked() {
                            if !self.sel.contains(&cid) {
                                self.sel.clear();
                                self.sel.insert(cid);
                            }
                            self.auto_balance();
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Grade zurücksetzen").clicked() {
                            if let Some(c) = self.tlm().clip_mut(cid) {
                                c.set_grade(Grade::default());
                            }
                            self.label("Grade zurücksetzen");
                            ui.close();
                        }
                        if ui.button("Grade kopieren").clicked() {
                            self.grade_clipboard = self.tl().clip(cid).map(|c| c.grade.clone());
                            ui.close();
                        }
                        if ui.button("Grade einfügen").clicked() {
                            if let Some(g) = self.grade_clipboard.clone() {
                                if let Some(c) = self.tlm().clip_mut(cid) {
                                    c.set_grade(g);
                                }
                                self.label("Grade einfügen");
                            }
                            ui.close();
                        }
                        if ui.button("Grade auf alle Clips übertragen").clicked() {
                            if let Some(g) = self.tl().clip(cid).map(|c| c.grade.clone()) {
                                for t in self.tlm().video.iter_mut() {
                                    for c in t.clips.iter_mut() {
                                        c.set_grade(g.clone());
                                    }
                                }
                                self.label("Grade übertragen");
                            }
                            ui.close();
                        }
                    });
                }
                if clips.is_empty() {
                    ui.label(RichText::new("Keine Videoclips in der Timeline").color(TXT_DIM));
                }
            });
        });
    }

    fn gallery(&mut self, ui: &mut Ui) {
        panel_title(ui, "Galerie");
        if ui.button("⊙ Standbild aufnehmen").clicked() {
            self.queue.push(Action::GrabStill);
        }
        let ctx = ui.ctx().clone();
        let stills = self.project.stills.clone();
        egui::ScrollArea::vertical().id_salt("gallery").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for s in stills {
                    let (rect, r) = ui.allocate_exact_size(vec2(104.0, 74.0), Sense::click_and_drag());
                    let p = ui.painter_at(rect);
                    p.rect_filled(rect, 3.0, BG2);
                    let rgba: Vec<u8> = s.thumb_rgb.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect();
                    if rgba.len() == (s.tw * s.th * 4) as usize {
                        let id = self.tex_from(&ctx, &format!("still{}", s.id), s.id, s.tw as usize, s.th as usize, &rgba);
                        p.image(id, Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(96.0, 54.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    p.text(pos2(rect.left() + 4.0, rect.bottom() - 7.0), Align2::LEFT_CENTER, &s.name, FontId::proportional(9.5), TXT);
                    if self.x.sel_still == Some(s.id) {
                        p.rect_stroke(rect, 3.0, egui::Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
                    }
                    if r.clicked() {
                        self.x.sel_still = Some(s.id);
                    }
                    if r.drag_started() {
                        egui::DragAndDrop::set_payload(&ctx, DragItem::Still(s.id));
                    }
                    if r.double_clicked() {
                        if let Some(cid) = self.color_clip() {
                            if let Some(c) = self.tlm().clip_mut(cid) {
                                c.set_grade(s.grade.clone());
                            }
                            self.label("Grade aus Galerie");
                            self.notify(format!("Grade „{}“ angewendet", s.name));
                        }
                    }
                    let sid = s.id;
                    r.on_hover_text("Doppelklick: Grade auf aktuellen Clip anwenden").context_menu(|ui| {
                        if ui.button("Grade anwenden").clicked() {
                            if let Some(cid) = self.color_clip() {
                                if let Some(c) = self.tlm().clip_mut(cid) {
                                    c.set_grade(s.grade.clone());
                                }
                                self.label("Grade aus Galerie");
                            }
                            ui.close();
                        }
                        if ui.button("Auf ausgewählte Clips anwenden").clicked() {
                            for id in self.sel.clone() {
                                if let Some(c) = self.tlm().clip_mut(id) {
                                    c.set_grade(s.grade.clone());
                                }
                            }
                            self.label("Grade aus Galerie");
                            ui.close();
                        }
                        if ui.button("Umbenennen").clicked() {
                            self.dialog = Some(Dialog::Rename { what: RenameTarget::Still(sid), text: s.name.clone() });
                            ui.close();
                        }
                        if ui.button("Löschen").clicked() {
                            self.project.stills.retain(|x| x.id != sid);
                            self.label("Standbild löschen");
                            ui.close();
                        }
                    });
                }
            });
            if self.project.stills.is_empty() {
                ui.label(RichText::new("Noch keine Standbilder. Mit „Standbild aufnehmen“ speichern Sie den Grade des aktuellen Clips.").size(11.0).color(TXT_DIM));
            }
        });
    }

    fn lut_browser(&mut self, ui: &mut Ui) {
        panel_title(ui, "LUTs");
        ui.add(egui::TextEdit::singleline(&mut self.color.lut_search).hint_text("🔍 Suchen").desired_width(f32::INFINITY));
        if ui.button("📂 LUT-Datei (.cube) anwenden …").clicked() {
            self.queue.push(Action::ApplyLut);
        }
        let cur = self.color_clip().and_then(|c| self.tl().clip(c)).and_then(|c| c.grade.nodes.get(self.color.node)).and_then(|n| n.lut.clone());
        ui.label(RichText::new(format!("Node {}: {}", self.color.node + 1, cur.as_deref().map(|l| l.trim_start_matches("builtin:")).map(|l| std::path::Path::new(l).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or(l.into())).unwrap_or("keine LUT".into()))).size(11.0).color(TXT_DIM));
        if cur.is_some() && ui.button("LUT entfernen").clicked() {
            self.set_lut(None);
        }
        ui.separator();
        let q = self.color.lut_search.to_lowercase();
        egui::ScrollArea::vertical().id_salt("luts").show(ui, |ui| {
            ui.label(RichText::new("Eingebaut").size(11.0).color(TXT_DIM));
            for l in crate::color::BUILTIN_LUTS {
                let n = l.trim_start_matches("builtin:");
                if !q.is_empty() && !n.to_lowercase().contains(&q) {
                    continue;
                }
                if ui.selectable_label(cur.as_deref() == Some(*l), n).clicked() {
                    self.set_lut(Some(l.to_string()));
                }
            }
            // LUTs already used in the project
            let mut used: Vec<String> = self.tl().all_clips().flat_map(|c| c.grade.nodes.iter().filter_map(|n| n.lut.clone())).filter(|l| !l.starts_with("builtin:")).collect();
            used.sort();
            used.dedup();
            if !used.is_empty() {
                ui.label(RichText::new("Im Projekt verwendet").size(11.0).color(TXT_DIM));
                for l in used {
                    let n = std::path::Path::new(&l).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or(l.clone());
                    if !q.is_empty() && !n.to_lowercase().contains(&q) {
                        continue;
                    }
                    if ui.selectable_label(cur.as_deref() == Some(l.as_str()), n).on_hover_text(&l).clicked() {
                        self.set_lut(Some(l.clone()));
                    }
                }
            }
        });
    }

    fn grade_nodes(&mut self, ui: &mut Ui) {
        panel_title(ui, "Nodes");
        self.grade_target_bar(ui);
        let Some(grade) = self.grade_ref().cloned() else {
            ui.label(RichText::new(self.grade_missing()).color(TXT_DIM));
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button("+ Seriell").on_hover_text("Alt+S").clicked() {
                self.queue.push(Action::AddSerialNode);
            }
            if ui.button("+ Davor").on_hover_text("Umschalt+S").clicked() {
                self.queue.push(Action::AddNodeBefore);
            }
            if ui.button("+ Parallel").on_hover_text("Alt+P – bekommt dasselbe Bild wie der Node daneben, beide Änderungen werden addiert").clicked() {
                self.queue.push(Action::AddParallelNode);
            }
            if ui.button("+ Ebene").on_hover_text("Alt+E – bekommt dasselbe Bild wie der Node daneben und liegt mit seiner Maske darüber").clicked() {
                self.queue.push(Action::AddLayerNode);
            }
            if ui.button("🗑").on_hover_text("Node löschen").clicked() {
                self.queue.push(Action::DeleteGradeNode);
            }
            if ui.button("↺").on_hover_text("Node zurücksetzen").clicked() {
                self.queue.push(Action::ResetGradeNode);
            }
        });
        if self.color.node >= grade.nodes.len() {
            self.color.node = grade.nodes.len().saturating_sub(1);
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), (ui.available_height() - 4.0).max(120.0)), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::from_rgb(26, 26, 29));
        // grid
        let mut gx = rect.left();
        while gx < rect.right() {
            p.line_segment([pos2(gx, rect.top()), pos2(gx, rect.bottom())], Stroke::new(1.0, Color32::from_gray(32)));
            gx += 24.0;
        }
        let n = grade.nodes.len();
        let (nw, nh, gap) = (74.0f32, 54.0f32, 26.0f32);
        // one stage = a serial node and the parallel/layer nodes next to it (drawn below each other)
        let mut stages: Vec<Vec<usize>> = vec![];
        for (i, nd) in grade.nodes.iter().enumerate() {
            match stages.last_mut() {
                Some(s) if nd.x.mix != NodeMix::Serial => s.push(i),
                _ => stages.push(vec![i]),
            }
        }
        let per_row = (((rect.width() - 60.0) / (nw + gap)) as usize).max(1);
        let mut pos = vec![pos2(0.0, 0.0); n];
        let (mut y, mut col, mut deep) = (rect.top() + 30.0, 0, 1);
        for s in &stages {
            if col == per_row {
                y += deep as f32 * (nh + 14.0) + 20.0;
                (col, deep) = (0, 1);
            }
            for (k, i) in s.iter().enumerate() {
                pos[*i] = pos2(rect.left() + 34.0 + col as f32 * (nw + gap), y + k as f32 * (nh + 14.0));
            }
            deep = deep.max(s.len());
            col += 1;
        }
        // source / output dots
        let src = pos2(rect.left() + 14.0, rect.top() + 30.0 + nh / 2.0);
        p.circle_filled(src, 6.0, Color32::from_rgb(110, 200, 120));
        let line = Stroke::new(1.5, Color32::from_gray(150));
        let mut prev = src;
        for s in &stages {
            let join = pos2(pos[s[0]].x + nw + gap * 0.5, pos[s[0]].y + nh / 2.0);
            for i in s {
                let r = Rect::from_min_size(pos[*i], vec2(nw, nh));
                p.line_segment([prev, r.left_center()], line);
                if s.len() > 1 {
                    p.line_segment([r.right_center(), join], line);
                }
            }
            if s.len() > 1 {
                let add = s[1..].iter().all(|i| grade.nodes[*i].x.mix == NodeMix::Parallel);
                p.circle_filled(join, 7.0, Color32::from_rgb(70, 90, 120));
                p.text(join, Align2::CENTER_CENTER, if add { "+" } else { "≡" }, FontId::proportional(11.0), Color32::WHITE);
                prev = join;
            } else {
                prev = Rect::from_min_size(pos[s[0]], vec2(nw, nh)).right_center();
            }
        }
        for i in 0..n {
            let r = Rect::from_min_size(pos[i], vec2(nw, nh));
            let node = &grade.nodes[i];
            let on = self.color.node == i;
            p.rect_filled(r, 4.0, if node.enabled { Color32::from_rgb(56, 56, 62) } else { Color32::from_rgb(40, 34, 34) });
            p.rect_stroke(r, 4.0, Stroke::new(if on { 2.0 } else { 1.0 }, if on { ACCENT } else { Color32::from_gray(90) }), egui::StrokeKind::Inside);
            p.text(r.left_top() + vec2(5.0, 3.0), Align2::LEFT_TOP, &node.label, FontId::proportional(11.0), if node.enabled { TXT } else { TXT_DIM });
            let mut icons = String::new();
            if !node.is_identity() {
                icons += "◐";
            }
            if node.window.enabled {
                icons += "○";
            }
            if node.qualifier.enabled {
                icons += "✎";
            }
            if node.lut.is_some() {
                icons += "▦";
            }
            if node.blur > 0.0 || node.sharpen > 0.0 || node.noise_reduction > 0.0 {
                icons += "≈";
            }
            p.text(r.center() + vec2(0.0, 6.0), Align2::CENTER_CENTER, icons, FontId::proportional(13.0), ACCENT);
            if !node.enabled {
                p.line_segment([r.left_top(), r.right_bottom()], Stroke::new(1.0, Color32::from_rgb(200, 80, 80)));
            }
            p.circle_filled(r.left_center(), 3.5, Color32::from_rgb(110, 200, 120));
            p.circle_filled(r.right_center(), 3.5, Color32::from_rgb(110, 200, 120));
            let resp = ui.interact(r, ui.id().with(("gnode", i)), Sense::click());
            if resp.clicked() {
                self.color.node = i;
            }
            if resp.double_clicked() {
                self.color.node = i;
                self.queue.push(Action::ToggleGradeNode);
            }
            resp.context_menu(|ui| {
                self.color.node = i;
                self.mi(ui, Action::AddSerialNode);
                self.mi(ui, Action::AddNodeBefore);
                self.mi(ui, Action::AddParallelNode);
                self.mi(ui, Action::AddLayerNode);
                if i > 0 {
                    ui.menu_button("Verbindung zum Node davor", |ui| {
                        for (m, t) in [(NodeMix::Serial, "Nacheinander (seriell)"), (NodeMix::Parallel, "Nebeneinander, Änderungen addieren"), (NodeMix::Layer, "Nebeneinander, als Ebene darüber")] {
                            if ui.selectable_label(grade.nodes[i].x.mix == m, t).clicked() {
                                if let Some(n) = self.grade_mut().and_then(|g| g.nodes.get_mut(i)) {
                                    n.x.mix = m;
                                }
                                self.label("Node-Verbindung");
                                ui.close();
                            }
                        }
                    });
                }
                self.mi(ui, Action::ToggleGradeNode);
                self.mi(ui, Action::ResetGradeNode);
                self.mi(ui, Action::DeleteGradeNode);
                if ui.button("Beschriften …").clicked() {
                    self.dialog = Some(Dialog::Rename { what: RenameTarget::GradeNode(0, i), text: grade.nodes[i].label.clone() });
                    ui.close();
                }
                ui.menu_button("LUT", |ui| {
                    for l in crate::color::BUILTIN_LUTS {
                        if ui.button(l.trim_start_matches("builtin:")).clicked() {
                            self.set_lut(Some(l.to_string()));
                            ui.close();
                        }
                    }
                    if ui.button("Aus Datei …").clicked() {
                        self.queue.push(Action::ApplyLut);
                        ui.close();
                    }
                    if ui.button("Entfernen").clicked() {
                        self.set_lut(None);
                        ui.close();
                    }
                });
            });
        }
        let out = pos2(rect.right() - 14.0, prev.y);
        p.line_segment([prev, out], Stroke::new(1.5, Color32::from_gray(150)));
        p.circle_filled(out, 6.0, Color32::from_rgb(110, 200, 120));
        p.text(rect.left_bottom() + vec2(6.0, -6.0), Align2::LEFT_BOTTOM, "Rechtsklick auf Node für Optionen · Doppelklick = an/aus", FontId::proportional(10.0), TXT_DIM);
    }

    fn palette_ui(&mut self, ui: &mut Ui) {
        let Some(mut grade) = self.grade_ref().cloned() else {
            ui.label(RichText::new(self.grade_missing()).color(TXT_DIM));
            return;
        };
        let cid = self.color_clip().unwrap_or(0);
        let ni = self.color.node;
        let palette = self.color.palette;
        let curve_ch = self.color.curve_ch;
        let mut changed = false;
        let mut new_curve_ch = curve_ch;
        let mut label = "Farbkorrektur";
        let pw = self.project.settings.width as f32;
        {
            let n_nodes = grade.nodes.len();
            let Some(node) = grade.nodes.get_mut(ni.min(n_nodes.saturating_sub(1))) else { return };
            ui.label(RichText::new(format!("{} · Node {} „{}“", self.color.target.name(), ni + 1, node.label)).size(11.0).color(TXT_DIM));
            match palette {
                0 | 1 => {
                    label = "Primärkorrektur";
                    ui.horizontal(|ui| {
                        if palette == 0 {
                            let h: f32 = ui.ctx().data(|d| d.get_temp(egui::Id::new("palette_h"))).unwrap_or(300.0);
                            let sz = (h - 165.0).clamp(70.0, 150.0);
                            changed |= color_wheel(ui, "lift", "Lift", &mut node.lift, 0.0, 0.25, (-0.5, 0.5), sz);
                            changed |= color_wheel(ui, "gamma", "Gamma", &mut node.gamma, 0.0, 0.25, (-0.5, 0.5), sz);
                            changed |= color_wheel(ui, "gain", "Gain", &mut node.gain, 1.0, 0.5, (0.0, 2.5), sz);
                            changed |= color_wheel(ui, "offset", "Offset", &mut node.offset, 0.0, 0.25, (-0.5, 0.5), sz);
                        } else {
                            for (name, w, neutral, rng) in [("Lift", &mut node.lift, 0.0, -0.5..=0.5), ("Gamma", &mut node.gamma, 0.0, -0.5..=0.5), ("Gain", &mut node.gain, 1.0, 0.0..=2.5), ("Offset", &mut node.offset, 0.0, -0.5..=0.5)] {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(name).size(11.5));
                                    for (ch, v, col) in [("Y", &mut w.y, Color32::from_gray(220)), ("R", &mut w.r, Color32::from_rgb(230, 90, 90)), ("G", &mut w.g, Color32::from_rgb(90, 210, 110)), ("B", &mut w.b, Color32::from_rgb(100, 140, 240))] {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(ch).color(col).size(10.0));
                                            let r = if ch == "Y" && neutral == 1.0 { 0.0..=2.5 } else { rng.clone() };
                                            changed |= ui.add(egui::Slider::new(v, r).show_value(true)).changed();
                                        });
                                    }
                                });
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        changed |= param(ui, "Kontrast", &mut node.contrast, 0.0..=2.0, 1.0);
                        changed |= param(ui, "Pivot", &mut node.pivot, 0.0..=1.0, 0.435);
                        changed |= param(ui, "Sättigung", &mut node.saturation, 0.0..=2.0, 1.0);
                        changed |= param(ui, "Farbton (°)", &mut node.hue, -180.0..=180.0, 0.0);
                        changed |= param(ui, "Lum.-Mix", &mut node.lum_mix, 0.0..=1.0, 1.0);
                        changed |= param(ui, "Farbtemperatur", &mut node.temperature, -100.0..=100.0, 0.0);
                        changed |= param(ui, "Tönung", &mut node.tint, -100.0..=100.0, 0.0);
                        changed |= param(ui, "Mitteltondetail", &mut node.midtone_detail, -100.0..=100.0, 0.0);
                        changed |= param(ui, "Farbverstärkung", &mut node.color_boost, -100.0..=100.0, 0.0);
                        changed |= param(ui, "Schatten", &mut node.shadows, -1.0..=1.0, 0.0);
                        changed |= param(ui, "Lichter", &mut node.highlights, -1.0..=1.0, 0.0);
                    });
                    if ui.button("Primärkorrektur dieses Nodes zurücksetzen").clicked() {
                        let keep = node.clone();
                        *node = GradeNode::new(&keep.label);
                        node.curve_y = keep.curve_y;
                        node.curve_r = keep.curve_r;
                        node.curve_g = keep.curve_g;
                        node.curve_b = keep.curve_b;
                        node.window = keep.window;
                        node.qualifier = keep.qualifier;
                        node.lut = keep.lut;
                        node.enabled = keep.enabled;
                        node.x = keep.x;
                        node.mixer = keep.mixer;
                        node.mixer_enabled = keep.mixer_enabled;
                        node.blur = keep.blur;
                        node.sharpen = keep.sharpen;
                        node.noise_reduction = keep.noise_reduction;
                        node.key_output_gain = keep.key_output_gain;
                        changed = true;
                    }
                }
                2 => {
                    label = "Kurven";
                    ui.horizontal(|ui| {
                        for (i, (n, col)) in [("Y (alle)", Color32::from_gray(230)), ("Rot", Color32::from_rgb(230, 90, 90)), ("Grün", Color32::from_rgb(90, 210, 110)), ("Blau", Color32::from_rgb(100, 140, 240))].iter().enumerate() {
                            if ui.selectable_label(curve_ch == i, RichText::new(*n).color(*col)).clicked() {
                                new_curve_ch = i;
                            }
                        }
                        if ui.button("Kurve zurücksetzen").clicked() {
                            let c = match curve_ch {
                                0 => &mut node.curve_y,
                                1 => &mut node.curve_r,
                                2 => &mut node.curve_g,
                                _ => &mut node.curve_b,
                            };
                            *c = default_curve();
                            changed = true;
                        }
                    });
                    let (pts, col) = match curve_ch {
                        0 => (&mut node.curve_y, Color32::from_gray(230)),
                        1 => (&mut node.curve_r, Color32::from_rgb(230, 90, 90)),
                        2 => (&mut node.curve_g, Color32::from_rgb(90, 210, 110)),
                        _ => (&mut node.curve_b, Color32::from_rgb(100, 140, 240)),
                    };
                    let s = (ui.available_height() - 10.0).clamp(140.0, 260.0);
                    changed |= curve_editor(ui, &format!("curve{cid}{ni}{curve_ch}"), pts, col, vec2(s * 1.4, s));
                }
                3 => {
                    label = "Qualifier";
                    let q = &mut node.qualifier;
                    changed |= ui.checkbox(&mut q.enabled, "Qualifier aktiv (HSL)").changed();
                    egui::Grid::new("qgrid").num_columns(2).show(ui, |ui| {
                        ui.label("Farbton Mitte");
                        changed |= ui.add(egui::Slider::new(&mut q.hue_center, 0.0..=360.0).suffix("°")).changed();
                        ui.end_row();
                        ui.label("Farbton Breite");
                        changed |= ui.add(egui::Slider::new(&mut q.hue_width, 1.0..=360.0).suffix("°")).changed();
                        ui.end_row();
                        ui.label("Sättigung von/bis");
                        ui.horizontal(|ui| {
                            changed |= ui.add(egui::DragValue::new(&mut q.sat_low).speed(0.005).range(0.0..=1.0)).changed();
                            changed |= ui.add(egui::DragValue::new(&mut q.sat_high).speed(0.005).range(0.0..=1.0)).changed();
                        });
                        ui.end_row();
                        ui.label("Luminanz von/bis");
                        ui.horizontal(|ui| {
                            changed |= ui.add(egui::DragValue::new(&mut q.lum_low).speed(0.005).range(0.0..=1.0)).changed();
                            changed |= ui.add(egui::DragValue::new(&mut q.lum_high).speed(0.005).range(0.0..=1.0)).changed();
                        });
                        ui.end_row();
                        ui.label("Weichheit");
                        changed |= ui.add(egui::Slider::new(&mut q.softness, 0.0..=0.5)).changed();
                        ui.end_row();
                        ui.label("Umkehren");
                        changed |= ui.checkbox(&mut q.invert, "").changed();
                        ui.end_row();
                        ui.label("Matte anzeigen");
                        changed |= ui.checkbox(&mut q.show_matte, "").changed();
                        ui.end_row();
                        ui.label("Key-Ausgabe");
                        changed |= ui.add(egui::Slider::new(&mut node.key_output_gain, 0.0..=1.0)).changed();
                        ui.end_row();
                    });
                    ui.horizontal(|ui| {
                        let on = self.color.pick == crate::grade_ui::Pick::Qualifier;
                        if ui.selectable_label(on, "🖉 Farbe im Viewer anklicken").clicked() {
                            self.color.pick = if on { crate::grade_ui::Pick::None } else { crate::grade_ui::Pick::Qualifier };
                        }
                        ui.label("Schnellwahl:");
                        for (n, h, w) in [("Haut", 25.0, 40.0), ("Himmel", 210.0, 50.0), ("Grün", 110.0, 60.0), ("Rot", 0.0, 40.0)] {
                            if ui.small_button(n).clicked() {
                                q.enabled = true;
                                q.hue_center = h;
                                q.hue_width = w;
                                changed = true;
                            }
                        }
                    });
                }
                4 => {
                    label = "Fenster";
                    let w = &mut node.window;
                    changed |= ui.checkbox(&mut w.enabled, "Fenster aktiv").changed();
                    ui.horizontal(|ui| {
                        for (s, n) in [(WindowShape::Circle, "◯ Kreis"), (WindowShape::Rectangle, "▭ Rechteck"), (WindowShape::Linear, "▬ Linear"), (WindowShape::Polygon, "⬠ Gezeichnet")] {
                            if ui.selectable_label(w.shape == s, n).clicked() {
                                if s == WindowShape::Polygon && w.poly.len() < 3 {
                                    w.poly = (0..6).map(|k| (k as f32 / 6.0 * std::f32::consts::TAU).sin_cos()).map(|(a, b)| [a * 0.16, -b * 0.26]).collect();
                                }
                                w.shape = s;
                                w.enabled = true;
                                changed = true;
                            }
                        }
                    });
                    egui::Grid::new("wgrid").num_columns(2).show(ui, |ui| {
                        for (n, v, a, b) in [("Mitte X", &mut w.cx, -0.5, 1.5), ("Mitte Y", &mut w.cy, -0.5, 1.5), ("Breite", &mut w.w, 0.01, 2.0), ("Höhe", &mut w.h, 0.01, 2.0), ("Weichheit", &mut w.softness, 0.0, 1.0)] {
                            ui.label(n);
                            changed |= ui.add(egui::Slider::new(v, a..=b)).changed();
                            ui.end_row();
                        }
                        ui.label("Drehung");
                        changed |= ui.add(egui::Slider::new(&mut w.angle, -180.0..=180.0).suffix("°")).changed();
                        ui.end_row();
                        ui.label("Umkehren");
                        changed |= ui.checkbox(&mut w.invert, "").changed();
                        ui.end_row();
                    });
                    ui.label(RichText::new("Mitte, Größe und die Punkte einer gezeichneten Maske lassen sich im Viewer ziehen. Typisch: Kreis + Umkehren + Gain senken = Vignette.").size(11.0).color(TXT_DIM));
                }
                5 => {
                    label = "Weichzeichner";
                    changed |= ui.add(egui::Slider::new(&mut node.blur, 0.0..=40.0).text("Weichzeichnen (Radius)")).changed();
                    changed |= ui.add(egui::Slider::new(&mut node.sharpen, 0.0..=3.0).text("Schärfen")).changed();
                    ui.label(RichText::new("Wirkt nur innerhalb von Fenster/Qualifier, wenn aktiv.").size(11.0).color(TXT_DIM));
                }
                6 => {
                    label = "Rauschminderung";
                    changed |= ui.add(egui::Slider::new(&mut node.noise_reduction, 0.0..=10.0).text("Räumliche Rauschminderung")).changed();
                    ui.label(RichText::new("Glättet kleine Helligkeitsschwankungen und schont Kanten.").size(11.0).color(TXT_DIM));
                }
                7 => {
                    label = "RGB-Mixer";
                    changed |= ui.checkbox(&mut node.mixer_enabled, "RGB-Mixer aktiv").changed();
                    egui::Grid::new("mix").num_columns(4).show(ui, |ui| {
                        ui.label("");
                        ui.label("von Rot");
                        ui.label("von Grün");
                        ui.label("von Blau");
                        ui.end_row();
                        for (ri, n) in ["Rot-Ausgang", "Grün-Ausgang", "Blau-Ausgang"].iter().enumerate() {
                            ui.label(*n);
                            for ci in 0..3 {
                                changed |= ui.add(egui::DragValue::new(&mut node.mixer[ri][ci]).speed(0.005).range(-2.0..=3.0)).changed();
                            }
                            ui.end_row();
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Monochrom").clicked() {
                            node.mixer = [[0.3, 0.59, 0.11]; 3];
                            node.mixer_enabled = true;
                            changed = true;
                        }
                        if ui.button("Zurücksetzen").clicked() {
                            node.mixer = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
                            changed = true;
                        }
                    });
                }
                9 => {
                    label = "Farbton-Kurven";
                    changed |= self.hue_palette(ui, node, &format!("{cid}{ni}"));
                }
                10 => {
                    label = "Log-Räder";
                    let h: f32 = ui.ctx().data(|d| d.get_temp(egui::Id::new("palette_h"))).unwrap_or(300.0);
                    changed |= crate::grade_ui::log_palette(ui, node, (h - 165.0).clamp(70.0, 150.0));
                }
                11 => {
                    label = "Zonen";
                    changed |= crate::grade_ui::zones_palette(ui, node);
                }
                13 => {
                    label = "KI-Maske";
                    changed |= self.ai_palette(ui, node);
                }
                12 => {
                    label = "Farbraum";
                    changed |= crate::grade_ui::cst_palette(ui, node);
                }
                _ => {
                    label = "Größe";
                    let Some(c) = self.tlm().clip_mut(cid) else {
                        ui.label(RichText::new("Kein Videoclip am Playhead").color(TXT_DIM));
                        return;
                    };
                    let t = &mut c.transform;
                    egui::Grid::new("sizing").num_columns(2).show(ui, |ui| {
                        ui.label("Zoom");
                        let mut z = t.zoom_x;
                        if ui.add(egui::Slider::new(&mut z, 0.1..=4.0)).changed() {
                            t.zoom_y *= z / t.zoom_x.max(0.0001);
                            t.zoom_x = z;
                            changed = true;
                        }
                        ui.end_row();
                        ui.label("Schwenk (X)");
                        changed |= ui.add(egui::Slider::new(&mut t.pos_x, -pw..=pw)).changed();
                        ui.end_row();
                        ui.label("Neigen (Y)");
                        changed |= ui.add(egui::Slider::new(&mut t.pos_y, -pw..=pw)).changed();
                        ui.end_row();
                        ui.label("Drehung");
                        changed |= ui.add(egui::Slider::new(&mut t.rotation, -180.0..=180.0)).changed();
                        ui.end_row();
                        ui.label("Spiegeln");
                        ui.horizontal(|ui| {
                            changed |= ui.checkbox(&mut t.flip_h, "H").changed();
                            changed |= ui.checkbox(&mut t.flip_v, "V").changed();
                        });
                        ui.end_row();
                    });
                }
            }
        }
        self.color.curve_ch = new_curve_ch;
        if changed {
            if palette != 8 {
                if let Some(g) = self.grade_mut() {
                    *g = grade;
                }
            }
            self.label(label);
        }
    }

    // ================================================================ EFFECTS (compositing) PAGE
    pub fn page_fx(&mut self, ui: &mut Ui) {
        let total_h = ui.available_height();
        let cid = self.current_clip().filter(|id| self.tl().find_clip(*id).map(|x| x.0) == Some(TrackKind::Video));
        self.bottom_split(ui, "fx_nodes", 0.40, 220.0, BG1, |this, ui| {
            if !this.prefs.x.fx_toolbar_off { ui.horizontal(|ui| {
                ui.label(RichText::new("Knoten:").size(11.0).color(TXT_DIM));
                for (k, a) in [
                    (CompNodeKind::Background, Action::CompAddBackground),
                    (CompNodeKind::Text, Action::CompAddText),
                    (CompNodeKind::Merge, Action::CompAddMerge),
                    (CompNodeKind::Transform, Action::CompAddTransform),
                    (CompNodeKind::Blur, Action::CompAddBlur),
                    (CompNodeKind::ColorCorrect, Action::CompAddColor),
                    (CompNodeKind::Brightness, Action::CompAddBrightness),
                    (CompNodeKind::Glow, Action::CompAddGlow),
                    (CompNodeKind::Ellipse, Action::CompAddEllipse),
                    (CompNodeKind::Rectangle, Action::CompAddRect),
                    (CompNodeKind::Media, Action::CompAddMedia),
                    (CompNodeKind::Effect, Action::CompAddEffect),
                    (CompNodeKind::Plane3D, Action::CompAddPlane3D),
                    (CompNodeKind::Scene3D, Action::CompAddScene3D),
                    (CompNodeKind::Noise, Action::CompAddNoise),
                    (CompNodeKind::Particles, Action::CompAddParticles),
                ] {
                    if ui.button(RichText::new(k.short()).size(11.0)).on_hover_text(k.name()).clicked() {
                        this.queue.push(a);
                    }
                }
                ui.separator();
                if ui.button("🗑").on_hover_text("Ausgewählten Knoten löschen").clicked() {
                    this.queue.push(Action::CompDeleteNode);
                }
                if ui.button("↺ Zurücksetzen").clicked() {
                    this.queue.push(Action::CompReset);
                }
            }); }
            match cid {
                Some(cid) => this.comp_graph_ui(ui, cid),
                None => {
                    ui.label(RichText::new("Playhead auf einen Videoclip setzen – jeder Clip hat seine eigene Komposition.").color(TXT_DIM));
                }
            }
        });
        if self.show_fx_lib {
            egui::SidePanel::left("fx_tools").resizable(true).default_width(200.0).width_range(80.0..=(200.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
                panel_title(ui, "Werkzeuge");
                for k in CompNodeKind::ADDABLE {
                    if ui.selectable_label(false, format!("{}  {}", k.short(), k.name())).clicked() {
                        self.comp_add(k);
                    }
                }
            });
        }
        if self.show_inspector {
            egui::SidePanel::right("fx_insp").resizable(true).default_width(320.0).width_range(80.0..=(320.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(6)).show_inside(ui, |ui| {
                panel_title(ui, "Inspektor");
                match cid {
                    Some(cid) => self.comp_inspector(ui, cid),
                    None => {
                        ui.label(RichText::new("Kein Clip").color(TXT_DIM));
                    }
                }
            });
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG0).inner_margin(4)).show_inside(ui, |ui| {
            let avail = ui.available_rect_before_wrap();
            let vr = Rect::from_min_max(avail.min, pos2(avail.max.x, avail.max.y - 80.0));
            ui.allocate_rect(vr, Sense::hover());
            self.fx_viewer(ui, vr, cid);
            self.scrub_bar(ui, false);
            self.transport(ui, false);
            ui.allocate_ui(vec2(ui.available_width(), 40.0), |ui| {
                self.timeline_ui(ui, &TlCfg { id: "fx_tl", video: true, audio: false, header_w: 40.0, scale_h: 0.3, fit: true, edit: false, big_wave: false });
            });
        });
    }

    fn fx_viewer(&mut self, ui: &mut Ui, rect: Rect, cid: Option<Id>) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::BLACK);
        let s = &self.project.settings;
        let aspect = s.width as f32 / s.height as f32;
        let r = crate::viewer::fit_rect(rect, aspect);
        let Some(cid) = cid else {
            self.timeline_viewer(ui, rect, "fx_view", false);
            return;
        };
        let w = ((r.width() * ui.ctx().pixels_per_point()).min(960.0) as usize / self.play_res / 2 * 2).max(64);
        let h = ((w as f32 / aspect) as usize / 2 * 2).max(2);
        let tl = self.tl().clone();
        let Some(mut clip) = tl.clip(cid).cloned() else { return };
        if self.fx.view_node {
            if let Some(sel) = self.fx.selected {
                if let Some(o) = clip.comp.nodes.iter_mut().find(|n| n.kind == CompNodeKind::MediaOut) {
                    if o.id != sel {
                        o.inputs[0] = Some(sel);
                    }
                }
            }
        }
        let frame = tl.playhead.clamp(clip.start, clip.end() - 1);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        use std::hash::{Hash, Hasher};
        serde_json::to_vec(&clip).unwrap_or_default().hash(&mut hasher);
        frame.hash(&mut hasher);
        (w, h).hash(&mut hasher);
        let key = hasher.finish();
        if self.tex_keys.get("fx_view") != Some(&key) {
            let rd = Renderer::new(&self.project, w, h, RenderOpts::default());
            let mut src = ViewerSources { svc: &self.frames, max_w: w, max_h: h, owner_salt: 0, all_ready: true, use_proxy: self.prefs.use_proxies };
            // an adjustment clip works on the picture below it
            let below = if self.project.media(clip.media).and_then(|m| m.generator) == Some(GeneratorKind::Adjustment) {
                let mut t2 = tl.clone();
                if let Some((_, ti, _)) = t2.find_clip(cid) {
                    t2.video.truncate(ti);
                }
                rd.render(&t2, frame, &mut src)
            } else {
                crate::imgops::Img::new(w, h)
            };
            let layer = rd.clip_layer(&tl, &clip, frame, &mut src, &below);
            let ready = src.all_ready;
            let mut canvas = crate::imgops::Img::filled(w, h, [0.0, 0.0, 0.0, 1.0]);
            // checkerboard for transparency
            for y in 0..h {
                for x in 0..w {
                    let c = if ((x / 16) + (y / 16)) % 2 == 0 { 0.18 } else { 0.24 };
                    canvas.px[y * w + x] = [c, c, c, 1.0];
                }
            }
            crate::imgops::composite(&mut canvas, &layer, &Transform::default(), 1.0, 1.0);
            let rgba = canvas.to_rgba8();
            self.last_img = Some(canvas);
            self.tex_from(ui.ctx(), "fx_view", if ready { key } else { 0 }, w, h, &rgba);
            if !ready {
                self.tex_keys.insert("fx_view".into(), 0);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(15));
            }
        }
        if let Some(t) = self.tex.get("fx_view") {
            p.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        let label = if self.fx.view_node { self.fx.selected.and_then(|s| clip.comp.node(s)).map(|n| n.name.clone()).unwrap_or("MediaOut1".into()) } else { "MediaOut1".into() };
        p.text(r.left_top() + vec2(6.0, 4.0), Align2::LEFT_TOP, format!("{} – {}", clip.name, label), FontId::proportional(11.0), Color32::from_white_alpha(160));
    }

    fn comp_graph_ui(&mut self, ui: &mut Ui, cid: Id) {
        let Some(clip) = self.tl().clip(cid).cloned() else { return };
        let g = clip.comp.clone();
        let (rect, bg) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::from_rgb(28, 28, 31));
        let pan = self.fx.pan;
        let mut gx = rect.left() + pan.x.rem_euclid(24.0);
        while gx < rect.right() {
            p.line_segment([pos2(gx, rect.top()), pos2(gx, rect.bottom())], Stroke::new(1.0, Color32::from_gray(34)));
            gx += 24.0;
        }
        let mut gy = rect.top() + pan.y.rem_euclid(24.0);
        while gy < rect.bottom() {
            p.line_segment([pos2(rect.left(), gy), pos2(rect.right(), gy)], Stroke::new(1.0, Color32::from_gray(34)));
            gy += 24.0;
        }
        let origin = rect.min + pan;
        let nsize = vec2(96.0, 30.0);
        let node_rect = |n: &CompNode| Rect::from_min_size(origin + vec2(n.x, n.y), nsize);
        let in_port = |n: &CompNode, k: usize| {
            let r = node_rect(n);
            let cnt = n.kind.inputs().max(1) as f32;
            pos2(r.left(), r.top() + r.height() * (k as f32 + 1.0) / (cnt + 1.0))
        };
        let out_port = |n: &CompNode| node_rect(n).right_center();
        let port_col = |k: usize, kind: CompNodeKind| match (kind, k) {
            (CompNodeKind::Merge, 0) => Color32::from_rgb(230, 200, 60),
            (CompNodeKind::Merge, 1) => Color32::from_rgb(90, 200, 90),
            (_, 0) => Color32::from_rgb(230, 200, 60),
            _ => Color32::from_rgb(80, 130, 230),
        };
        // connections
        for n in &g.nodes {
            for (k, inp) in n.inputs.iter().enumerate() {
                if let Some(src) = inp.and_then(|i| g.node(i)) {
                    let a = out_port(src);
                    let b = in_port(n, k);
                    let mid = (b.x - a.x).abs().max(40.0) * 0.5;
                    let curve = egui::epaint::CubicBezierShape::from_points_stroke([a, a + vec2(mid, 0.0), b - vec2(mid, 0.0), b], false, Color32::TRANSPARENT, Stroke::new(1.5, port_col(k, n.kind)));
                    p.add(curve);
                }
            }
        }
        let mut action: Option<Box<dyn FnOnce(&mut CompGraph)>> = None;
        let mut new_sel = self.fx.selected;
        let pointer = ui.input(|i| i.pointer.hover_pos());
        for n in &g.nodes {
            let r = node_rect(n);
            let on = self.fx.selected == Some(n.id);
            let fill = match n.kind {
                CompNodeKind::MediaIn | CompNodeKind::MediaOut => Color32::from_rgb(60, 70, 60),
                CompNodeKind::Background | CompNodeKind::Text => Color32::from_rgb(70, 60, 80),
                CompNodeKind::Merge => Color32::from_rgb(60, 66, 80),
                CompNodeKind::Ellipse | CompNodeKind::Rectangle => Color32::from_rgb(56, 64, 84),
                _ => Color32::from_rgb(70, 66, 58),
            };
            p.rect_filled(r, 4.0, if n.enabled { fill } else { Color32::from_gray(45) });
            p.rect_stroke(r, 4.0, Stroke::new(if on { 2.0 } else { 1.0 }, if on { ACCENT } else { Color32::from_gray(100) }), egui::StrokeKind::Inside);
            p.text(r.center(), Align2::CENTER_CENTER, &n.name, FontId::proportional(11.0), if n.enabled { TXT } else { TXT_DIM });
            for k in 0..n.kind.inputs() {
                let pp = in_port(n, k);
                p.add(egui::Shape::convex_polygon(vec![pp + vec2(-6.0, -4.0), pp + vec2(0.0, 0.0), pp + vec2(-6.0, 4.0)], port_col(k, n.kind), Stroke::NONE));
                let pr = Rect::from_center_size(pp, vec2(14.0, 12.0));
                let resp = ui.interact(pr, ui.id().with(("inp", n.id, k)), Sense::click());
                if resp.clicked() {
                    if let Some((src, _, _)) = self.fx.connecting.take() {
                        if src != n.id {
                            let nid = n.id;
                            action = Some(Box::new(move |g: &mut CompGraph| {
                                if let Some(t) = g.nodes.iter_mut().find(|x| x.id == nid) {
                                    t.inputs[k] = Some(src);
                                }
                            }));
                        }
                    } else if n.inputs[k].is_some() {
                        let nid = n.id;
                        action = Some(Box::new(move |g: &mut CompGraph| {
                            if let Some(t) = g.nodes.iter_mut().find(|x| x.id == nid) {
                                t.inputs[k] = None;
                            }
                        }));
                    }
                }
                let names = n.kind.input_names();
                resp.on_hover_text(format!("Eingang: {} (Klick: trennen / verbinden)", names.get(k).cloned().unwrap_or("")));
            }
            if n.kind != CompNodeKind::MediaOut {
                let op = out_port(n);
                p.rect_filled(Rect::from_center_size(op, vec2(8.0, 8.0)), 1.0, Color32::from_rgb(220, 120, 60));
                let resp = ui.interact(Rect::from_center_size(op, vec2(14.0, 14.0)), ui.id().with(("out", n.id)), Sense::click_and_drag());
                if resp.drag_started() || resp.clicked() {
                    self.fx.connecting = Some((n.id, true, 0));
                }
                if resp.drag_stopped() {
                    // drop on an input port
                    if let Some(pp) = ui.input(|i| i.pointer.interact_pos()) {
                        let src = n.id;
                        for t in &g.nodes {
                            for k in 0..t.kind.inputs() {
                                if in_port(t, k).distance(pp) < 10.0 && t.id != src {
                                    let tid = t.id;
                                    action = Some(Box::new(move |g: &mut CompGraph| {
                                        if let Some(x) = g.nodes.iter_mut().find(|x| x.id == tid) {
                                            x.inputs[k] = Some(src);
                                        }
                                    }));
                                }
                            }
                        }
                    }
                    self.fx.connecting = None;
                }
                resp.on_hover_text("Ausgang: auf einen Eingang ziehen");
            }
            let body = ui.interact(r.shrink2(vec2(6.0, 0.0)), ui.id().with(("body", n.id)), Sense::click_and_drag());
            if body.clicked() || body.drag_started() {
                new_sel = Some(n.id);
            }
            if body.dragged() {
                let d = body.drag_delta();
                let nid = n.id;
                action = Some(Box::new(move |g: &mut CompGraph| {
                    if let Some(t) = g.nodes.iter_mut().find(|x| x.id == nid) {
                        t.x += d.x;
                        t.y += d.y;
                    }
                }));
            }
            if body.double_clicked() {
                self.fx.view_node = !self.fx.view_node;
                new_sel = Some(n.id);
            }
            let nid = n.id;
            let nname = n.name.clone();
            let kind = n.kind;
            body.context_menu(|ui| {
                if !matches!(kind, CompNodeKind::MediaIn | CompNodeKind::MediaOut) {
                    if ui.button("An/Aus").clicked() {
                        if let Some(c) = self.tlm().clip_mut(cid) {
                            if let Some(t) = c.comp.nodes.iter_mut().find(|x| x.id == nid) {
                                t.enabled = !t.enabled;
                            }
                        }
                        self.label("Knoten an/aus");
                        ui.close();
                    }
                    if ui.button("Löschen").clicked() {
                        self.fx.selected = Some(nid);
                        self.queue.push(Action::CompDeleteNode);
                        ui.close();
                    }
                }
                if ui.button("Umbenennen …").clicked() {
                    self.dialog = Some(Dialog::Rename { what: RenameTarget::CompNode(cid, nid), text: nname.clone() });
                    ui.close();
                }
                if ui.button("Im Viewer zeigen").clicked() {
                    self.fx.selected = Some(nid);
                    self.fx.view_node = true;
                    ui.close();
                }
            });
        }
        // pending connection line
        if let (Some((src, _, _)), Some(pp)) = (self.fx.connecting, pointer) {
            if let Some(s) = g.node(src) {
                p.line_segment([out_port(s), pp], Stroke::new(1.5, Color32::from_rgb(220, 120, 60)));
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.fx.connecting = None;
            }
        }
        if bg.dragged() {
            self.fx.pan += bg.drag_delta();
        }
        if bg.clicked() {
            new_sel = None;
            self.fx.connecting = None;
        }
        bg.context_menu(|ui| {
            ui.label(RichText::new("Knoten hinzufügen").color(TXT_DIM));
            for k in CompNodeKind::ADDABLE {
                if ui.button(k.name()).clicked() {
                    self.comp_add(k);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Ansicht zentrieren").clicked() {
                self.fx.pan = egui::Vec2::ZERO;
                ui.close();
            }
        });
        p.text(rect.right_bottom() - vec2(6.0, 6.0), Align2::RIGHT_BOTTOM, "Ausgang ▪ auf Eingang ▸ ziehen · Doppelklick: im Viewer zeigen · Rechtsklick: Menü", FontId::proportional(10.0), TXT_DIM);
        self.fx.selected = new_sel;
        if let Some(a) = action {
            if let Some(c) = self.tlm().clip_mut(cid) {
                a(&mut c.comp);
            }
            self.label("Komposition");
        }
    }

    fn comp_inspector(&mut self, ui: &mut Ui, cid: Id) {
        let Some(sel) = self.fx.selected else {
            ui.label(RichText::new("Knoten im Knoten-Editor anklicken, um ihn zu bearbeiten.").color(TXT_DIM));
            return;
        };
        let mut changed = false;
        let (fps, psize) = (self.fps(), (self.project.settings.width as f64, self.project.settings.height as f64));
        let ph = self.tl().playhead;
        let pool: Vec<(Id, String)> = self.project.media.iter().filter(|m| m.has_video).map(|m| (m.id, m.name.clone())).collect();
        let Some(c) = self.tlm().clip_mut(cid) else { return };
        let clen = c.duration;
        let rel = (ph - c.start).clamp(0, (c.duration - 1).max(0));
        let Some(n) = c.comp.nodes.iter_mut().find(|x| x.id == sel) else { return };
        ui.label(RichText::new(format!("{} ({})", n.name, n.kind.name())).strong());
        changed |= ui.checkbox(&mut n.enabled, "Aktiv").changed();
        ui.separator();
        // (label, parameter number of CompNode::pv, from, to)
        type P = (&'static str, u8, f32, f32);
        let list: &[P] = match n.kind {
            CompNodeKind::Transform => &[("Größe", 0, 0.05, 5.0), ("Mitte X", 1, -1.0, 1.0), ("Mitte Y", 2, -1.0, 1.0), ("Winkel", 3, -360.0, 360.0)],
            CompNodeKind::Merge => &[("Größe", 0, 0.05, 5.0), ("Mitte X", 1, -1.0, 1.0), ("Mitte Y", 2, -1.0, 1.0), ("Winkel", 3, -360.0, 360.0), ("Mischung", 6, 0.0, 1.0)],
            CompNodeKind::Blur => &[("Radius", 4, 0.0, 60.0)],
            CompNodeKind::Glow => &[("Stärke", 4, 0.0, 1.0)],
            CompNodeKind::ColorCorrect => &[("Sättigung", 4, 0.0, 2.0), ("Gain", 0, 0.0, 2.5), ("Farbton", 3, -180.0, 180.0)],
            CompNodeKind::Brightness => &[("Helligkeit", 4, -1.0, 1.0), ("Kontrast", 0, 0.0, 3.0)],
            CompNodeKind::Text => &[("Größe", 0, 0.01, 0.5), ("Mitte X", 1, -0.5, 0.5), ("Mitte Y", 2, -0.5, 0.5)],
            CompNodeKind::Ellipse | CompNodeKind::Rectangle => &[("Mitte X", 1, -0.5, 0.5), ("Mitte Y", 2, -0.5, 0.5), ("Breite", 7, 0.01, 2.0), ("Höhe", 8, 0.01, 2.0), ("Winkel", 3, -180.0, 180.0), ("Weichheit", 5, 0.0, 1.0)],
            CompNodeKind::Plane3D => &[("Größe", 0, 0.05, 5.0), ("Drehen (senkrechte Achse)", 1, -1.0, 1.0), ("Kippen (waagrechte Achse)", 2, -1.0, 1.0), ("Winkel", 3, -180.0, 180.0)],
            CompNodeKind::Noise => &[("Größe", 0, 0.2, 20.0), ("Dichte", 4, 0.0, 1.0), ("Tempo", 6, 0.0, 3.0)],
            CompNodeKind::Particles => &[("Anzahl je Sekunde", 4, 1.0, 600.0), ("Teilchengröße", 0, 0.001, 0.1), ("Richtung", 3, -180.0, 180.0), ("Tempo", 6, 0.0, 2.0), ("Quelle X", 1, -0.6, 0.6), ("Quelle Y", 2, -0.6, 0.6)],
            CompNodeKind::Effect => &[("Stärke", 4, 0.0, 1.0)],
            _ => &[],
        };
        let mut jump = None;
        egui::Grid::new("compinsp").num_columns(2).show(ui, |ui| {
            match n.kind {
                CompNodeKind::MediaIn => {
                    ui.label("Quelle");
                    ui.label("Bild des Timeline-Clips");
                    ui.end_row();
                }
                CompNodeKind::MediaOut => {
                    ui.label("Ziel");
                    ui.label("Ergebnis zurück in die Timeline");
                    ui.end_row();
                }
                CompNodeKind::Text => {
                    ui.label("Text");
                    changed |= ui.add(egui::TextEdit::multiline(&mut n.p_text).desired_rows(2)).changed();
                    ui.end_row();
                }
                CompNodeKind::Media => {
                    ui.label("Medium");
                    let cur = n.media.and_then(|m| pool.iter().find(|p| p.0 == m)).map(|p| p.1.clone()).unwrap_or_else(|| "– bitte wählen –".into());
                    egui::ComboBox::from_id_salt("compmedia").selected_text(cur).width(190.0).show_ui(ui, |ui| {
                        for (id, name) in &pool {
                            changed |= ui.selectable_value(&mut n.media, Some(*id), name).changed();
                        }
                    });
                    ui.end_row();
                }
                CompNodeKind::Effect => {
                    let fx = n.fx.get_or_insert_with(|| Fx::new(FxKind::GaussianBlur));
                    ui.label("Effekt");
                    egui::ComboBox::from_id_salt("compfx").selected_text(fx.name()).width(190.0).show_ui(ui, |ui| {
                        for p in crate::ofx::list().iter().filter(|p| p.error.is_empty()) {
                            if ui.selectable_label(fx.ofx.as_ref().is_some_and(|o| o.id == p.id), format!("🔌 {}", p.label)).clicked() {
                                *fx = Fx::plugin(p);
                                changed = true;
                            }
                        }
                        for k in FxKind::ALL {
                            if ui.selectable_label(fx.kind == k, k.name()).clicked() {
                                *fx = Fx::new(k);
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                    let (a, b) = fx.kind.amount_range();
                    ui.label("Stärke");
                    changed |= ui.add(egui::Slider::new(&mut fx.amount, a..=b)).changed();
                    ui.end_row();
                    for (i, (name, lo, hi, _)) in fx.kind.params().iter().enumerate() {
                        ui.label(*name);
                        let mut v = fx.get(i);
                        if ui.add(egui::Slider::new(&mut v, *lo..=*hi)).changed() {
                            fx.set(i, v);
                            changed = true;
                        }
                        ui.end_row();
                    }
                }
                _ => {}
            }
            let list = if n.kind == CompNodeKind::Effect { &[] } else { list };
            for (name, p, lo, hi) in list.iter() {
                ui.label(*name);
                ui.horizontal(|ui| {
                    let anim = n.keys.iter().any(|k| k.param == *p);
                    let mut v = *n.at(rel as f64).pv(*p);
                    if ui.add(egui::Slider::new(&mut v, *lo..=*hi)).changed() {
                        if anim {
                            comp_key(n, *p, rel, v);
                        } else {
                            *n.pv(*p) = v;
                        }
                        changed = true;
                    }
                    let here = n.keys.iter().position(|k| k.param == *p && k.frame == rel);
                    let col = if anim { ACCENT } else { TXT_DIM };
                    if ui.add(egui::Button::new(RichText::new(if here.is_some() { "◆" } else { "◇" }).color(col)).frame(false)).on_hover_text(if here.is_some() { "Keyframe entfernen" } else { "Keyframe setzen – der Wert wird animiert" }).clicked() {
                        match here {
                            Some(i) => {
                                n.keys.remove(i);
                                if !n.keys.iter().any(|k| k.param == *p) {
                                    *n.pv(*p) = v;
                                }
                            }
                            None => comp_key(n, *p, rel, v),
                        }
                        changed = true;
                    }
                    if anim {
                        let mut f: Vec<i64> = n.keys.iter().filter(|k| k.param == *p).map(|k| k.frame).collect();
                        f.sort();
                        for (t, to) in [("◂", f.iter().rev().find(|x| **x < rel)), ("▸", f.iter().find(|x| **x > rel))] {
                            if ui.add_enabled(to.is_some(), egui::Button::new(t).small()).clicked() {
                                jump = to.copied();
                            }
                        }
                    }
                });
                ui.end_row();
            }
            match n.kind {
                CompNodeKind::Text | CompNodeKind::Background | CompNodeKind::Noise | CompNodeKind::Particles => {
                    ui.label("Farbe");
                    changed |= color_edit_u8(ui, &mut n.p_color);
                    ui.end_row();
                }
                _ => {}
            }
            let sw = match n.kind {
                CompNodeKind::Transform => "Spiegeln",
                CompNodeKind::Text => "Fett",
                CompNodeKind::Ellipse | CompNodeKind::Rectangle => "Umkehren",
                _ => "",
            };
            if !sw.is_empty() {
                ui.label(sw);
                changed |= ui.checkbox(&mut n.p_invert, "").changed();
                ui.end_row();
            }
        });
        let nid = n.id as usize;
        if let (CompNodeKind::Effect, Some(o)) = (n.kind, n.fx.as_mut().and_then(|f| f.ofx.as_mut())) {
            let shot = crate::ofx::Shot { key: crate::ofx::place_key(cid, 1000 + nid, o), time: rel, len: clen, fps, scale: 1.0 };
            changed |= crate::ofx_ui::controls(ui, o, shot, psize);
        }
        let mut note = None;
        if let Some(sc) = n.scene.as_mut() {
            let o = crate::scene_ui::controls(ui, sc, rel);
            changed |= o.changed;
            jump = jump.or(o.jump);
            note = o.note;
        }
        if let Some(n) = note {
            self.notify(n);
        }
        if let Some(f) = jump {
            let s = self.tl().clip(cid).map(|c| c.start).unwrap_or(0);
            self.seek(s + f);
        }
        if changed {
            self.label("Knoten-Parameter");
        }
    }
}

fn comp_key(n: &mut CompNode, param: u8, frame: i64, value: f32) {
    n.keys.retain(|k| !(k.param == param && k.frame == frame));
    n.keys.push(CompKey { param, frame, value });
    n.keys.sort_by_key(|k| k.frame);
}
