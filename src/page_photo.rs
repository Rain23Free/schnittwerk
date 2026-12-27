//! Foto page: albums of still images, non-destructive photo adjustments, export.
use crate::actions::Action;
use crate::app::*;
use crate::imgops::Img;
use crate::model::*;
use egui::{pos2, vec2, Color32, Rect, RichText, Sense, Stroke, Ui};
use std::sync::Arc;

pub struct PhotoState {
    pub show_album: bool,
    pub show_info: bool,
    pub tex_key: u64,
    pub sel: Option<Id>,
    /// "" = all photos
    pub album: String,
    pub new_album: String,
    pub src: Option<(Id, usize, Arc<Img>)>,
    pub before: bool,
    pub crop_mode: bool,
}

impl Default for PhotoState {
    fn default() -> Self {
        PhotoState { show_album: true, show_info: false, tex_key: 0, sel: None, album: String::new(), new_album: String::new(), src: None, before: false, crop_mode: false }
    }
}

/// apply the photo adjustments (display referred, 0..1)
pub fn process_photo(src: &Img, a: &PhotoAdjust) -> Img {
    let mut img = src.clone();
    // crop
    let [cl, ct, cr, cb] = a.crop;
    if cl + ct + cr + cb > 0.0 {
        let x0 = (cl.clamp(0.0, 0.9) * img.w as f32) as usize;
        let y0 = (ct.clamp(0.0, 0.9) * img.h as f32) as usize;
        let x1 = ((1.0 - cr.clamp(0.0, 0.9)) * img.w as f32) as usize;
        let y1 = ((1.0 - cb.clamp(0.0, 0.9)) * img.h as f32) as usize;
        let (nw, nh) = (x1.saturating_sub(x0).max(2), y1.saturating_sub(y0).max(2));
        let mut o = Img::new(nw, nh);
        for y in 0..nh {
            for x in 0..nw {
                o.px[y * nw + x] = img.px[(y0 + y).min(img.h - 1) * img.w + (x0 + x).min(img.w - 1)];
            }
        }
        img = o;
    }
    if a.sharpen > 0.0 {
        img = crate::imgops::sharpen(&img, a.sharpen, 1.2 * (img.w as f32 / 1920.0).max(0.5));
    }
    let ex = 2f32.powf(a.exposure);
    let con = 1.0 + a.contrast;
    let sat = 1.0 + a.saturation;
    let (w, h) = (img.w as f32, img.h as f32);
    for (i, p) in img.px.iter_mut().enumerate() {
        let mut c = [p[0] * ex, p[1] * ex, p[2] * ex];
        // white balance
        c[0] *= 1.0 + a.temperature * 0.25;
        c[2] *= 1.0 - a.temperature * 0.25;
        c[1] *= 1.0 - a.tint * 0.2;
        let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        // highlights / shadows
        let hw = ((y - 0.5) * 2.0).clamp(0.0, 1.0);
        let sw = ((0.5 - y) * 2.0).clamp(0.0, 1.0);
        let d = a.highlights * 0.3 * hw + a.shadows * 0.3 * sw;
        for k in 0..3 {
            c[k] += d;
            c[k] = (c[k] - 0.5) * con + 0.5;
        }
        let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let s = if a.bw { 0.0 } else { sat };
        for k in 0..3 {
            c[k] = y + (c[k] - y) * s;
        }
        if a.vignette != 0.0 {
            let x = (i % img.w) as f32 / w - 0.5;
            let yy = (i / img.w) as f32 / h - 0.5;
            let r2 = (x * x + yy * yy) * 2.0;
            let v = 1.0 - a.vignette * r2;
            for k in 0..3 {
                c[k] *= v;
            }
        }
        *p = [c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0), p[3]];
    }
    if a.flip_h {
        let iw = img.w;
        for row in img.px.chunks_exact_mut(iw) {
            row.reverse();
        }
    }
    for _ in 0..(a.rotate % 4) {
        let (iw, ih) = (img.w, img.h);
        let mut o = Img::new(ih, iw);
        for y in 0..ih {
            for x in 0..iw {
                // clockwise: (x, y) -> (ih-1-y, x)
                o.px[x * ih + (ih - 1 - y)] = img.px[y * iw + x];
            }
        }
        img = o;
    }
    img
}

fn img_hash(id: Id, size: usize, a: &PhotoAdjust, before: bool) -> u64 {
    let b = serde_json::to_vec(a).unwrap_or_default();
    crate::extras::ext_hash(&b, id.wrapping_mul(31).wrapping_add(size as u64 * 7 + before as u64))
}

impl App {
    fn photo_items(&self) -> Vec<MediaItem> {
        self.project
            .media
            .iter()
            .filter(|m| m.kind == MediaKind::Image && m.generator.is_none() && m.title.is_none())
            .filter(|m| self.photo.album.is_empty() || m.ext.album == self.photo.album)
            .cloned()
            .collect()
    }

    fn photo_albums(&self) -> Vec<String> {
        let mut v = self.project.ext.albums.clone();
        for m in &self.project.media {
            if !m.ext.album.is_empty() && !v.contains(&m.ext.album) {
                v.push(m.ext.album.clone());
            }
        }
        v
    }

    fn photo_source(&mut self, m: &MediaItem) -> Option<Arc<Img>> {
        let size = match self.prefs.x.photo_res {
            1 => 1000,
            2 => 500,
            _ => 2000,
        };
        if let Some((id, s, img)) = &self.photo.src {
            if *id == m.id && *s == size {
                return Some(img.clone());
            }
        }
        let f = crate::media::load_image(&m.path, size)?;
        let img = Arc::new(Img::from_frame(&f));
        self.photo.src = Some((m.id, size, img.clone()));
        Some(img)
    }

    pub fn page_photo(&mut self, ui: &mut Ui) {
        let items = self.photo_items();
        if self.photo.sel.is_none_or(|s| !items.iter().any(|m| m.id == s)) {
            self.photo.sel = items.first().map(|m| m.id);
        }
        if self.photo.show_album {
            egui::SidePanel::left("photo_album").resizable(true).default_width(250.0).width_range(160.0..=480.0).frame(egui::Frame::new().fill(BG1).inner_margin(6)).show_inside(ui, |ui| self.photo_album_panel(ui, &items));
        }
        egui::SidePanel::right("photo_adjust").resizable(true).default_width(300.0).width_range(220.0..=480.0).frame(egui::Frame::new().fill(BG1).inner_margin(6)).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.photo_adjust_panel(ui));
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG0)).show_inside(ui, |ui| self.photo_viewer(ui, &items));
    }

    fn photo_album_panel(&mut self, ui: &mut Ui, items: &[MediaItem]) {
        crate::widgets::panel_title(ui, "Fotoalben");
        let albums = self.photo_albums();
        let all_n = self.project.media.iter().filter(|m| m.kind == MediaKind::Image && m.generator.is_none() && m.title.is_none()).count();
        if ui.selectable_label(self.photo.album.is_empty(), format!("▤ Alle Fotos ({all_n})")).clicked() {
            self.photo.album.clear();
        }
        for a in &albums {
            let n = self.project.media.iter().filter(|m| &m.ext.album == a).count();
            let r = ui.selectable_label(&self.photo.album == a, format!("▤ {a} ({n})"));
            if r.clicked() {
                self.photo.album = a.clone();
            }
            r.context_menu(|ui| {
                if ui.button("Album löschen (Fotos bleiben im Media Pool)").clicked() {
                    for m in self.project.media.iter_mut().filter(|m| &m.ext.album == a) {
                        m.ext.album.clear();
                    }
                    self.project.ext.albums.retain(|x| x != a);
                    if &self.photo.album == a {
                        self.photo.album.clear();
                    }
                    self.label("Album löschen");
                    self.notify(format!("Album „{a}“ gelöscht"));
                    ui.close();
                }
            });
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.photo.new_album).hint_text("Neues Album").desired_width(ui.available_width() - 40.0));
            if ui.button("+").on_hover_text("Album anlegen").clicked() {
                let n = self.photo.new_album.trim().to_string();
                if n.is_empty() {
                    self.notify("Bitte einen Albumnamen eingeben");
                } else if self.photo_albums().contains(&n) {
                    self.notify(format!("Album „{n}“ gibt es schon"));
                } else {
                    self.project.ext.albums.push(n.clone());
                    self.photo.album = n.clone();
                    self.photo.new_album.clear();
                    self.label("Album anlegen");
                    self.notify(format!("Album „{n}“ angelegt"));
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Fotos importieren …").clicked() {
                if let Some(files) = rfd::FileDialog::new().add_filter("Bilder", &["jpg", "jpeg", "png", "tif", "tiff", "bmp", "webp", "gif"]).pick_files() {
                    let n = files.len();
                    let album = self.photo.album.clone();
                    let before: std::collections::HashSet<Id> = self.project.media.iter().map(|m| m.id).collect();
                    self.import_files(files);
                    if !album.is_empty() {
                        for m in self.project.media.iter_mut().filter(|m| !before.contains(&m.id)) {
                            m.ext.album = album.clone();
                        }
                    }
                    self.notify(format!("{n} Foto(s) werden importiert"));
                } else {
                    self.notify("Import abgebrochen");
                }
            }
        });
        ui.separator();
        if items.is_empty() {
            ui.label(RichText::new("Noch keine Fotos. „Fotos importieren …“ oder Bilder in den Media Pool ziehen.").size(11.0).color(TXT_DIM));
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let tw = 104.0;
            let cols = ((ui.available_width() + 6.0) / (tw + 6.0)).floor().max(1.0) as usize;
            for row in items.chunks(cols) {
                ui.horizontal(|ui| {
                    for m in row {
                        let (r, resp) = ui.allocate_exact_size(vec2(tw, tw * 0.75 + 16.0), Sense::click());
                        let p = ui.painter_at(r);
                        let selected = self.photo.sel == Some(m.id);
                        p.rect_filled(r, 3.0, if selected { Color32::from_gray(70) } else { Color32::from_gray(38) });
                        let ir = Rect::from_min_size(r.min + vec2(3.0, 3.0), vec2(tw - 6.0, tw * 0.75 - 6.0));
                        if let Some(t) = self.thumb(ui.ctx(), m) {
                            let a = m.width.max(1) as f32 / m.height.max(1) as f32;
                            p.image(t, crate::viewer::fit_rect(ir, a), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        let stars = "★".repeat(m.ext.photo.rating as usize);
                        let name = if m.name.chars().count() > 14 { format!("{}…", m.name.chars().take(13).collect::<String>()) } else { m.name.clone() };
                        p.text(pos2(r.left() + 4.0, r.bottom() - 3.0), egui::Align2::LEFT_BOTTOM, name, egui::FontId::proportional(10.0), Color32::from_gray(210));
                        if !stars.is_empty() {
                            p.text(pos2(r.right() - 3.0, r.bottom() - 3.0), egui::Align2::RIGHT_BOTTOM, stars, egui::FontId::proportional(9.0), Color32::from_rgb(240, 190, 60));
                        }
                        if !m.ext.photo.is_identity() {
                            p.circle_filled(r.right_top() + vec2(-7.0, 7.0), 3.5, ACCENT);
                        }
                        if selected {
                            p.rect_stroke(r, 3.0, Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
                        }
                        if resp.clicked() {
                            self.photo.sel = Some(m.id);
                        }
                        let id = m.id;
                        resp.on_hover_text(&m.path).context_menu(|ui| {
                            ui.label(RichText::new("Zu Album hinzufügen").size(11.0).color(TXT_DIM));
                            for a in self.photo_albums() {
                                if ui.button(format!("▤ {a}")).clicked() {
                                    if let Some(mm) = self.project.media.iter_mut().find(|x| x.id == id) {
                                        mm.ext.album = a.clone();
                                    }
                                    self.label("Album zuordnen");
                                    self.notify(format!("Foto in Album „{a}“"));
                                    ui.close();
                                }
                            }
                            if ui.button("Aus Album entfernen").clicked() {
                                if let Some(mm) = self.project.media.iter_mut().find(|x| x.id == id) {
                                    mm.ext.album.clear();
                                }
                                self.label("Album zuordnen");
                                self.notify("Foto aus dem Album entfernt");
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("In Timeline einfügen (Anhängen)").clicked() {
                                self.sel_media = [id].into_iter().collect();
                                self.queue.push(Action::AppendEdit);
                                ui.close();
                            }
                        });
                    }
                });
            }
        });
    }

    fn photo_viewer(&mut self, ui: &mut Ui, items: &[MediaItem]) {
        let rect = ui.available_rect_before_wrap();
        let bar_h = 34.0;
        let vr = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.max.y - bar_h));
        let p = ui.painter_at(rect);
        p.rect_filled(vr, 0.0, Color32::from_gray(20));
        let Some(m) = self.photo.sel.and_then(|s| items.iter().find(|m| m.id == s)).cloned() else {
            p.text(vr.center(), egui::Align2::CENTER_CENTER, "Kein Foto ausgewählt", egui::FontId::proportional(16.0), TXT_DIM);
            ui.allocate_rect(rect, Sense::hover());
            return;
        };
        match self.photo_source(&m) {
            Some(src) => {
                let adj = if self.photo.before { PhotoAdjust { rotate: m.ext.photo.rotate, flip_h: m.ext.photo.flip_h, ..Default::default() } } else { m.ext.photo.clone() };
                let key = img_hash(m.id, src.w, &adj, self.photo.before);
                if self.photo.tex_key != key || !self.tex.contains_key("photo_view") {
                    let out = process_photo(&src, &adj);
                    let rgba = out.to_rgba8();
                    self.tex_keys.remove("photo_view");
                    self.tex_from(ui.ctx(), "photo_view", key, out.w, out.h, &rgba);
                    self.photo.tex_key = key;
                }
                if let Some(t) = self.tex.get("photo_view") {
                    let [tw, th] = t.size();
                    let ir = crate::viewer::fit_rect(vr.shrink(12.0), tw as f32 / th.max(1) as f32);
                    p.image(t.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    if self.photo.before {
                        p.text(ir.left_top() + vec2(8.0, 8.0), egui::Align2::LEFT_TOP, "Vorher", egui::FontId::proportional(12.0), Color32::WHITE);
                    }
                }
            }
            None => {
                p.text(vr.center(), egui::Align2::CENTER_CENTER, format!("Foto kann nicht geladen werden:\n{}", m.path), egui::FontId::proportional(14.0), Color32::from_rgb(230, 120, 100));
            }
        }
        if self.photo.show_info {
            let info = format!("{}\n{} × {} px\n{}\n{:.1} MB", m.name, m.width, m.height, m.codec, m.file_size as f64 / 1_048_576.0);
            let ir = Rect::from_min_size(vr.left_top() + vec2(10.0, 10.0), vec2(220.0, 78.0));
            p.rect_filled(ir, 4.0, Color32::from_black_alpha(170));
            p.text(ir.min + vec2(8.0, 6.0), egui::Align2::LEFT_TOP, info, egui::FontId::proportional(11.0), Color32::from_gray(220));
        }
        ui.allocate_rect(vr, Sense::hover());
        // bottom bar
        let br = Rect::from_min_max(pos2(rect.min.x, vr.max.y), rect.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(br.shrink2(vec2(8.0, 4.0))), |ui| {
            ui.horizontal_centered(|ui| {
                let idx = items.iter().position(|x| x.id == m.id).unwrap_or(0);
                if ui.button("◀").on_hover_text("Vorheriges Foto").clicked() {
                    if idx == 0 {
                        self.notify("Das ist das erste Foto");
                    } else {
                        self.photo.sel = Some(items[idx - 1].id);
                    }
                }
                ui.label(RichText::new(format!("{} / {}", idx + 1, items.len())).size(11.0));
                if ui.button("▶").on_hover_text("Nächstes Foto").clicked() {
                    if idx + 1 >= items.len() {
                        self.notify("Das ist das letzte Foto");
                    } else {
                        self.photo.sel = Some(items[idx + 1].id);
                    }
                }
                ui.separator();
                if ui.selectable_label(self.photo.before, "◧ Vorher").on_hover_text("Original ohne Anpassungen zeigen").clicked() {
                    self.photo.before = !self.photo.before;
                }
                if ui.button("⟳ 90°").clicked() {
                    self.photo_action(Action::PhotoRotate);
                }
                if ui.button("⇋ Spiegeln").clicked() {
                    self.photo_edit(|a| a.flip_h = !a.flip_h, "Foto spiegeln");
                }
                ui.separator();
                ui.label(RichText::new("Bewertung").size(11.0).color(TXT_DIM));
                let cur = m.ext.photo.rating;
                for s in 1..=5u8 {
                    let col = if s <= cur { Color32::from_rgb(240, 190, 60) } else { Color32::from_gray(90) };
                    if ui.add(egui::Button::new(RichText::new("★").color(col)).frame(false)).clicked() {
                        let v = if cur == s { 0 } else { s };
                        self.photo_edit(|a| a.rating = v, "Bewertung");
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Alle exportieren …").clicked() {
                        self.photo_action(Action::PhotoExportAll);
                    }
                    if ui.button("Exportieren …").clicked() {
                        self.photo_action(Action::PhotoExport);
                    }
                });
            });
        });
    }

    fn photo_edit(&mut self, f: impl FnOnce(&mut PhotoAdjust), label: &str) {
        let Some(id) = self.photo.sel else {
            self.notify("Kein Foto ausgewählt");
            return;
        };
        if let Some(m) = self.project.media.iter_mut().find(|m| m.id == id) {
            f(&mut m.ext.photo);
        }
        self.label(label);
    }

    fn photo_adjust_panel(&mut self, ui: &mut Ui) {
        crate::widgets::panel_title(ui, "Foto anpassen");
        let Some(id) = self.photo.sel else {
            ui.label(RichText::new("Links ein Foto auswählen").color(TXT_DIM));
            return;
        };
        let Some(mut a) = self.project.media.iter().find(|m| m.id == id).map(|m| m.ext.photo.clone()) else { return };
        let before = a.clone();
        crate::widgets::section(ui, "Licht");
        crate::widgets::param(ui, "Belichtung", &mut a.exposure, -3.0..=3.0, 0.0);
        crate::widgets::param(ui, "Kontrast", &mut a.contrast, -1.0..=1.0, 0.0);
        crate::widgets::param(ui, "Lichter", &mut a.highlights, -1.0..=1.0, 0.0);
        crate::widgets::param(ui, "Tiefen", &mut a.shadows, -1.0..=1.0, 0.0);
        crate::widgets::section(ui, "Farbe");
        crate::widgets::param(ui, "Farbtemperatur", &mut a.temperature, -1.0..=1.0, 0.0);
        crate::widgets::param(ui, "Tönung", &mut a.tint, -1.0..=1.0, 0.0);
        crate::widgets::param(ui, "Sättigung", &mut a.saturation, -1.0..=1.0, 0.0);
        ui.checkbox(&mut a.bw, "Schwarzweiß");
        crate::widgets::section(ui, "Details");
        crate::widgets::param(ui, "Schärfen", &mut a.sharpen, 0.0..=2.0, 0.0);
        crate::widgets::param(ui, "Vignette", &mut a.vignette, -1.0..=1.0, 0.0);
        crate::widgets::section(ui, "Zuschneiden");
        crate::widgets::param(ui, "Links", &mut a.crop[0], 0.0..=0.45, 0.0);
        crate::widgets::param(ui, "Oben", &mut a.crop[1], 0.0..=0.45, 0.0);
        crate::widgets::param(ui, "Rechts", &mut a.crop[2], 0.0..=0.45, 0.0);
        crate::widgets::param(ui, "Unten", &mut a.crop[3], 0.0..=0.45, 0.0);
        ui.horizontal(|ui| {
            for (n, ratio) in [("Frei", 0.0f32), ("3:2", 1.5), ("16:9", 16.0 / 9.0), ("1:1", 1.0), ("4:5", 0.8)] {
                if ui.small_button(n).clicked() {
                    if ratio == 0.0 {
                        a.crop = [0.0; 4];
                    } else if let Some(m) = self.project.media.iter().find(|m| m.id == id) {
                        let src = m.width.max(1) as f32 / m.height.max(1) as f32;
                        if ratio < src {
                            let keep = ratio / src;
                            a.crop = [(1.0 - keep) / 2.0, 0.0, (1.0 - keep) / 2.0, 0.0];
                        } else {
                            let keep = src / ratio;
                            a.crop = [0.0, (1.0 - keep) / 2.0, 0.0, (1.0 - keep) / 2.0];
                        }
                    }
                }
            }
        });
        if a != before {
            if let Some(m) = self.project.media.iter_mut().find(|m| m.id == id) {
                m.ext.photo = a;
            }
            self.undo_label.get_or_insert_with(|| "Foto anpassen".into());
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Zurücksetzen").clicked() {
                self.photo_action(Action::PhotoReset);
            }
            if ui.button("Auf Album übertragen").on_hover_text("Diese Anpassungen auf alle Fotos im aktuellen Album übertragen").clicked() {
                let adj = self.project.media.iter().find(|m| m.id == id).map(|m| m.ext.photo.clone()).unwrap_or_default();
                let ids: Vec<Id> = self.photo_items().iter().map(|m| m.id).collect();
                for m in self.project.media.iter_mut().filter(|m| ids.contains(&m.id) && m.id != id) {
                    let r = m.ext.photo.rating;
                    m.ext.photo = PhotoAdjust { rating: r, ..adj.clone() };
                }
                self.label("Anpassungen übertragen");
                self.notify(format!("Anpassungen auf {} weitere Foto(s) übertragen", ids.len().saturating_sub(1)));
            }
        });
    }

    pub fn photo_action(&mut self, a: Action) {
        if self.page != Page::Photo {
            self.page = Page::Photo;
        }
        match a {
            Action::PhotoReset => {
                if self.photo.sel.is_none() {
                    self.notify("Kein Foto ausgewählt");
                    return;
                }
                self.photo_edit(|p| *p = PhotoAdjust { rating: p.rating, ..Default::default() }, "Foto zurücksetzen");
                self.notify("Foto-Anpassungen zurückgesetzt");
            }
            Action::PhotoRotate => {
                if self.photo.sel.is_none() {
                    self.notify("Kein Foto ausgewählt");
                    return;
                }
                self.photo_edit(|p| p.rotate = (p.rotate + 1) % 4, "Foto drehen");
                self.notify("Foto um 90° gedreht");
            }
            Action::PhotoExport | Action::PhotoExportAll => {
                if self.x.task.is_some() {
                    self.notify("Es läuft bereits ein Hintergrundvorgang – bitte warten oder abbrechen");
                    return;
                }
                let list: Vec<MediaItem> = if a == Action::PhotoExportAll {
                    self.photo_items()
                } else {
                    self.photo.sel.and_then(|s| self.project.media.iter().find(|m| m.id == s)).cloned().into_iter().collect()
                };
                if list.is_empty() {
                    self.notify("Keine Fotos zum Exportieren");
                    return;
                }
                let Some(dir) = rfd::FileDialog::new().set_title("Zielordner für den Foto-Export").pick_folder() else {
                    self.notify("Export abgebrochen");
                    return;
                };
                let n = list.len();
                self.x.task = Some(crate::extras::BgTask::spawn(&format!("Foto-Export ({n})"), Page::Photo, move |set, cancelled| {
                    let mut ok = 0;
                    let mut errs = vec![];
                    for (i, m) in list.iter().enumerate() {
                        if cancelled() {
                            break;
                        }
                        set(i as f32 / n as f32, &format!("{} ({} von {n})", m.name, i + 1));
                        let Some(f) = crate::media::load_image(&m.path, 16384) else {
                            errs.push(m.name.clone());
                            continue;
                        };
                        let out = process_photo(&Img::from_frame(&f), &m.ext.photo);
                        let rgba = out.to_rgba8();
                        let stem = std::path::Path::new(&m.path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| m.name.clone());
                        let path = dir.join(format!("{stem}_bearbeitet.jpg"));
                        let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
                        match image::RgbImage::from_raw(out.w as u32, out.h as u32, rgb).map(|im| im.save(&path)) {
                            Some(Ok(())) => ok += 1,
                            _ => errs.push(m.name.clone()),
                        }
                    }
                    set(1.0, "fertig");
                    if errs.is_empty() {
                        crate::extras::BgResult::Message(format!("{ok} Foto(s) exportiert nach {}", dir.display()))
                    } else {
                        crate::extras::BgResult::Message(format!("{ok} Foto(s) exportiert, Fehler bei: {}", errs.join(", ")))
                    }
                }));
                self.notify(format!("Foto-Export gestartet ({n} Foto(s))"));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn photo_adjustments() {
        let src = Img::filled(40, 20, [0.4, 0.4, 0.4, 1.0]);
        let r = process_photo(&src, &PhotoAdjust { rotate: 1, ..Default::default() });
        assert_eq!((r.w, r.h), (20, 40));
        let b = process_photo(&src, &PhotoAdjust { exposure: 1.0, ..Default::default() });
        assert!(b.px[0][0] > 0.75);
        let c = process_photo(&src, &PhotoAdjust { crop: [0.25, 0.0, 0.25, 0.0], ..Default::default() });
        assert_eq!(c.w, 20);
        let g = process_photo(&Img::filled(4, 4, [0.8, 0.2, 0.2, 1.0]), &PhotoAdjust { bw: true, ..Default::default() });
        assert!((g.px[0][0] - g.px[0][1]).abs() < 1e-4);
    }
}
