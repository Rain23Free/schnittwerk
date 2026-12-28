//! Media, Cut and Edit pages + shared panels (media pool, effects library, inspector, edit index).
use crate::actions::Action;
use crate::app::*;
use crate::edit_ops::EditMode;
use crate::model::*;
use crate::timeline_ui::TlCfg;
use crate::widgets::*;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};
use std::path::PathBuf;

impl App {
    // ================================================================ MEDIA PAGE
    pub fn page_media(&mut self, ui: &mut Ui) {
        self.bottom_split(ui, "media_bottom", 0.36, 200.0, BG1, |this, ui| {
            egui::SidePanel::left("media_bins").resizable(true).default_width(180.0).width_range(80.0..=(180.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
                this.bins_tree(ui);
            });
            if this.show_metadata {
                egui::SidePanel::right("media_meta").resizable(true).default_width(300.0).width_range(80.0..=(300.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(6)).show_inside(ui, |ui| {
                    this.metadata_panel(ui);
                });
            }
            egui::CentralPanel::default().frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
                this.media_pool(ui, false);
            });
        });
        if self.show_pool {
            egui::SidePanel::left("media_storage").resizable(true).default_width(420.0).width_range(260.0..=760.0).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
                self.media_storage(ui);
            });
        }
        egui::SidePanel::right("media_audio").resizable(true).default_width(90.0).width_range(80.0..=(90.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
            panel_title(ui, "Audio");
            let (l, r) = {
                let s = self.engine.shared.lock().unwrap();
                (s.mixer.master_meter[0], s.mixer.master_meter[1])
            };
            let (rect, _) = ui.allocate_exact_size(vec2(30.0, (ui.available_height() - 20.0).max(60.0)), Sense::hover());
            meter(ui.painter(), rect, l, r);
            ui.label(RichText::new(format!("{:.0} dB", crate::audio::gain_to_db(l.max(r)).max(-60.0))).size(10.0));
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG0).inner_margin(4)).show_inside(ui, |ui| {
            self.source_panel(ui);
        });
    }

    fn media_storage(&mut self, ui: &mut Ui) {
        panel_title(ui, "Medienspeicher");
        ui.horizontal(|ui| {
            if ui.button("⬆").on_hover_text("Übergeordneter Ordner").clicked() {
                if let Some(p) = self.storage_dir.parent() {
                    self.storage_dir = p.to_path_buf();
                }
            }
            if ui.button("☆").on_hover_text("Ordner zu Favoriten hinzufügen").clicked() {
                let s = self.storage_dir.to_string_lossy().to_string();
                if !self.prefs.favorites.contains(&s) {
                    self.prefs.favorites.push(s);
                    self.save_prefs();
                }
            }
            let mut s = self.storage_dir.to_string_lossy().to_string();
            if ui.add(egui::TextEdit::singleline(&mut s).desired_width((ui.available_width() - 130.0).max(60.0))).lost_focus() {
                let p = PathBuf::from(&s);
                if p.is_dir() {
                    self.storage_dir = p;
                }
            }
            if ui.button("Alle importieren").on_hover_text("Alle Medien dieses Ordners in den Media Pool").clicked() {
                let d = self.storage_dir.clone();
                self.import_files(vec![d]);
            }
        });
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.set_max_width(150.0);
            egui::ScrollArea::vertical().id_salt("locs").show(ui, |ui| {
                ui.label(RichText::new("Orte").color(TXT_DIM).size(11.0));
                let mut locs: Vec<(String, PathBuf)> = vec![];
                if let Ok(h) = std::env::var("USERPROFILE") {
                    let h = PathBuf::from(h);
                    for (n, sub) in [("Desktop", "Desktop"), ("Videos", "Videos"), ("Dokumente", "Documents"), ("Bilder", "Pictures"), ("Musik", "Music"), ("Downloads", "Downloads")] {
                        locs.push((n.into(), h.join(sub)));
                    }
                }
                for d in b'C'..=b'Z' {
                    let p = PathBuf::from(format!("{}:\\", d as char));
                    if p.exists() {
                        locs.push((format!("Laufwerk {}:", d as char), p));
                    }
                }
                for (n, p) in locs {
                    if ui.selectable_label(self.storage_dir == p, format!("📁 {n}")).clicked() {
                        self.storage_dir = p;
                    }
                }
                if !self.prefs.favorites.is_empty() {
                    ui.label(RichText::new("Favoriten").color(TXT_DIM).size(11.0));
                    let favs = self.prefs.favorites.clone();
                    for f in favs {
                        let name = PathBuf::from(&f).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(f.clone());
                        let r = ui.selectable_label(self.storage_dir == PathBuf::from(&f), format!("★ {name}"));
                        if r.clicked() {
                            self.storage_dir = PathBuf::from(&f);
                        }
                        r.context_menu(|ui| {
                            if ui.button("Aus Favoriten entfernen").clicked() {
                                self.prefs.favorites.retain(|x| x != &f);
                                self.save_prefs();
                                ui.close();
                            }
                        });
                    }
                }
            });
            let ui = &mut cols[1];
            egui::ScrollArea::vertical().id_salt("files").show(ui, |ui| {
                let mut entries: Vec<PathBuf> = std::fs::read_dir(&self.storage_dir).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
                entries.sort_by_key(|p| (!p.is_dir(), p.file_name().map(|n| n.to_string_lossy().to_lowercase())));
                let mut shown = 0;
                for p in entries {
                    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    if name.starts_with('.') || name.starts_with('$') {
                        continue;
                    }
                    let is_dir = p.is_dir();
                    let ps = p.to_string_lossy().to_string();
                    if !is_dir && !crate::media::is_media_file(&ps) {
                        continue;
                    }
                    shown += 1;
                    let icon = if is_dir {
                        "📁"
                    } else {
                        let e = crate::media::ext_of(&ps);
                        if crate::media::AUDIO_EXT.contains(&e.as_str()) {
                            "🎵"
                        } else if crate::media::IMAGE_EXT.contains(&e.as_str()) {
                            "🖼"
                        } else {
                            "🎞"
                        }
                    };
                    let sel = self.storage_sel.as_ref() == Some(&p);
                    let r = ui.selectable_label(sel, format!("{icon} {name}"));
                    if r.clicked() {
                        self.storage_sel = Some(p.clone());
                    }
                    if r.double_clicked() {
                        if is_dir {
                            self.storage_dir = p.clone();
                        } else {
                            self.import_files(vec![p.clone()]);
                        }
                    }
                    if r.drag_started() && !is_dir {
                        // drag file into pool = import
                        ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("storage_drag"), ps.clone()));
                    }
                    r.context_menu(|ui| {
                        if ui.button("Zum Media Pool hinzufügen").clicked() {
                            self.import_files(vec![p.clone()]);
                            ui.close();
                        }
                        if ui.button("Im Explorer zeigen").clicked() {
                            let _ = !crate::dlg::headless() && std::process::Command::new("explorer").arg("/select,").arg(&p).spawn().is_ok();
                            ui.close();
                        }
                    });
                }
                if shown == 0 {
                    ui.label(RichText::new("Keine Medien in diesem Ordner").color(TXT_DIM));
                }
            });
        });
    }

    pub fn bins_tree(&mut self, ui: &mut Ui) {
        panel_title(ui, "Bins");
        ui.horizontal(|ui| {
            if ui.small_button("+ Bin").clicked() {
                self.queue.push(Action::NewBin);
            }
            if ui.small_button("Import").clicked() {
                self.queue.push(Action::ImportMedia);
            }
        });
        egui::ScrollArea::vertical().id_salt("bins").show(ui, |ui| {
            let bins = self.project.bins.clone();
            fn show(app: &mut App, ui: &mut Ui, bins: &[Bin], parent: Option<Id>, depth: usize) {
                for b in bins.iter().filter(|b| b.parent == parent) {
                    let count = app.project.media.iter().filter(|m| m.bin == b.id).count();
                    let r = ui.horizontal(|ui| {
                        ui.add_space(depth as f32 * 12.0);
                        ui.selectable_label(app.current_bin == b.id, format!("▸ {}  ({count})", b.name))
                    });
                    let r = r.inner;
                    if r.clicked() {
                        app.current_bin = b.id;
                    }
                    // accept media drops
                    if r.hovered() && ui.input(|i| i.pointer.any_released()) {
                        if let Some(item) = egui::DragAndDrop::take_payload::<DragItem>(ui.ctx()) {
                            if let DragItem::Media(ids) = &*item {
                                for id in ids {
                                    if let Some(m) = app.project.media_mut(*id) {
                                        m.bin = b.id;
                                    }
                                }
                                app.label("In Bin verschieben");
                            }
                        }
                    }
                    let bid = b.id;
                    let bname = b.name.clone();
                    r.context_menu(|ui| {
                        if ui.button("Umbenennen …").clicked() {
                            app.dialog = Some(Dialog::Rename { what: RenameTarget::Bin(bid), text: bname.clone() });
                            ui.close();
                        }
                        if ui.button("Unter-Bin anlegen").clicked() {
                            let id = app.project.id();
                            app.project.bins.push(Bin { id, name: "Neuer Bin".into(), parent: Some(bid), smart: false });
                            app.label("Neuer Bin");
                            ui.close();
                        }
                        if bid != 1 && ui.button("Bin löschen (Inhalt nach Master)").clicked() {
                            app.project.bins.retain(|x| x.id != bid);
                            for m in app.project.media.iter_mut() {
                                if m.bin == bid {
                                    m.bin = 1;
                                }
                            }
                            for x in app.project.bins.iter_mut() {
                                if x.parent == Some(bid) {
                                    x.parent = Some(1);
                                }
                            }
                            app.current_bin = 1;
                            app.label("Bin löschen");
                            ui.close();
                        }
                    });
                    show(app, ui, bins, Some(b.id), depth + 1);
                }
            }
            show(self, ui, &bins, None, 0);
            ui.add_space(8.0);
            ui.label(RichText::new("Intelligente Bins").color(TXT_DIM).size(11.0));
            for (i, n) in ["Alle Videos", "Alle Audios", "Alle Standbilder", "Markierte Clips (Flagge)", "Timelines"].iter().enumerate() {
                let id = u64::MAX - i as u64;
                if ui.selectable_label(self.current_bin == id, format!("◆ {n}")).clicked() {
                    self.current_bin = id;
                }
            }
            if !self.project.ext.smart_bins.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("Smart Bins").color(TXT_DIM).size(11.0));
            }
            for sb in self.project.ext.smart_bins.clone() {
                let n = self.project.media.iter().filter(|m| sb.matches(m)).count();
                let r = ui.selectable_label(self.current_bin == sb.id, format!("◇ {}  ({n})", sb.name));
                if r.clicked() {
                    self.current_bin = sb.id;
                }
                r.on_hover_text(format!("enthält „{}“", sb.text)).context_menu(|ui| {
                    if ui.button("Smart Bin löschen").clicked() {
                        self.project.ext.smart_bins.retain(|x| x.id != sb.id);
                        if self.current_bin == sb.id {
                            self.current_bin = 1;
                        }
                        self.label("Smart Bin löschen");
                        self.notify(format!("Smart Bin „{}“ gelöscht", sb.name));
                        ui.close();
                    }
                });
            }
            if ui.small_button("+ Smart Bin").clicked() {
                self.queue.push(Action::NewSmartBin);
            }
        });
    }

    fn pool_items(&self) -> Vec<MediaItem> {
        let q = self.pool_search.to_lowercase();
        let cb = self.current_bin;
        self.project
            .media
            .iter()
            .filter(|m| match cb {
                x if x == u64::MAX => m.kind == MediaKind::Video,
                x if x == u64::MAX - 1 => m.kind == MediaKind::Audio || m.has_audio,
                x if x == u64::MAX - 2 => m.kind == MediaKind::Image,
                x if x == u64::MAX - 3 => m.flagged,
                x if x == u64::MAX - 4 => false,
                x if self.project.ext.smart_bins.iter().any(|b| b.id == x) => self.project.ext.smart_bins.iter().find(|b| b.id == x).is_some_and(|b| b.matches(m)),
                _ => m.bin == cb,
            })
            .filter(|m| q.is_empty() || m.name.to_lowercase().contains(&q) || m.keywords.to_lowercase().contains(&q) || m.comments.to_lowercase().contains(&q))
            .cloned()
            .collect()
    }

    /// media pool: thumbnails or list of the current bin, with timelines
    pub fn media_pool(&mut self, ui: &mut Ui, compact: bool) {
        ui.horizontal(|ui| {
            if !compact {
                let bn = self.project.bins.iter().find(|b| b.id == self.current_bin).map(|b| b.name.clone()).or_else(|| self.project.ext.smart_bins.iter().find(|b| b.id == self.current_bin).map(|b| b.name.clone())).unwrap_or_else(|| "Intelligenter Bin".into());
                ui.label(RichText::new(format!("Media Pool – {bn}")).size(12.0));
            }
            if compact {
                egui::ComboBox::from_id_salt("binsel").width(110.0).selected_text(self.project.bins.iter().find(|b| b.id == self.current_bin).map(|b| b.name.clone()).unwrap_or("Bin".into())).show_ui(ui, |ui| {
                    for b in self.project.bins.clone() {
                        ui.selectable_value(&mut self.current_bin, b.id, b.name);
                    }
                });
            }
            ui.add(egui::TextEdit::singleline(&mut self.pool_search).hint_text("🔍 Suchen").desired_width(110.0));
            if ui.selectable_label(!self.pool_list_view, "▦").on_hover_text("Miniaturansicht").clicked() {
                self.pool_list_view = false;
            }
            if ui.selectable_label(self.pool_list_view, "☰").on_hover_text("Listenansicht").clicked() {
                self.pool_list_view = true;
            }
            if ui.small_button("+").on_hover_text("Medien importieren (Strg+I)").clicked() {
                self.queue.push(Action::ImportMedia);
            }
        });
        let items = self.pool_items();
        let fps = self.fps();
        let ctx = ui.ctx().clone();
        let resp_area = egui::ScrollArea::vertical().id_salt(("pool", compact)).auto_shrink([false, false]).show(ui, |ui| {
            // timelines in master bin
            let show_tl = self.current_bin == 1 || self.current_bin == u64::MAX - 4;
            if self.pool_list_view {
                egui::Grid::new(("poolgrid", compact)).striped(true).num_columns(6).show(ui, |ui| {
                    for h in ["Name", "Typ", "Dauer", "Format", "Bildrate", "Codec"] {
                        ui.label(RichText::new(h).size(11.0).color(TXT_DIM));
                    }
                    ui.end_row();
                    if show_tl {
                        for t in self.project.timelines.clone() {
                            let r = ui.selectable_label(t.id == self.project.current_timeline, format!("⧉ {}", t.name));
                            if r.double_clicked() || r.clicked() && compact {
                                self.stop();
                                self.project.current_timeline = t.id;
                                self.sel.clear();
                            }
                            self.timeline_item_menu(&r, &t);
                            ui.label("Timeline");
                            ui.label(fmt_tc(t.end(), fps));
                            ui.label("");
                            ui.label("");
                            ui.label("");
                            ui.end_row();
                        }
                    }
                    for m in &items {
                        let sel = self.sel_media.contains(&m.id);
                        let [r, g, b] = m.color.rgb();
                        let r = ui.add(egui::Button::selectable(sel, RichText::new(format!("{} {}", if m.flagged { "⚑" } else { "■" }, m.name)).color(if m.color == ClipColor::None { TXT } else { Color32::from_rgb(r, g, b) })).sense(Sense::click_and_drag()));
                        self.pool_item_interact(&ctx, &r, m);
                        ui.label(m.kind_name());
                        ui.label(fmt_tc((m.duration * fps) as i64, fps));
                        ui.label(if m.width > 0 { format!("{}×{}", m.width, m.height) } else { String::new() });
                        ui.label(if m.kind == MediaKind::Video { format!("{:.3}", m.fps) } else { String::new() });
                        ui.label(&m.codec);
                        ui.end_row();
                    }
                });
            } else {
                let tile = if compact { vec2(112.0, 86.0) } else { vec2(132.0, 100.0) };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    if show_tl {
                        for t in self.project.timelines.clone() {
                            let (rect, r) = ui.allocate_exact_size(tile, Sense::click());
                            let p = ui.painter_at(rect);
                            let on = t.id == self.project.current_timeline;
                            p.rect_filled(rect, 3.0, if on { BG3 } else { BG2 });
                            let ir = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(tile.x - 8.0, tile.y - 26.0));
                            p.rect_filled(ir, 2.0, Color32::from_rgb(25, 25, 30));
                            for k in 0..3 {
                                let y = ir.top() + 10.0 + k as f32 * 12.0;
                                p.rect_filled(Rect::from_min_size(pos2(ir.left() + 8.0 + k as f32 * 6.0, y), vec2(ir.width() * 0.6, 8.0)), 1.0, if k == 2 { Color32::from_rgb(40, 120, 80) } else { Color32::from_rgb(52, 96, 150) });
                            }
                            p.text(pos2(rect.left() + 5.0, rect.bottom() - 11.0), Align2::LEFT_CENTER, format!("⧉ {}", t.name), FontId::proportional(11.0), if on { ACCENT } else { TXT });
                            if r.double_clicked() || r.clicked() {
                                self.stop();
                                self.project.current_timeline = t.id;
                                self.sel.clear();
                            }
                            self.timeline_item_menu(&r, &t);
                        }
                    }
                    for m in &items {
                        let (rect, r) = ui.allocate_exact_size(tile, Sense::click_and_drag());
                        let sel = self.sel_media.contains(&m.id);
                        let p = ui.painter_at(rect);
                        p.rect_filled(rect, 3.0, if sel { Color32::from_rgb(70, 60, 50) } else { BG2 });
                        if sel {
                            p.rect_stroke(rect, 3.0, Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
                        }
                        let ir = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(tile.x - 8.0, tile.y - 26.0));
                        p.rect_filled(ir, 2.0, Color32::BLACK);
                        match self.thumb(&ctx, m) {
                            Some(t) => {
                                let fr = crate::viewer::fit_rect(ir, 16.0 / 9.0);
                                p.image(t, fr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                            }
                            None => {
                                let icon = match m.kind {
                                    MediaKind::Audio => "🎵",
                                    MediaKind::Compound => "⧉",
                                    _ => "🎞",
                                };
                                p.text(ir.center(), Align2::CENTER_CENTER, icon, FontId::proportional(22.0), TXT_DIM);
                            }
                        }
                        if m.has_audio && m.kind == MediaKind::Video {
                            p.text(ir.right_bottom() - vec2(3.0, 2.0), Align2::RIGHT_BOTTOM, "♪", FontId::proportional(11.0), Color32::from_rgb(140, 230, 170));
                        }
                        if m.flagged {
                            p.text(ir.left_top() + vec2(3.0, 2.0), Align2::LEFT_TOP, "⚑", FontId::proportional(11.0), ACCENT);
                        }
                        if m.color != ClipColor::None {
                            let [r, g, b] = m.color.rgb();
                            p.rect_filled(Rect::from_min_size(pos2(rect.left() + 4.0, rect.bottom() - 21.0), vec2(tile.x - 8.0, 2.0)), 0.0, Color32::from_rgb(r, g, b));
                        }
                        let name: String = if m.name.chars().count() > 18 { m.name.chars().take(17).collect::<String>() + "…" } else { m.name.clone() };
                        p.text(pos2(rect.left() + 5.0, rect.bottom() - 11.0), Align2::LEFT_CENTER, name, FontId::proportional(10.5), TXT);
                        p.text(pos2(rect.right() - 4.0, rect.bottom() - 11.0), Align2::RIGHT_CENTER, fmt_secs(m.duration), FontId::proportional(9.0), TXT_DIM);
                        if m.mark_in.is_some() || m.mark_out.is_some() {
                            let a = m.mark_in.unwrap_or(0.0) / m.duration.max(0.01);
                            let b = m.mark_out.unwrap_or(m.duration) / m.duration.max(0.01);
                            p.rect_filled(Rect::from_min_max(pos2(ir.left() + a as f32 * ir.width(), ir.bottom() - 3.0), pos2(ir.left() + b as f32 * ir.width(), ir.bottom())), 0.0, Color32::from_rgb(200, 200, 210));
                        }
                        self.pool_item_interact(&ctx, &r, m);
                    }
                });
            }
            if items.is_empty() && !show_tl {
                ui.label(RichText::new("Keine Clips. Dateien hierher ziehen oder „+“ zum Importieren.").color(TXT_DIM));
            }
        });
        // drop from media storage list
        let area = resp_area.inner_rect;
        if ui.input(|i| i.pointer.any_released()) && ui.rect_contains_pointer(area) {
            let p: Option<String> = ctx.memory_mut(|m| m.data.remove_temp(egui::Id::new("storage_drag")));
            if let Some(p) = p {
                self.import_files(vec![PathBuf::from(p)]);
            }
        }
        let r = ui.interact(area, ui.id().with("poolbg"), Sense::click());
        r.context_menu(|ui| {
            for a in [Action::ImportMedia, Action::ImportFolder, Action::NewBin, Action::NewTimeline, Action::RelinkMedia] {
                self.mi(ui, a);
            }
            ui.separator();
            ui.menu_button("Titel/Generator anlegen", |ui| {
                for k in TitleKind::ALL {
                    if ui.button(format!("Titel: {}", k.name())).clicked() {
                        self.add_generated_media(MediaKind::Title, None, Some(k));
                        self.label("Titel anlegen");
                        ui.close();
                    }
                }
                for k in GeneratorKind::ALL {
                    if ui.button(format!("Generator: {}", k.name())).clicked() {
                        self.add_generated_media(MediaKind::Generator, Some(k), None);
                        self.label("Generator anlegen");
                        ui.close();
                    }
                }
            });
        });
    }

    fn timeline_item_menu(&mut self, r: &egui::Response, t: &Timeline) {
        let tid = t.id;
        let name = t.name.clone();
        r.context_menu(|ui| {
            if ui.button("Öffnen").clicked() {
                self.stop();
                self.project.current_timeline = tid;
                ui.close();
            }
            if ui.button("Umbenennen …").clicked() {
                self.dialog = Some(Dialog::Rename { what: RenameTarget::Timeline(tid), text: name.clone() });
                ui.close();
            }
            if ui.button("Duplizieren").clicked() {
                self.project.current_timeline = tid;
                self.queue.push(Action::DuplicateTimeline);
                ui.close();
            }
            if self.project.timelines.len() > 1 && ui.button("Löschen").clicked() {
                self.project.timelines.retain(|x| x.id != tid);
                self.project.media.retain(|m| m.compound_timeline != Some(tid));
                self.ensure_timeline();
                self.sel.clear();
                self.label("Timeline löschen");
                ui.close();
            }
        });
    }

    fn pool_item_interact(&mut self, ctx: &egui::Context, r: &egui::Response, m: &MediaItem) {
        let mods = ctx.input(|i| i.modifiers);
        if r.clicked() {
            if mods.command {
                if !self.sel_media.remove(&m.id) {
                    self.sel_media.insert(m.id);
                }
            } else {
                self.sel_media.clear();
                self.sel_media.insert(m.id);
            }
            if self.page == Page::Cut || self.page == Page::Media {
                self.source.media = Some(m.id);
                self.source.pos = m.mark_in.unwrap_or(0.0);
            }
        }
        if r.double_clicked() {
            if m.kind == MediaKind::Compound {
                if let Some(t) = m.compound_timeline {
                    self.stop();
                    self.project.current_timeline = t;
                    self.notify("Zusammengesetzten Clip geöffnet – über Media Pool zur Haupttimeline zurück");
                    return;
                }
            }
            self.source.media = Some(m.id);
            self.source.pos = m.mark_in.unwrap_or(0.0);
            self.show_source = true;
        }
        if r.drag_started() {
            if !self.sel_media.contains(&m.id) {
                self.sel_media.clear();
                self.sel_media.insert(m.id);
            }
            let mut ids: Vec<Id> = self.sel_media.iter().cloned().collect();
            ids.sort();
            egui::DragAndDrop::set_payload(ctx, DragItem::Media(ids));
        }
        let mid = m.id;
        let path = m.path.clone();
        let name = m.name.clone();
        r.context_menu(|ui| {
            if !self.sel_media.contains(&mid) {
                self.sel_media.clear();
                self.sel_media.insert(mid);
            }
            if ui.button("Im Quell-Viewer öffnen").clicked() {
                self.source.media = Some(mid);
                self.source.pos = 0.0;
                ui.close();
            }
            if ui.button("Am Ende der Timeline anhängen").clicked() {
                self.queue.push(Action::AppendEdit);
                self.source.media = None;
                ui.close();
            }
            if ui.button("Neue Timeline mit ausgewählten Clips").clicked() {
                let n = self.project.timelines.len() + 1;
                self.dialog = Some(Dialog::NewTimeline { name: format!("Timeline {n}"), v: 1, a: 2, from_selection: true });
                ui.close();
            }
            if ui.button("Mehrkamera-Clip aus Auswahl erstellen (Ton-Sync)").on_hover_text("Ausgewählte Kameras und Ton werden über den Ton synchronisiert und als Mehrkamera-Clip am Playhead eingefügt").clicked() {
                self.queue.push(Action::CreateMulticam);
                ui.close();
            }
            if ui.button("Arbeitskopien erzeugen").on_hover_text("Kleine Arbeitskopie für flüssige Wiedergabe – das Rendern nutzt immer das Original").clicked() {
                self.queue.push(Action::CreateProxies);
                ui.close();
            }
            ui.separator();
            if ui.button("Umbenennen …").clicked() {
                self.dialog = Some(Dialog::Rename { what: RenameTarget::Media(mid), text: name.clone() });
                ui.close();
            }
            ui.menu_button("Clipfarbe", |ui| {
                for c in ClipColor::ALL {
                    let [r, g, b] = c.rgb();
                    if ui.button(RichText::new(format!("■ {}", c.name())).color(Color32::from_rgb(r, g, b))).clicked() {
                        for id in self.sel_media.clone() {
                            if let Some(m) = self.project.media_mut(id) {
                                m.color = c;
                            }
                        }
                        self.label("Clipfarbe");
                        ui.close();
                    }
                }
            });
            ui.menu_button("In Bin verschieben", |ui| {
                for b in self.project.bins.clone() {
                    if ui.button(&b.name).clicked() {
                        for id in self.sel_media.clone() {
                            if let Some(m) = self.project.media_mut(id) {
                                m.bin = b.id;
                            }
                        }
                        self.label("In Bin verschieben");
                        ui.close();
                    }
                }
            });
            if ui.button("Flagge an/aus").clicked() {
                for id in self.sel_media.clone() {
                    if let Some(m) = self.project.media_mut(id) {
                        m.flagged = !m.flagged;
                    }
                }
                self.label("Flagge");
                ui.close();
            }
            if !path.is_empty() && ui.button("Im Explorer zeigen").clicked() {
                let _ = !crate::dlg::headless() && std::process::Command::new("explorer").arg("/select,").arg(&path).spawn().is_ok();
                ui.close();
            }
            if !path.is_empty() && ui.button("Fehlende Medien suchen …").clicked() {
                self.queue.push(Action::RelinkMedia);
                ui.close();
            }
            ui.separator();
            if ui.button("Aus Media Pool entfernen").clicked() {
                self.delete_selected_media();
                ui.close();
            }
        });
    }

    pub fn metadata_panel(&mut self, ui: &mut Ui) {
        panel_title(ui, "Metadaten");
        let id = self.sel_media.iter().next().cloned().or(self.source.media);
        let Some(id) = id else {
            ui.label(RichText::new("Kein Clip ausgewählt").color(TXT_DIM));
            return;
        };
        let fps = self.fps();
        let Some(m) = self.project.media_mut(id) else { return };
        egui::ScrollArea::vertical().id_salt("meta").show(ui, |ui| {
            egui::Grid::new("metagrid").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut m.name);
                ui.end_row();
                ui.label("Datei");
                ui.label(RichText::new(&m.path).size(10.5).color(TXT_DIM));
                ui.end_row();
                ui.label("Typ");
                ui.label(m.kind_name());
                ui.end_row();
                ui.label("Dauer");
                ui.label(fmt_tc((m.duration * fps) as i64, fps));
                ui.end_row();
                if m.width > 0 {
                    ui.label("Auflösung");
                    ui.label(format!("{} × {}", m.width, m.height));
                    ui.end_row();
                }
                if m.kind == MediaKind::Video {
                    ui.label("Bildrate");
                    ui.label(format!("{:.3} fps", m.fps));
                    ui.end_row();
                }
                ui.label("Video-Codec");
                ui.label(&m.codec);
                ui.end_row();
                if m.has_audio {
                    ui.label("Audio");
                    ui.label(format!("{} · {} Kanäle · {} Hz", m.audio_codec, m.audio_channels, m.sample_rate));
                    ui.end_row();
                }
                if m.file_size > 0 {
                    ui.label("Größe");
                    ui.label(format!("{:.1} MB", m.file_size as f64 / 1_048_576.0));
                    ui.end_row();
                }
                ui.label("Szene");
                ui.text_edit_singleline(&mut m.scene);
                ui.end_row();
                ui.label("Take");
                ui.text_edit_singleline(&mut m.take);
                ui.end_row();
                ui.label("Schlagwörter");
                ui.text_edit_singleline(&mut m.keywords);
                ui.end_row();
                ui.label("Bewertung");
                ui.horizontal(|ui| {
                    for s in 1..=5u8 {
                        let on = m.rating >= s;
                        if ui.add(egui::Button::new(RichText::new(if on { "★" } else { "☆" }).color(if on { ACCENT } else { TXT_DIM })).frame(false)).clicked() {
                            m.rating = if m.rating == s { 0 } else { s };
                        }
                    }
                });
                ui.end_row();
                ui.label("Flagge");
                ui.checkbox(&mut m.flagged, "");
                ui.end_row();
                ui.label("Kommentar");
                ui.add(egui::TextEdit::multiline(&mut m.comments).desired_rows(3));
                ui.end_row();
            });
            if !m.markers.is_empty() {
                section(ui, "Clip-Marker");
                for mk in m.markers.clone() {
                    ui.label(format!("{}  {}", fmt_tc(mk.frame, fps), mk.name));
                }
            }
        });
    }

    // ================================================================ EFFECTS LIBRARY
    pub fn effects_library(&mut self, ui: &mut Ui) {
        panel_title(ui, "Effektbibliothek");
        ui.add(egui::TextEdit::singleline(&mut self.fx_search).hint_text("🔍 Suchen").desired_width(f32::INFINITY));
        let q = self.fx_search.to_lowercase();
        let ok = |n: &str| q.is_empty() || n.to_lowercase().contains(&q);
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().id_salt("fxlib").show(ui, |ui| {
            egui::CollapsingHeader::new("Video-Übergänge").default_open(true).show(ui, |ui| {
                for k in TransitionKind::VIDEO {
                    if !ok(k.name()) {
                        continue;
                    }
                    let r = ui.add(egui::Label::new(format!("⇄ {}", k.name())).sense(Sense::click_and_drag()));
                    if r.drag_started() {
                        egui::DragAndDrop::set_payload(&ctx, DragItem::Transition(k));
                    }
                    if r.double_clicked() {
                        let len = self.project.settings.default_transition_frames;
                        let ids = self.target_clips();
                        for id in ids {
                            if let Some(c) = self.tlm().clip_mut(id) {
                                c.transition_in = Some(Transition { kind: k, frames: len.min(c.duration) });
                            }
                        }
                        self.label("Übergang");
                    }
                    r.on_hover_text("Auf Clip-Anfang/-Ende ziehen oder doppelklicken (ausgewählter Clip)");
                }
            });
            egui::CollapsingHeader::new("Audio-Übergänge").default_open(false).show(ui, |ui| {
                for (n, tip, cross) in [("Kreuzblende zum vorigen Clip", "Klicken: Die ausgewählten Audioclips blenden vom Clip davor herüber", true), ("Ein- und Ausblenden", "Klicken: ausgewählten Audioclips Ein- und Ausblende geben", false)] {
                    if !ok(n) {
                        continue;
                    }
                    let r = ui.add(egui::Label::new(format!("⇄ {n}")).sense(Sense::click())).on_hover_text(tip);
                    if r.clicked() {
                        let len = self.project.settings.default_transition_frames;
                        let ids: Vec<Id> = self.target_clips().into_iter().filter(|id| self.tl().find_clip(*id).map(|x| x.0) == Some(TrackKind::Audio)).collect();
                        for id in &ids {
                            if let Some(c) = self.tlm().clip_mut(*id) {
                                let l = len.min(c.duration);
                                if cross {
                                    c.transition_in = Some(Transition { kind: TransitionKind::AudioCrossfade, frames: l });
                                } else {
                                    c.fade_in = l;
                                    c.fade_out = l;
                                }
                            }
                        }
                        self.label("Audio-Blende");
                        self.notify(if ids.is_empty() { "Bitte einen Audioclip auswählen".to_string() } else { format!("{n}: {} Clip(s)", ids.len()) });
                    }
                }
            });
            egui::CollapsingHeader::new("Titel").default_open(true).show(ui, |ui| {
                for k in TitleKind::ALL {
                    if !ok(k.name()) {
                        continue;
                    }
                    let r = ui.add(egui::Label::new(format!("T {}", k.name())).sense(Sense::click_and_drag()));
                    if r.drag_started() {
                        egui::DragAndDrop::set_payload(&ctx, DragItem::Title(k));
                    }
                    if r.double_clicked() {
                        let mid = self.add_generated_media(MediaKind::Title, None, Some(k));
                        self.source.media = None;
                        self.sel_media.clear();
                        self.sel_media.insert(mid);
                        let saved = self.source.media.take();
                        self.do_edit(EditMode::PlaceOnTop);
                        self.source.media = saved;
                    }
                    r.on_hover_text("In die Timeline ziehen oder doppelklicken");
                }
            });
            egui::CollapsingHeader::new("Generatoren").default_open(true).show(ui, |ui| {
                for k in GeneratorKind::ALL {
                    if !ok(k.name()) {
                        continue;
                    }
                    let r = ui.add(egui::Label::new(format!("▩ {}", k.name())).sense(Sense::click_and_drag()));
                    if r.drag_started() {
                        egui::DragAndDrop::set_payload(&ctx, DragItem::Generator(k));
                    }
                    if r.double_clicked() && k == GeneratorKind::Adjustment {
                        self.add_adjustment();
                    } else if r.double_clicked() {
                        let mid = self.add_generated_media(MediaKind::Generator, Some(k), None);
                        self.sel_media.clear();
                        self.sel_media.insert(mid);
                        let saved = self.source.media.take();
                        self.do_edit(EditMode::Overwrite);
                        self.source.media = saved;
                    }
                }
            });
            egui::CollapsingHeader::new("Effekte").default_open(true).show(ui, |ui| {
                for k in FxKind::ALL {
                    if !ok(k.name()) {
                        continue;
                    }
                    let r = ui.add(egui::Label::new(format!("✦ {}", k.name())).sense(Sense::click_and_drag()));
                    if r.drag_started() {
                        egui::DragAndDrop::set_payload(&ctx, DragItem::Fx(k));
                    }
                    if r.double_clicked() {
                        let ids = self.target_clips();
                        if ids.is_empty() {
                            self.notify("Bitte einen Clip auswählen");
                        }
                        for id in ids {
                            if let Some(c) = self.tlm().clip_mut(id) {
                                c.fx.push(Fx::new(k));
                            }
                        }
                        self.inspector_tab = 2;
                        self.show_inspector = true;
                        self.label("Effekt");
                    }
                    r.on_hover_text("Auf einen Clip ziehen oder doppelklicken");
                }
            });
            self.plugin_library(ui, &ok);
            egui::CollapsingHeader::new("Tonbibliothek").default_open(false).show(ui, |ui| {
                let audio: Vec<MediaItem> = self.project.media.iter().filter(|m| m.kind == MediaKind::Audio).cloned().collect();
                if audio.is_empty() {
                    ui.label(RichText::new("Keine Audiodateien im Projekt").color(TXT_DIM));
                }
                for m in audio {
                    if !ok(&m.name) {
                        continue;
                    }
                    let r = ui.add(egui::Label::new(format!("🎵 {}", m.name)).sense(Sense::click_and_drag()));
                    if r.drag_started() {
                        egui::DragAndDrop::set_payload(&ctx, DragItem::Media(vec![m.id]));
                    }
                    if r.clicked() {
                        self.source.media = Some(m.id);
                        self.source.pos = 0.0;
                    }
                }
            });
        });
    }

    pub fn edit_index(&mut self, ui: &mut Ui) {
        panel_title(ui, "Schnittliste");
        ui.add(egui::TextEdit::singleline(&mut self.edit_index_filter).hint_text("🔍 Filter").desired_width(f32::INFINITY));
        let fps = self.fps();
        let tl = self.tl().clone();
        let q = self.edit_index_filter.to_lowercase();
        egui::ScrollArea::vertical().id_salt("editindex").show(ui, |ui| {
            egui::Grid::new("eidx").striped(true).num_columns(5).show(ui, |ui| {
                for h in ["#", "Spur", "Name", "Start", "Dauer"] {
                    ui.label(RichText::new(h).size(10.5).color(TXT_DIM));
                }
                ui.end_row();
                let mut all: Vec<(String, &Clip)> = vec![];
                for (i, t) in tl.video.iter().enumerate() {
                    all.extend(t.clips.iter().map(|c| (format!("V{}", i + 1), c)));
                }
                for (i, t) in tl.audio.iter().enumerate() {
                    all.extend(t.clips.iter().map(|c| (format!("A{}", i + 1), c)));
                }
                all.sort_by_key(|x| (x.1.start, x.0.clone()));
                for (n, (tr, c)) in all.iter().enumerate() {
                    if !q.is_empty() && !c.name.to_lowercase().contains(&q) {
                        continue;
                    }
                    ui.label(format!("{}", n + 1));
                    ui.label(tr);
                    if ui.selectable_label(self.sel.contains(&c.id), &c.name).clicked() {
                        self.select_clip(c.id, false);
                        self.seek(c.start);
                    }
                    ui.label(RichText::new(fmt_tc(c.start + tl.start_tc, fps)).monospace().size(10.5));
                    ui.label(RichText::new(fmt_tc(c.duration, fps)).monospace().size(10.5));
                    ui.end_row();
                }
                if !tl.markers.is_empty() {
                    ui.label("");
                    ui.label(RichText::new("Marker").color(TXT_DIM));
                    ui.end_row();
                    for m in &tl.markers {
                        ui.label("◆");
                        ui.label("");
                        if ui.selectable_label(false, &m.name).clicked() {
                            self.seek(m.frame);
                        }
                        ui.label(RichText::new(fmt_tc(m.frame + tl.start_tc, fps)).monospace().size(10.5));
                        ui.label(&m.note);
                        ui.end_row();
                    }
                }
            });
        });
    }

    // ================================================================ INSPECTOR
    pub fn inspector(&mut self, ui: &mut Ui) {
        panel_title(ui, "Inspektor");
        let Some(cid) = self.current_clip() else {
            ui.label(RichText::new("Kein Clip ausgewählt").color(TXT_DIM));
            self.timeline_inspector(ui);
            return;
        };
        let fps = self.fps();
        let kind = self.tl().find_clip(cid).map(|x| x.0).unwrap_or(TrackKind::Video);
        let media = self.tl().clip(cid).and_then(|c| self.project.media(c.media).cloned());
        ui.horizontal(|ui| {
            let tabs: &[&str] = if kind == TrackKind::Video { &["Video", "Audio", "Effekte", "Tempo", "Datei"] } else { &["Video", "Audio", "Effekte", "Tempo", "Datei"] };
            for (i, t) in tabs.iter().enumerate() {
                if kind == TrackKind::Audio && i == 0 {
                    continue;
                }
                ui.selectable_value(&mut self.inspector_tab, i, *t);
            }
        });
        if kind == TrackKind::Audio && self.inspector_tab == 0 {
            self.inspector_tab = 1;
        }
        ui.separator();
        let pw = self.project.settings.width as f32;
        let ph = self.project.settings.height as f32;
        let mut changed = false;
        let tab = self.inspector_tab;
        let playhead = self.tl().playhead;
        let mut media_ext: Option<MediaExt> = None;
        let mut seek: Option<i64> = None;
        let Some(c) = self.tlm().clip_mut(cid) else { return };
        egui::ScrollArea::vertical().id_salt("insp").show(ui, |ui| {
            ui.label(RichText::new(&c.name).strong());
            match tab {
                0 => {
                    if let (Some(m), Some(ts)) = (&media, c.title.as_mut()) {
                        section(ui, &format!("Titel – {}", m.title.map(|t| t.name()).unwrap_or("")));
                        changed |= ui.add(egui::TextEdit::multiline(&mut ts.text).desired_rows(3).desired_width(f32::INFINITY)).changed();
                        egui::Grid::new("titlegrid").num_columns(2).show(ui, |ui| {
                            ui.label("Größe");
                            changed |= ui.add(egui::Slider::new(&mut ts.size, 0.01..=0.4)).changed();
                            ui.end_row();
                            ui.label("Farbe");
                            changed |= color_edit_u8(ui, &mut ts.color);
                            ui.end_row();
                            ui.label("Fett");
                            changed |= ui.checkbox(&mut ts.bold, "").changed();
                            ui.end_row();
                            ui.label("Laufweite");
                            changed |= ui.add(egui::Slider::new(&mut ts.tracking, -0.1..=0.5)).changed();
                            ui.end_row();
                            ui.label("Position X");
                            changed |= ui.add(egui::Slider::new(&mut ts.pos_x, -0.5..=0.5)).changed();
                            ui.end_row();
                            ui.label("Position Y");
                            changed |= ui.add(egui::Slider::new(&mut ts.pos_y, -0.5..=0.5)).changed();
                            ui.end_row();
                            ui.label("Hintergrund");
                            changed |= ui.checkbox(&mut ts.background, "").changed();
                            ui.end_row();
                            ui.label("Hintergrundfarbe");
                            changed |= color_edit_u8(ui, &mut ts.bg_color);
                            ui.end_row();
                            let x = &mut ts.x;
                            ui.label("Schriftart");
                            egui::ComboBox::from_id_salt("tfont").width(190.0).height(320.0).selected_text(if x.font.is_empty() { "Segoe UI" } else { &x.font }).show_ui(ui, |ui| {
                                for n in crate::titles::families() {
                                    if ui.selectable_label(x.font == n, &n).clicked() {
                                        x.font = n;
                                        changed = true;
                                    }
                                }
                            });
                            ui.end_row();
                            ui.label("Ausrichtung");
                            ui.horizontal(|ui| {
                                for (i, n) in ["Links", "Mitte", "Rechts"].iter().enumerate() {
                                    changed |= ui.selectable_value(&mut x.align, i as u8, *n).changed();
                                }
                            });
                            ui.end_row();
                            ui.label("Zeilenabstand");
                            changed |= ui.add(egui::Slider::new(&mut x.line_spacing, 0.6..=2.5)).changed();
                            ui.end_row();
                            ui.label("Kontur");
                            ui.horizontal(|ui| {
                                changed |= ui.add(egui::Slider::new(&mut x.outline, 0.0..=0.2)).changed();
                                changed |= color_edit_u8(ui, &mut x.outline_color);
                            });
                            ui.end_row();
                            ui.label("Schatten");
                            ui.horizontal(|ui| {
                                changed |= ui.add(egui::Slider::new(&mut x.shadow, 0.0..=0.3)).changed();
                                changed |= color_edit_u8(ui, &mut x.shadow_color);
                            });
                            ui.end_row();
                            ui.label("Schatten weich");
                            changed |= ui.add(egui::Slider::new(&mut x.shadow_blur, 0.0..=0.3)).changed();
                            ui.end_row();
                            for (n, v) in [("Auftritt", &mut x.anim_in), ("Abgang", &mut x.anim_out)] {
                                ui.label(n);
                                egui::ComboBox::from_id_salt(n).selected_text(TitleStyle::ANIM.get(*v as usize).copied().unwrap_or("?")).show_ui(ui, |ui| {
                                    for (i, a) in TitleStyle::ANIM.iter().enumerate() {
                                        changed |= ui.selectable_value(v, i as u8, *a).changed();
                                    }
                                });
                                ui.end_row();
                            }
                            ui.label("Dauer der Bewegung");
                            changed |= ui.add(egui::DragValue::new(&mut x.anim_frames).range(1..=250).suffix(" Bilder")).changed();
                            ui.end_row();
                        });
                    }
                    let adjust = media.as_ref().is_some_and(|m| m.generator == Some(GeneratorKind::Adjustment));
                    if adjust {
                        section(ui, "Anpassungsclip");
                        ui.label(RichText::new("Farbe, Effekte, Zoom und Deckkraft dieses Clips wirken auf das fertige Bild aller Spuren darunter.").size(11.0).color(TXT_DIM));
                    }
                    if let (Some(m), Some(gs), false) = (&media, c.generator.as_mut(), adjust) {
                        section(ui, &format!("Generator – {}", m.generator.map(|g| g.name()).unwrap_or("")));
                        egui::Grid::new("gengrid").num_columns(2).show(ui, |ui| {
                            ui.label("Farbe 1");
                            changed |= color_edit_u8_3(ui, &mut gs.color_a);
                            ui.end_row();
                            ui.label("Farbe 2");
                            changed |= color_edit_u8_3(ui, &mut gs.color_b);
                            ui.end_row();
                            ui.label("Farbe 3");
                            changed |= color_edit_u8_3(ui, &mut gs.color_c);
                            ui.end_row();
                            ui.label("Farbe 4");
                            changed |= color_edit_u8_3(ui, &mut gs.color_d);
                            ui.end_row();
                            ui.label("Winkel");
                            changed |= ui.add(egui::Slider::new(&mut gs.angle, -180.0..=180.0).suffix("°")).changed();
                            ui.end_row();
                        });
                    }
                    section(ui, "Transformieren");
                    egui::Grid::new("xfgrid").num_columns(2).show(ui, |ui| {
                        // zoom X keeps the aspect: Y follows proportionally
                        let zx_old = c.value_at(KeyParam::ZoomX, playhead);
                        let mut zx_new = zx_old;
                        changed |= kf_row(ui, c, KeyParam::ZoomX, playhead, &mut seek, "Zoom X", |ui, v| ui.add(egui::DragValue::new(v).speed(0.005).range(0.01..=20.0)).changed(), Some(&mut zx_new));
                        if (zx_new - zx_old).abs() > 1e-6 {
                            let zy = c.value_at(KeyParam::ZoomY, playhead) * zx_new / zx_old.max(1e-4);
                            c.edit_value(KeyParam::ZoomY, playhead, zy);
                        }
                        changed |= kf_row(ui, c, KeyParam::ZoomY, playhead, &mut seek, "Zoom Y", |ui, v| ui.add(egui::DragValue::new(v).speed(0.005).range(0.01..=20.0)).changed(), None);
                        changed |= kf_row(ui, c, KeyParam::PosX, playhead, &mut seek, "Position X", |ui, v| ui.add(egui::DragValue::new(v).speed(1.0).range(-pw * 2.0..=pw * 2.0)).changed(), None);
                        changed |= kf_row(ui, c, KeyParam::PosY, playhead, &mut seek, "Position Y", |ui, v| ui.add(egui::DragValue::new(v).speed(1.0).range(-ph * 2.0..=ph * 2.0)).changed(), None);
                        changed |= kf_row(ui, c, KeyParam::Rotation, playhead, &mut seek, "Drehwinkel", |ui, v| ui.add(egui::DragValue::new(v).speed(0.2).range(-360.0..=360.0).suffix("°")).changed(), None);
                        ui.label("Spiegeln");
                        ui.horizontal(|ui| {
                            changed |= ui.checkbox(&mut c.transform.flip_h, "Horizontal").changed();
                            changed |= ui.checkbox(&mut c.transform.flip_v, "Vertikal").changed();
                        });
                        ui.end_row();
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Dynamischer Zoom").on_hover_text("Langsames Hineinzoomen über die ganze Cliplänge (Keyframes auf Anfang und Ende)").clicked() {
                            let last = (c.duration - 1).max(1);
                            c.keys.retain(|k| !matches!(k.param, KeyParam::ZoomX | KeyParam::ZoomY));
                            let z = c.transform.zoom_x;
                            for p in [KeyParam::ZoomX, KeyParam::ZoomY] {
                                c.keys.push(Keyframe { param: p, frame: 0, value: z, ease: true, hold: false });
                                c.keys.push(Keyframe { param: p, frame: last, value: z * 1.15, ease: true, hold: false });
                            }
                            changed = true;
                        }
                        if !c.keys.is_empty() && ui.button("Alle Keyframes löschen").clicked() {
                            c.keys.retain(|k| k.param == KeyParam::Volume);
                            changed = true;
                        }
                    });
                    section(ui, "Beschneiden");
                    egui::Grid::new("cropgrid").num_columns(2).show(ui, |ui| {
                        for (n, p, max) in [("Links", KeyParam::CropLeft, pw), ("Rechts", KeyParam::CropRight, pw), ("Oben", KeyParam::CropTop, ph), ("Unten", KeyParam::CropBottom, ph)] {
                            changed |= kf_row(ui, c, p, playhead, &mut seek, n, |ui, v| ui.add(egui::Slider::new(v, 0.0..=max / 2.0)).changed(), None);
                        }
                    });
                    section(ui, "Zusammensetzung");
                    egui::Grid::new("compgrid").num_columns(2).show(ui, |ui| {
                        ui.label("Modus");
                        egui::ComboBox::from_id_salt("compmode").selected_text(c.transform.composite.name()).show_ui(ui, |ui| {
                            for m in CompositeMode::ALL {
                                changed |= ui.selectable_value(&mut c.transform.composite, m, m.name()).changed();
                            }
                        });
                        ui.end_row();
                        changed |= kf_row(
                            ui,
                            c,
                            KeyParam::Opacity,
                            playhead,
                            &mut seek,
                            "Deckkraft",
                            |ui, v| {
                                let mut op = *v * 100.0;
                                let ch = ui.add(egui::Slider::new(&mut op, 0.0..=100.0).suffix(" %")).changed();
                                *v = op / 100.0;
                                ch
                            },
                            None,
                        );
                    });
                    let t = &mut c.transform;
                    if ui.button("Transformation zurücksetzen").clicked() {
                        *t = Transform::default();
                        c.keys.retain(|k| k.param == KeyParam::Volume);
                        changed = true;
                    }
                    section(ui, "Video-Blenden");
                    egui::Grid::new("vfade").num_columns(2).show(ui, |ui| {
                        ui.label("Einblenden");
                        changed |= ui.add(egui::DragValue::new(&mut c.fade_in).range(0..=c.duration).suffix(" Bilder")).changed();
                        ui.end_row();
                        ui.label("Ausblenden");
                        changed |= ui.add(egui::DragValue::new(&mut c.fade_out).range(0..=c.duration).suffix(" Bilder")).changed();
                        ui.end_row();
                    });
                }
                1 => {
                    section(ui, "Lautstärke");
                    egui::Grid::new("agrid").num_columns(2).show(ui, |ui| {
                        changed |= kf_row(ui, c, KeyParam::Volume, playhead, &mut seek, "Pegel", |ui, v| ui.add(egui::Slider::new(v, -60.0..=12.0).suffix(" dB")).changed(), None);
                        ui.label("Panorama");
                        changed |= ui.add(egui::Slider::new(&mut c.pan, -1.0..=1.0)).changed();
                        ui.end_row();
                        ui.label("Einblenden");
                        changed |= ui.add(egui::DragValue::new(&mut c.fade_in).range(0..=c.duration).suffix(" Bilder")).changed();
                        ui.end_row();
                        ui.label("Ausblenden");
                        changed |= ui.add(egui::DragValue::new(&mut c.fade_out).range(0..=c.duration).suffix(" Bilder")).changed();
                        ui.end_row();
                    });
                    if kind == TrackKind::Video {
                        ui.label(RichText::new("Hinweis: Ton liegt auf den Audiospuren (verknüpfter Clip).").size(11.0).color(TXT_DIM));
                    }
                }
                2 => {
                    section(ui, "Übergänge");
                    for (lbl, tr) in [("Anfang", &mut c.transition_in), ("Ende", &mut c.transition_out)] {
                        ui.horizontal(|ui| {
                            ui.label(lbl);
                            let mut on = tr.is_some();
                            if ui.checkbox(&mut on, "").changed() {
                                *tr = if on { Some(Transition { kind: if kind == TrackKind::Audio { TransitionKind::AudioCrossfade } else { TransitionKind::CrossDissolve }, frames: 25 }) } else { None };
                                changed = true;
                            }
                            if let Some(t) = tr {
                                egui::ComboBox::from_id_salt(("trk", lbl)).selected_text(t.kind.name()).show_ui(ui, |ui| {
                                    let sound = [TransitionKind::AudioCrossfade];
                                    for k in if kind == TrackKind::Audio { &sound[..] } else { &TransitionKind::VIDEO[..] } {
                                        changed |= ui.selectable_value(&mut t.kind, *k, k.name()).changed();
                                    }
                                });
                                changed |= ui.add(egui::DragValue::new(&mut t.frames).range(1..=500).suffix(" B")).changed();
                            }
                        });
                    }
                    if kind == TrackKind::Audio {
                        ui.label(RichText::new("Klangeffekte liegen auf der Spur: im Mischpult auf „Kanalzug“ klicken.").size(11.0).color(TXT_DIM));
                        return;
                    }
                    section(ui, "Effekte");
                    let mut remove = None;
                    let mut up = None;
                    for i in 0..c.fx.len() {
                        let k = c.fx[i].kind;
                        ui.horizontal(|ui| {
                            let name = c.fx[i].name();
                            changed |= ui.checkbox(&mut c.fx[i].enabled, name).changed();
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("🗑").on_hover_text("Effekt entfernen").clicked() {
                                    remove = Some(i);
                                }
                                if i > 0 && ui.small_button("⬆").on_hover_text("Früher anwenden").clicked() {
                                    up = Some(i);
                                }
                                if ui.small_button("↺").on_hover_text("Werte zurücksetzen").clicked() {
                                    let on = c.fx[i].enabled;
                                    let ofx = c.fx[i].ofx.take().map(|mut o| {
                                        o.vals.clear();
                                        o
                                    });
                                    c.fx[i] = Fx { enabled: on, ofx, ..Fx::new(k) };
                                    c.keys.retain(|x| x.param != KeyParam::Fx(i as u8));
                                    changed = true;
                                }
                            });
                        });
                        egui::Grid::new(("fxgrid", i)).num_columns(2).show(ui, |ui| {
                            let (a, b) = k.amount_range();
                            changed |= kf_row(ui, c, KeyParam::Fx(i as u8), playhead, &mut seek, if k == FxKind::Plugin { "Anteil" } else { "Stärke" }, |ui, v| ui.add(egui::Slider::new(v, a..=b)).changed(), None);
                            for (pi, (name, lo, hi, _)) in k.params().iter().enumerate() {
                                ui.label(*name);
                                let mut v = c.fx[i].get(pi);
                                if ui.add(egui::Slider::new(&mut v, *lo..=*hi)).changed() {
                                    c.fx[i].set(pi, v);
                                    changed = true;
                                }
                                ui.end_row();
                            }
                        });
                        let (id, len, rel) = (c.id, c.duration, (playhead - c.start).clamp(0, (c.duration - 1).max(0)));
                        if let Some(o) = &mut c.fx[i].ofx {
                            let shot = crate::ofx::Shot { key: crate::ofx::place_key(id, i, o), time: rel, len, fps, scale: 1.0 };
                            changed |= crate::ofx_ui::controls(ui, o, shot, (pw as f64, ph as f64));
                        }
                    }
                    if let Some(i) = remove {
                        c.fx.remove(i);
                        // the keyframes follow their effect
                        c.keys.retain(|k| k.param != KeyParam::Fx(i as u8));
                        for k in c.keys.iter_mut() {
                            if let KeyParam::Fx(n) = &mut k.param {
                                if *n as usize > i {
                                    *n -= 1;
                                }
                            }
                        }
                        changed = true;
                    }
                    if let Some(i) = up {
                        c.fx.swap(i, i - 1);
                        for k in c.keys.iter_mut() {
                            if let KeyParam::Fx(n) = &mut k.param {
                                *n = match *n as usize {
                                    x if x == i => i as u8 - 1,
                                    x if x + 1 == i => i as u8,
                                    x => x as u8,
                                };
                            }
                        }
                        changed = true;
                    }
                    ui.menu_button("+ Effekt hinzufügen", |ui| {
                        for k in FxKind::ALL {
                            if ui.button(k.name()).clicked() {
                                c.fx.push(Fx::new(k));
                                changed = true;
                                ui.close();
                            }
                        }
                        for p in crate::ofx::list().iter().filter(|p| p.error.is_empty()) {
                            if ui.button(format!("🔌 {}", p.label)).clicked() {
                                c.fx.push(Fx::plugin(p));
                                changed = true;
                                ui.close();
                            }
                        }
                    });
                    if c.fx.is_empty() {
                        ui.label(RichText::new("Effekte aus der Bibliothek auf den Clip ziehen.").size(11.0).color(TXT_DIM));
                    }
                }
                3 => {
                    section(ui, "Tempo");
                    let ramp = c.is_animated(KeyParam::Speed);
                    let mut pct = c.speed * 100.0;
                    if ui.add_enabled(!ramp, egui::Slider::new(&mut pct, 5.0..=1000.0).logarithmic(true).suffix(" %").text("Geschwindigkeit")).changed() {
                        let old_len = c.source_len(fps);
                        c.speed = pct / 100.0;
                        c.duration = ((old_len / c.speed) * fps).round().max(1.0) as i64;
                        changed = true;
                    }
                    changed |= ui.checkbox(&mut c.reverse, "Rückwärts").changed();
                    changed |= ui.checkbox(&mut c.freeze, "Als Standbild halten").changed();
                    section(ui, "Tempo-Rampe");
                    egui::Grid::new("ramp").num_columns(2).show(ui, |ui| {
                        changed |= kf_row(
                            ui,
                            c,
                            KeyParam::Speed,
                            playhead,
                            &mut seek,
                            "Tempo hier",
                            |ui, v| {
                                let mut p = *v * 100.0;
                                let ch = ui.add_enabled(ramp, egui::Slider::new(&mut p, 5.0..=1000.0).logarithmic(true).suffix(" %")).on_disabled_hover_text("Erst mit der Raute einen Keyframe setzen").changed();
                                *v = p / 100.0;
                                ch
                            },
                            None,
                        );
                    });
                    ui.label(RichText::new("Mit Keyframes ändert sich das Tempo innerhalb des Clips; seine Länge in der Timeline bleibt. Fertige Rampen: Menü Clip → Tempo-Rampe.").size(11.0).color(TXT_DIM));
                    section(ui, "Zwischenbilder und Ton");
                    if kind == TrackKind::Video {
                        for (i, (n, tip)) in [("Bilder wiederholen", "Schnell, kann bei Zeitlupe ruckeln"), ("Bilder überblenden", "Weicher, leicht verwischt"), ("Bewegung berechnen", "Erzeugt echte Zwischenbilder; rechnet länger. Während der Wiedergabe wird nur überblendet")].iter().enumerate() {
                            changed |= ui.radio_value(&mut c.ext.retime, i as u8, *n).on_hover_text(*tip).changed();
                        }
                    }
                    changed |= ui.checkbox(&mut c.ext.tape_pitch, "Tonhöhe ändert sich mit dem Tempo (wie beim Tonband)").changed();
                    ui.separator();
                    ui.label(format!("Dauer: {}", fmt_tc(c.duration, fps)));
                    ui.label(format!("Quell-In: {}", fmt_secs(c.source_in)));
                }
                _ => {
                    section(ui, "Datei");
                    if let Some(m) = &media {
                        egui::Grid::new("filegrid").num_columns(2).show(ui, |ui| {
                            ui.label("Name");
                            ui.label(&m.name);
                            ui.end_row();
                            ui.label("Pfad");
                            ui.label(RichText::new(&m.path).size(10.0));
                            ui.end_row();
                            ui.label("Typ");
                            ui.label(m.kind_name());
                            ui.end_row();
                            ui.label("Codec");
                            ui.label(&m.codec);
                            ui.end_row();
                            ui.label("Auflösung");
                            ui.label(format!("{}×{}", m.width, m.height));
                            ui.end_row();
                            ui.label("Bildrate");
                            ui.label(format!("{:.3}", m.fps));
                            ui.end_row();
                            ui.label("Clip-Start");
                            ui.label(fmt_tc(c.start, fps));
                            ui.end_row();
                            ui.label("Dauer");
                            ui.label(fmt_tc(c.duration, fps));
                            ui.end_row();
                        });
                    }
                    if let Some((m, r)) = media.as_ref().and_then(|m| Some((m, m.ext.raw.as_ref()?))) {
                        section(ui, "RAW-Entwicklung");
                        let mut r2 = r.clone();
                        egui::Grid::new("rawdev").num_columns(2).show(ui, |ui| {
                            ui.label("Belichtung");
                            ui.add(egui::Slider::new(&mut r2.exposure, -4.0..=4.0).max_decimals(2).suffix(" Blenden"));
                            ui.end_row();
                            ui.label("Weißabgleich");
                            let mut own = r2.kelvin > 0.0;
                            if ui.checkbox(&mut own, "selbst einstellen").on_hover_text("Sonst gilt die Einstellung der Kamera").changed() {
                                r2.kelvin = if own { crate::media::shot_kelvin(&m.path).map_or(5600.0, |k| (k / 50.0).round() as f32 * 50.0) } else { 0.0 };
                            }
                            ui.end_row();
                            ui.label("Farbtemperatur");
                            ui.add_enabled(own && r2.kelvin > 0.0, egui::Slider::new(&mut r2.kelvin, 2000.0..=12000.0).step_by(50.0).suffix(" K"));
                            ui.end_row();
                            ui.label("Grün / Magenta");
                            ui.add(egui::Slider::new(&mut r2.tint, -100.0..=100.0).max_decimals(0));
                            ui.end_row();
                            ui.label("Helle Stellen");
                            ui.checkbox(&mut r2.recover, "Zeichnung zurückholen");
                            ui.end_row();
                            ui.label("Ergebnis");
                            ui.checkbox(&mut r2.log, "als Log lassen").on_hover_text("DaVinci Intermediate / Wide Gamut ohne Wandlung, zum Graden mit eigener LUT");
                            ui.end_row();
                        });
                        if r2 != *r {
                            media_ext = Some(MediaExt { raw: Some(r2), ..m.ext.clone() });
                        }
                    } else if let Some(m) = media.as_ref().filter(|m| matches!(m.kind, MediaKind::Video | MediaKind::Image)) {
                        section(ui, "Farbe der Datei");
                        let mut e = m.ext.clone();
                        egui::Grid::new("inputcs").num_columns(2).show(ui, |ui| {
                            ui.label("Aufgenommen in");
                            let list = crate::colorspace::INPUTS;
                            egui::ComboBox::from_id_salt("inputcs").width(200.0).selected_text(list.get(e.input_cs as usize).map(|x| x.0).unwrap_or("?")).show_ui(ui, |ui| {
                                for (i, x) in list.iter().enumerate() {
                                    ui.selectable_value(&mut e.input_cs, i as u8, x.0);
                                }
                            });
                            ui.end_row();
                            if m.kind == MediaKind::Video {
                                ui.label("Farbmatrix");
                                let names = ["Wie in der Datei angegeben", "BT.601 (SD)", "BT.709 (HD)", "BT.2020 (UHD)"];
                                egui::ComboBox::from_id_salt("matrix").width(200.0).selected_text(names[e.matrix as usize % 4]).show_ui(ui, |ui| {
                                    for (i, x) in names.iter().enumerate() {
                                        ui.selectable_value(&mut e.matrix, i as u8, *x);
                                    }
                                });
                                ui.end_row();
                                ui.label("Voller Bereich");
                                ui.checkbox(&mut e.full_range, "0–255 statt 16–235");
                                ui.end_row();
                            }
                        });
                        ui.label(RichText::new("Gilt für die Datei, also für alle Clips daraus. Log-Material wird beim Laden in den Farbraum der Timeline gewandelt.").size(11.0).color(TXT_DIM));
                        if (e.input_cs, e.matrix, e.full_range) != (m.ext.input_cs, m.ext.matrix, m.ext.full_range) {
                            media_ext = Some(e);
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label("Clipname");
                        changed |= ui.text_edit_singleline(&mut c.name).changed();
                    });
                }
            }
        });
        if changed {
            self.label("Inspektor");
        }
        if let (Some(e), Some(m)) = (media_ext, media) {
            if let Some(x) = self.project.media_mut(m.id) {
                // a working copy shows the old development
                if x.ext.raw != e.raw {
                    x.proxy = None;
                }
                x.ext = e;
            }
            self.frames.forget(m.id);
            self.tex_keys.clear();
            self.label("Farbe der Datei");
        }
        if let Some(f) = seek {
            self.seek(f);
        }
    }

    fn timeline_inspector(&mut self, ui: &mut Ui) {
        section(ui, "Timeline");
        let fps = self.fps();
        let tl = self.tlm();
        egui::Grid::new("tlinsp").num_columns(2).show(ui, |ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut tl.name);
            ui.end_row();
            ui.label("Dauer");
            ui.label(fmt_tc(tl.end(), fps));
            ui.end_row();
            ui.label("Spuren");
            ui.label(format!("{} Video, {} Audio", tl.video.len(), tl.audio.len()));
            ui.end_row();
            ui.label("Clips");
            ui.label(format!("{}", tl.all_clips().count()));
            ui.end_row();
            ui.label("Marker");
            ui.label(format!("{}", tl.markers.len()));
            ui.end_row();
        });
    }

    // ================================================================ EDIT TOOLBAR
    pub fn edit_toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let tool_btn = |ui: &mut Ui, app: &mut App, t: Tool, icon: &str, tip: &str| {
                let on = app.tool == t;
                if ui.add(egui::Button::new(RichText::new(icon).size(14.0).color(if on { ACCENT } else { TXT })).selected(on).min_size(vec2(28.0, 22.0))).on_hover_text(tip).clicked() {
                    app.tool = t;
                }
            };
            tool_btn(ui, self, Tool::Select, "⬉", "Auswahlmodus (A)");
            tool_btn(ui, self, Tool::Trim, "⇹", "Trimmmodus – Ripple (T)");
            tool_btn(ui, self, Tool::Dynamic, "⇔", "Kürzen nach Mausposition (W)");
            tool_btn(ui, self, Tool::Blade, "✂", "Schere (B)");
            ui.separator();
            for (a, icon) in [(Action::InsertEdit, "⇲ Einschieben"), (Action::OverwriteEdit, "⬓ Überschreiben"), (Action::ReplaceEdit, "⇆ Austauschen")] {
                let sc = self.shortcut_for(a).map(|s| s.label()).unwrap_or_default();
                if ui.add(egui::Button::new(RichText::new(icon).size(11.5))).on_hover_text(format!("{} ({sc}) – Quellclip in die Timeline", a.name())).clicked() {
                    self.queue.push(a);
                }
            }
            ui.separator();
            let sc = if self.snapping { ACCENT } else { TXT_DIM };
            if ui.add(egui::Button::new(RichText::new("Einrasten").size(11.5).color(sc))).on_hover_text("Einrasten (N)").clicked() {
                self.snapping = !self.snapping;
            }
            let lc = if self.linked_sel { ACCENT } else { TXT_DIM };
            if ui.add(egui::Button::new(RichText::new("🔗").color(lc))).on_hover_text("Verknüpfte Auswahl").clicked() {
                self.linked_sel = !self.linked_sel;
            }
            if ui.button("⚑").on_hover_text("Flagge (G)").clicked() {
                self.queue.push(Action::FlagClip);
            }
            ui.menu_button(RichText::new("◆").color(Color32::from_rgb(80, 140, 230)), |ui| {
                self.mi(ui, Action::AddMarker);
                self.mi(ui, Action::EditMarker);
                self.mi(ui, Action::DeleteMarker);
                self.mi(ui, Action::NextMarker);
                self.mi(ui, Action::PrevMarker);
            })
            .response
            .on_hover_text("Marker");
            if ui.button("✂ Teilen").on_hover_text("Am Playhead teilen (Strg+B)").clicked() {
                self.queue.push(Action::Split);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut v = self.view("edit_tl");
                let mut z = v.ppf.ln();
                if ui.add(egui::Slider::new(&mut z, (0.005f32).ln()..=(60.0f32).ln()).show_value(false)).on_hover_text("Timeline-Zoom").changed() {
                    v.ppf = z.exp();
                    self.set_view("edit_tl", v.clone());
                    self.set_view("audio_tl", v);
                }
                if ui.button("⤢").on_hover_text("Ganze Timeline (Umschalt+Z)").clicked() {
                    self.queue.push(Action::ZoomFit);
                }
                if ui.button("+V").on_hover_text("Videospur hinzufügen").clicked() {
                    self.queue.push(Action::AddVideoTrack);
                }
                if ui.button("+A").on_hover_text("Audiospur hinzufügen").clicked() {
                    self.queue.push(Action::AddAudioTrack);
                }
            });
        });
    }

    // ================================================================ EDIT PAGE
    pub fn page_edit(&mut self, ui: &mut Ui) {
        let total_h = ui.available_height();
        self.bottom_split(ui, "edit_tlpanel", 0.46, 220.0, BG1, |this, ui| {
            this.edit_toolbar(ui);
            if this.show_mixer {
                egui::SidePanel::right("edit_mixer").resizable(true).default_width(260.0).width_range(80.0..=(260.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1)).show_inside(ui, |ui| {
                    this.mixer_strips(ui, true);
                });
            }
            egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| {
                this.timeline_ui(ui, &TlCfg { id: "edit_tl", video: true, audio: true, header_w: 170.0, scale_h: 1.0, fit: false, edit: true, big_wave: false });
            });
        });
        let enhanced = self.x.enhanced_viewer;
        let left_open = !enhanced && (self.show_pool || self.show_fx_lib || self.show_edit_index || self.show_subtitles);
        if left_open {
            egui::SidePanel::left("edit_left").resizable(true).default_width(320.0).width_range(80.0..=(320.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
                let n = [self.show_pool, self.show_fx_lib, self.show_edit_index, self.show_subtitles].iter().filter(|x| **x).count();
                let h = ui.available_height() / n as f32;
                if self.show_pool {
                    ui.allocate_ui(vec2(ui.available_width(), h - 4.0), |ui| self.media_pool(ui, true));
                }
                if self.show_fx_lib {
                    ui.allocate_ui(vec2(ui.available_width(), h - 4.0), |ui| self.effects_library(ui));
                }
                if self.show_edit_index {
                    ui.allocate_ui(vec2(ui.available_width(), h - 4.0), |ui| self.edit_index(ui));
                }
                if self.show_subtitles {
                    ui.allocate_ui(vec2(ui.available_width(), h - 4.0), |ui| self.subtitle_panel(ui));
                }
            });
        }
        if !enhanced && (self.show_inspector || self.show_metadata) {
            egui::SidePanel::right("edit_insp").resizable(true).default_width(330.0).width_range(80.0..=(330.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(6)).show_inside(ui, |ui| {
                if self.show_metadata {
                    self.metadata_panel(ui);
                }
                if self.show_inspector {
                    self.inspector(ui);
                }
            });
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG0).inner_margin(4)).show_inside(ui, |ui| {
            if self.x.single_viewer {
                // one viewer: Q switches between source and timeline
                let src = self.x.viewer_source;
                ui.horizontal(|ui| {
                    if ui.selectable_label(src, "Quelle").clicked() {
                        self.x.viewer_source = true;
                    }
                    if ui.selectable_label(!src, "Timeline").clicked() {
                        self.x.viewer_source = false;
                    }
                    ui.label(RichText::new("Q wechselt").size(10.5).color(TXT_DIM));
                });
                if src {
                    if self.mc_view && self.multicam_at_playhead().is_some() {
                        self.multicam_viewer(ui)
                    } else {
                        self.source_panel(ui)
                    }
                } else {
                    self.timeline_viewer_panel(ui, "edit_view");
                }
            } else if self.show_source {
                ui.columns(2, |cols| {
                    cols[0].vertical(|ui| {
                        if self.mc_view && self.multicam_at_playhead().is_some() {
                            self.multicam_viewer(ui)
                        } else {
                            self.source_panel(ui)
                        }
                    });
                    cols[1].vertical(|ui| self.timeline_viewer_panel(ui, "edit_view"));
                });
            } else {
                self.timeline_viewer_panel(ui, "edit_view");
            }
        });
    }

    pub fn timeline_viewer_panel(&mut self, ui: &mut Ui, name: &str) {
        let avail = ui.available_rect_before_wrap();
        let vr = Rect::from_min_max(avail.min, pos2(avail.max.x, avail.max.y - 50.0));
        self.timeline_viewer(ui, vr, name, true);
        ui.allocate_rect(vr, Sense::hover());
        // drop onto the viewer = overwrite at playhead
        if ui.rect_contains_pointer(vr) && egui::DragAndDrop::has_any_payload(ui.ctx()) {
            ui.painter().rect_stroke(vr, 0.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
            ui.painter().text(vr.center(), Align2::CENTER_CENTER, "Loslassen: am Playhead überschreiben", FontId::proportional(16.0), Color32::WHITE);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(item) = egui::DragAndDrop::take_payload::<DragItem>(ui.ctx()) {
                    if let DragItem::Media(ids) = &*item {
                        self.sel_media = ids.iter().cloned().collect();
                        let saved = self.source.media.take();
                        self.do_edit(EditMode::Overwrite);
                        self.source.media = saved;
                    }
                }
            }
        }
        self.scrub_bar(ui, false);
        self.transport(ui, false);
        let tlname = self.tl().name.clone();
        let _ = tlname;
    }

    // ================================================================ CUT PAGE
    pub fn page_cut(&mut self, ui: &mut Ui) {
        let total_h = ui.available_height();
        self.bottom_split(ui, "cut_tl", 0.44, 200.0, BG1, |this, ui| {
            // cut toolbar
            ui.horizontal(|ui| {
                for (mode, label, tip) in [
                    (EditMode::SmartInsert, "⇲ Intelligent einfügen", "Am nächsten Schnittpunkt einfügen"),
                    (EditMode::Append, "⇥ Anhängen", "Ans Ende der Timeline"),
                    (EditMode::PlaceOnTop, "⬒ Oben platzieren", "Auf eine Spur darüber legen"),
                    (EditMode::RippleOverwrite, "⇆ Ripple-Überschreiben", "Clip unter Playhead ersetzen, Rest verschieben"),
                    (EditMode::SourceOverwrite, "⬓ Eine Spur höher ablegen", "Über der Zielspur am Playhead einsetzen"),
                ] {
                    if ui.button(RichText::new(label).size(11.5)).on_hover_text(tip).clicked() {
                        this.do_edit(mode);
                    }
                }
                ui.separator();
                if ui.button("✂").on_hover_text("Teilen (Strg+B)").clicked() {
                    this.queue.push(Action::Split);
                }
                if ui.button("⨯ Ripple-Löschen").clicked() {
                    this.queue.push(Action::RippleDelete);
                }
                ui.separator();
                ui.label(RichText::new("Übergang:").size(11.0).color(TXT_DIM));
                for (k, t) in [(None, "Schnitt"), (Some(TransitionKind::CrossDissolve), "Überblendung"), (Some(TransitionKind::SmoothCut), "Weicher Schnitt")] {
                    if ui.small_button(t).clicked() {
                        let ph = this.tl().playhead;
                        let len = if k == Some(TransitionKind::SmoothCut) { 4 } else { this.project.settings.default_transition_frames };
                        let tl = this.tlm();
                        let mut n = 0;
                        for tr in tl.video.iter_mut() {
                            if let Some(c) = tr.clips.iter_mut().filter(|c| (c.start - ph).abs() <= 25).min_by_key(|c| (c.start - ph).abs()) {
                                c.transition_in = k.map(|kind| Transition { kind, frames: len.min(c.duration) });
                                n += 1;
                            }
                        }
                        if n == 0 {
                            this.notify("Kein Schnittpunkt nahe am Playhead");
                        } else {
                            this.label("Übergang");
                        }
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let sc = if this.snapping { ACCENT } else { TXT_DIM };
                    if ui.add(egui::Button::new(RichText::new("Einrasten").size(11.5).color(sc))).on_hover_text("Einrasten").clicked() {
                        this.snapping = !this.snapping;
                    }
                });
            });
            let h = ui.available_height();
            ui.allocate_ui(vec2(ui.available_width(), h * 0.32), |ui| {
                this.timeline_ui(ui, &TlCfg { id: "cut_overview", video: true, audio: true, header_w: 40.0, scale_h: 0.42, fit: true, edit: false, big_wave: false });
            });
            ui.allocate_ui(vec2(ui.available_width(), ui.available_height()), |ui| {
                this.timeline_ui(ui, &TlCfg { id: "cut_detail", video: true, audio: true, header_w: 76.0, scale_h: 0.85, fit: false, edit: true, big_wave: false });
            });
        });
        egui::SidePanel::left("cut_left").resizable(true).default_width(360.0).width_range(80.0..=(360.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| match self.cut_left_tab {
            0 => self.media_pool(ui, true),
            _ => {
                let q = match self.cut_left_tab {
                    1 => "Übergänge",
                    2 => "Titel",
                    _ => "",
                };
                if q != "" && self.fx_search.is_empty() {
                    // show library (filtered by tab via collapsing defaults)
                }
                self.effects_library(ui)
            }
        });
        if self.show_inspector {
            egui::SidePanel::right("cut_insp").resizable(true).default_width(300.0).width_range(80.0..=(300.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(6)).show_inside(ui, |ui| self.inspector(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG0).inner_margin(4)).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                let src = self.show_source && self.source.media.is_some();
                if ui.selectable_label(src, "Quellclip").clicked() {
                    self.show_source = true;
                }
                if ui.selectable_label(!src, "Timeline").clicked() {
                    self.show_source = false;
                }
            });
            if self.show_source && self.source.media.is_some() {
                self.source_panel(ui);
            } else {
                self.timeline_viewer_panel(ui, "cut_view");
            }
        });
    }
}

/// One inspector row for an animatable parameter: label, value widget, keyframe
/// diamond (set/remove at the playhead) and jump buttons to the previous/next keyframe.
#[allow(clippy::too_many_arguments)]
fn kf_row(ui: &mut Ui, c: &mut Clip, p: KeyParam, playhead: i64, seek: &mut Option<i64>, label: &str, widget: impl FnOnce(&mut Ui, &mut f32) -> bool, out: Option<&mut f32>) -> bool {
    let mut changed = false;
    ui.label(label);
    let rel = (playhead - c.start).clamp(0, (c.duration - 1).max(0));
    let inside = playhead >= c.start && playhead < c.end();
    ui.horizontal(|ui| {
        let mut v = c.value_at(p, playhead);
        let before = v;
        if widget(ui, &mut v) && (v - before).abs() > f32::EPSILON {
            if let Some(o) = out {
                *o = v;
            } else {
                c.edit_value(p, playhead, v);
            }
            changed = true;
        }
        let animated = c.is_animated(p);
        let here = c.key_at(p, rel);
        let (txt, col, tip) = match (here.is_some(), animated) {
            (true, _) => ("◆", ACCENT, "Keyframe am Playhead entfernen"),
            (false, true) => ("◇", ACCENT, "Keyframe am Playhead setzen"),
            _ => ("◇", TXT_DIM, "Keyframe setzen – Parameter wird animiert"),
        };
        let r = ui.add_enabled(inside, egui::Button::new(RichText::new(txt).color(col)).frame(false)).on_hover_text(tip).on_disabled_hover_text("Playhead steht nicht auf diesem Clip");
        if r.clicked() {
            match here {
                Some(i) => {
                    c.keys.remove(i);
                    if !c.is_animated(p) {
                        c.set_base_value(p, v);
                    }
                }
                None => c.set_key(p, rel, v),
            }
            changed = true;
        }
        if animated {
            let ks: Vec<i64> = c.keys_of(p).iter().map(|k| k.frame).collect();
            let prev = ks.iter().rev().find(|&&f| f < rel).copied();
            let next = ks.iter().find(|&&f| f > rel).copied();
            if ui.add_enabled(prev.is_some(), egui::Button::new("◂").small()).on_hover_text("Vorheriger Keyframe").clicked() {
                *seek = prev.map(|f| c.start + f);
            }
            if ui.add_enabled(next.is_some(), egui::Button::new("▸").small()).on_hover_text("Nächster Keyframe").clicked() {
                *seek = next.map(|f| c.start + f);
            }
            if let Some(i) = here {
                let mut e = c.keys[i].ease;
                if ui.checkbox(&mut e, "weich").on_hover_text("Weicher Übergang (Ease) statt linear").changed() {
                    c.keys[i].ease = e;
                    changed = true;
                }
            }
        }
    });
    ui.end_row();
    changed
}
