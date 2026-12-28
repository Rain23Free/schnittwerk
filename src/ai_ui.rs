//! colour page: masks that find people or a clicked thing
use crate::ai_mask::Mask;
use crate::app::*;
use crate::extras::{BgResult, BgTask};
use crate::grade_ui::{GradeTarget, Pick};
use crate::model::*;
use eframe::egui::{self, pos2, vec2, Color32, Rect, RichText, Sense, Stroke, Ui};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct AiPreview {
    /// clip, node, picture, number of clicks
    want: Option<(Id, usize, i64, usize)>,
    got: Arc<Mutex<Option<((Id, usize, i64, usize), Mask)>>>,
    busy: Arc<std::sync::atomic::AtomicBool>,
    tex: Option<((Id, usize, i64, usize), egui::TextureHandle)>,
}

/// position in the picture of the timeline (0..1) -> in the source, and back
fn place(t: &Transform, canvas: (f32, f32), src: (f32, f32), p: (f32, f32), back: bool) -> (f32, f32) {
    let fit = (canvas.0 / src.0).min(canvas.1 / src.1);
    let sx = fit * t.zoom_x.max(0.001) * if t.flip_h { -1.0 } else { 1.0 };
    let sy = fit * t.zoom_y.max(0.001) * if t.flip_v { -1.0 } else { 1.0 };
    let (cx, cy) = (canvas.0 / 2.0 + t.pos_x, canvas.1 / 2.0 - t.pos_y);
    let (sin, cos) = (-t.rotation.to_radians()).sin_cos();
    if back {
        let (x, y) = ((p.0 - 0.5) * src.0 * sx, (p.1 - 0.5) * src.1 * sy);
        return ((x * cos + y * sin + cx) / canvas.0, (-x * sin + y * cos + cy) / canvas.1);
    }
    let (px, py) = (p.0 * canvas.0 - cx, p.1 * canvas.1 - cy);
    ((px * cos - py * sin) / sx / src.0 + 0.5, (px * sin + py * cos) / sy / src.1 + 0.5)
}

impl App {
    fn ai_map(&self, cid: Id, p: (f32, f32), back: bool) -> (f32, f32) {
        let tl = self.tl();
        let Some(c) = tl.clip(cid) else { return p };
        let canvas = (self.project.settings.width.max(1) as f32, self.project.settings.height.max(1) as f32);
        let src = match self.project.media(c.media) {
            Some(m) if matches!(m.kind, MediaKind::Video | MediaKind::Image) && m.width > 0 && m.height > 0 => (m.width as f32, m.height as f32),
            _ => canvas,
        };
        place(&c.transform_at(tl.playhead), canvas, src, p, back)
    }
    fn ai_frame(&self, cid: Id) -> i64 {
        let tl = self.tl();
        tl.clip(cid).map_or(0, |c| crate::render::mask_index(&self.project, c, tl.playhead.clamp(c.start, c.end() - 1)))
    }
    /// clip and node a mask can be made for, otherwise says why not
    fn ai_node(&mut self) -> Option<(Id, usize)> {
        if self.color.target != GradeTarget::Clip {
            self.notify("KI-Masken gehören zu einem Clip (oben „Bearbeiten: Clip“ wählen)");
            return None;
        }
        let ni = self.color.node;
        match self.color_clip().filter(|c| self.tl().clip(*c).is_some_and(|c| c.grade.nodes.len() > ni)) {
            Some(c) => Some((c, ni)),
            None => {
                self.notify("Kein Videoclip am Playhead");
                None
            }
        }
    }
    fn ai_edit(&mut self, cid: Id, ni: usize, f: impl Fn(&mut AiMask)) {
        if let Some(c) = self.tlm().clip_mut(cid) {
            // keyframed grades carry their own copy of the node
            let keys = c.ext.grade_keys.iter_mut().filter_map(|k| k.grade.nodes.get_mut(ni));
            for n in c.grade.nodes.get_mut(ni).into_iter().chain(keys) {
                f(&mut n.x.ai);
            }
        }
    }
    pub fn ai_person(&mut self) {
        let Some((cid, ni)) = self.ai_node() else { return };
        self.color.palette = 13;
        self.ai_edit(cid, ni, |a| {
            a.kind = 0;
            a.enabled = true;
        });
        self.label("KI-Maske: Person");
        self.ai_compute();
    }
    pub fn ai_pick(&mut self) {
        let Some((cid, ni)) = self.ai_node() else { return };
        self.color.palette = 13;
        self.color.pick = Pick::Ai;
        self.ai_edit(cid, ni, |a| {
            a.kind = 1;
            a.enabled = true;
        });
        self.label("KI-Maske: Gegenstand");
        self.notify("Gegenstand im Viewer anklicken. Rechtsklick: gehört nicht dazu. Danach „Durch den Clip verfolgen“");
    }
    pub fn ai_clear(&mut self) {
        let Some((cid, ni)) = self.ai_node() else { return };
        self.ai_edit(cid, ni, |a| *a = AiMask::default());
        if self.color.pick == Pick::Ai {
            self.color.pick = Pick::None;
        }
        self.label("KI-Maske löschen");
        self.notify("KI-Maske dieses Nodes gelöscht");
    }
    pub fn ai_compute(&mut self) {
        let Some((cid, ni)) = self.ai_node() else { return };
        if let Some(t) = &self.x.task {
            let t = t.title.clone();
            self.notify(format!("Es läuft gerade „{t}“. Bitte danach noch einmal drücken"));
            return;
        }
        let Some(a) = self.tl().clip(cid).and_then(|c| c.grade.nodes.get(ni)).map(|n| n.x.ai.clone()) else { return };
        if a.kind == 1 && !a.points.iter().any(|p| p.add) {
            self.ai_pick();
            return;
        }
        if self.color.pick == Pick::Ai {
            self.color.pick = Pick::None;
        }
        let p = self.project.clone();
        let title = if a.kind == 0 { "Personen erkennen" } else { "Gegenstand verfolgen" };
        self.x.task = Some(BgTask::spawn(title, self.page, move |set, cancelled| {
            set(0.0, "Vorbereiten …");
            let of = p.timeline().and_then(|t| t.clip(cid)).map_or(0, |c| c.media);
            match crate::ai_mask::compute(&p, cid, &a, set, cancelled) {
                Ok(f) => BgResult::Mask(cid, ni, f, of),
                Err(e) if e.is_empty() => BgResult::Message("Abgebrochen – die Maske bleibt, wie sie war".into()),
                Err(e) => BgResult::Failed(e),
            }
        }));
    }
    pub fn ai_done(&mut self, cid: Id, ni: usize, file: String, of: Id) {
        if self.tl().clip(cid).and_then(|c| c.grade.nodes.get(ni)).is_none() {
            self.notify("Der Clip oder Node der KI-Maske ist nicht mehr da");
            return;
        }
        self.ai_edit(cid, ni, |a| {
            a.file = file.clone();
            a.of = of;
            a.enabled = true;
        });
        self.label("KI-Maske berechnen");
        self.notify("KI-Maske fertig – der Node wirkt jetzt nur noch darauf");
    }

    pub fn ai_palette(&mut self, ui: &mut Ui, node: &mut GradeNode) -> bool {
        let mut changed = false;
        if self.color.target != GradeTarget::Clip {
            ui.label(RichText::new("KI-Masken gehören zu einem Clip: oben „Bearbeiten: Clip“ wählen.").color(TXT_DIM));
            return false;
        }
        let a = &mut node.x.ai;
        let running = self.x.task.is_some();
        ui.horizontal(|ui| {
            for (k, n, act, tip) in [
                (0, "👤 Person erkennen", crate::actions::Action::AiMaskPerson, "Findet alle Menschen im Bild und verfolgt sie durch den Clip"),
                (1, "🖱 Gegenstand anklicken", crate::actions::Action::AiMaskObject, "Einen Gegenstand im Viewer anklicken und durch den Clip verfolgen"),
            ] {
                if ui.selectable_label(a.enabled && a.kind == k, n).on_hover_text(tip).clicked() {
                    self.queue.push(act);
                }
            }
        });
        let Some(cid) = self.color_clip() else { return false };
        let range = {
            let c = self.tl().clip(cid).unwrap();
            let (x, y) = (crate::render::mask_index(&self.project, c, c.start), crate::render::mask_index(&self.project, c, c.end() - 1));
            (x.min(y), x.max(y), c.media)
        };
        if a.enabled {
            let (txt, col) = if running {
                ("Es wird gerechnet – unten steht, wie weit".to_string(), ACCENT)
            } else if a.kind == 1 && a.points.is_empty() {
                ("Noch nichts angeklickt".to_string(), TXT_DIM)
            } else if a.file.is_empty() {
                ("Noch nicht berechnet: Der Node verändert bis dahin nichts".to_string(), Color32::from_rgb(240, 180, 90))
            } else if crate::ai_mask::covered(a, range.2, (range.0, range.1)) {
                ("✔ Maske für den ganzen Clip vorhanden".to_string(), Color32::from_rgb(120, 200, 130))
            } else {
                ("Die Maske fehlt oder deckt den Clip nicht ganz ab: bitte neu berechnen".to_string(), Color32::from_rgb(240, 180, 90))
            };
            ui.colored_label(col, txt);
            ui.horizontal(|ui| {
                if ui.add_enabled(!running, egui::Button::new(if a.kind == 0 { "▶ Neu berechnen" } else { "▶ Durch den Clip verfolgen" })).clicked() {
                    self.queue.push(crate::actions::Action::AiMaskCompute);
                }
                if a.kind == 1 {
                    let on = self.color.pick == Pick::Ai;
                    if ui.selectable_label(on, format!("🖱 Klicks ({})", a.points.len())).on_hover_text("Punkte im Viewer setzen").clicked() {
                        self.color.pick = if on { Pick::None } else { Pick::Ai };
                    }
                    if ui.add_enabled(!a.points.is_empty(), egui::Button::new("Letzten Klick zurücknehmen")).clicked() {
                        a.points.pop();
                        changed = true;
                    }
                }
                if ui.button("🗑 Löschen").clicked() {
                    self.queue.push(crate::actions::Action::AiMaskClear);
                }
            });
            egui::Grid::new("aimask").num_columns(2).show(ui, |ui| {
                ui.label("Maske wirkt");
                changed |= ui.checkbox(&mut a.enabled, "").changed();
                ui.end_row();
                ui.label("Rand nach außen/innen");
                changed |= ui.add(egui::Slider::new(&mut a.grow, -1.0..=1.0)).changed();
                ui.end_row();
                ui.label("Weichheit");
                changed |= ui.add(egui::Slider::new(&mut a.soft, 0.0..=1.0)).changed();
                ui.end_row();
                ui.label("Umkehren (Hintergrund)");
                changed |= ui.checkbox(&mut a.invert, "").changed();
                ui.end_row();
                ui.label("Matte anzeigen");
                changed |= ui.checkbox(&mut node.qualifier.show_matte, "").changed();
                ui.end_row();
            });
        }
        ui.label(RichText::new("Alles wird auf diesem Rechner berechnet. Gegenstände: Links klicken = gehört dazu, rechts klicken = gehört nicht dazu; auch auf späteren Bildern zum Nachbessern.").size(11.0).color(TXT_DIM));
        changed
    }

    /// clicks on the picture, and at once what would be recognised from them
    pub fn ai_overlay(&mut self, ui: &mut Ui, r: Rect) {
        let Some(cid) = self.color_clip() else { return };
        let ni = self.color.node;
        let i = self.ai_frame(cid);
        let resp = ui.interact(r, ui.id().with("aipick"), Sense::click()).on_hover_cursor(egui::CursorIcon::Crosshair);
        let p = ui.painter_at(r);
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.color.pick = Pick::None;
            return;
        }
        if let Some(q) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.secondary_clicked()) {
            let (x, y) = self.ai_map(cid, ((q.x - r.left()) / r.width(), (q.y - r.top()) / r.height()), false);
            if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) {
                let add = resp.clicked();
                self.ai_edit(cid, ni, |a| {
                    a.kind = 1;
                    a.enabled = true;
                    a.points.push(AiPoint { frame: i, x, y, add });
                });
                self.label("KI-Maske: Klick");
            } else {
                self.notify("Bitte in das Bild des Clips klicken");
            }
        }
        let pts: Vec<AiPoint> = self.tl().clip(cid).and_then(|c| c.grade.nodes.get(ni)).map(|n| n.x.ai.points.clone()).unwrap_or_default();
        let here: Vec<AiPoint> = pts.iter().filter(|p| p.frame == i).cloned().collect();
        let key = (cid, ni, i, pts.len());
        let busy = self.x.ai.busy.load(std::sync::atomic::Ordering::Relaxed);
        if here.iter().any(|p| p.add) && self.x.ai.want != Some(key) && !busy && self.play.is_none() {
            self.x.ai.want = Some(key);
            self.x.ai.busy.store(true, std::sync::atomic::Ordering::Relaxed);
            let (proj, got, busy, ctx, here) = (self.project.clone(), self.x.ai.got.clone(), self.x.ai.busy.clone(), ui.ctx().clone(), here.clone());
            std::thread::spawn(move || {
                let m = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::ai_mask::preview(&proj, cid, &here))).ok().flatten();
                *got.lock().unwrap() = m.map(|m| (key, m));
                busy.store(false, std::sync::atomic::Ordering::Relaxed);
                ctx.request_repaint();
            });
        }
        if let Some((k, m)) = self.x.ai.got.lock().unwrap().take() {
            let px: Vec<Color32> = m.v.iter().map(|v| Color32::from_rgba_unmultiplied(255, 60, 60, (v * 120.0) as u8)).collect();
            let img = egui::ColorImage::new([m.w, m.h], px);
            self.x.ai.tex = Some((k, ui.ctx().load_texture("aipreview", img, egui::TextureOptions::LINEAR)));
        }
        if let Some((k, t)) = self.x.ai.tex.as_ref().filter(|t| t.0 == key) {
            let c = |x: f32, y: f32| {
                let (u, v) = self.ai_map(k.0, (x, y), true);
                pos2(r.left() + u * r.width(), r.top() + v * r.height())
            };
            let mut mesh = egui::Mesh::with_texture(t.id());
            for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                mesh.vertices.push(egui::epaint::Vertex { pos: c(x, y), uv: pos2(x, y), color: Color32::WHITE });
            }
            mesh.indices = vec![0, 1, 2, 0, 2, 3];
            p.add(egui::Shape::mesh(mesh));
        }
        for q in &here {
            let (u, v) = self.ai_map(cid, (q.x, q.y), true);
            let c = pos2(r.left() + u * r.width(), r.top() + v * r.height());
            let col = if q.add { Color32::from_rgb(90, 220, 110) } else { Color32::from_rgb(240, 80, 80) };
            p.circle(c, 6.0, col, Stroke::new(1.5, Color32::WHITE));
            p.text(c, egui::Align2::CENTER_CENTER, if q.add { "+" } else { "−" }, egui::FontId::proportional(11.0), Color32::BLACK);
        }
        let t = if busy { "Wird erkannt …" } else { "Links klicken: gehört dazu · Rechts klicken: gehört nicht dazu · Esc beendet" };
        p.text(r.center_top() + vec2(0.0, 8.0), egui::Align2::CENTER_TOP, t, egui::FontId::proportional(13.0), Color32::WHITE);
        if busy {
            egui::Spinner::new().paint_at(ui, Rect::from_center_size(r.center_top() + vec2(0.0, 40.0), vec2(22.0, 22.0)));
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn click_lands_where_it_was_made() {
        let t = Transform { zoom_x: 1.7, zoom_y: 1.7, pos_x: 120.0, pos_y: -40.0, rotation: 23.0, flip_h: true, ..Default::default() };
        for src in [(1920.0, 1080.0), (1080.0, 1920.0), (4000.0, 3000.0)] {
            for p in [(0.2, 0.3), (0.9, 0.55)] {
                let q = place(&t, (1920.0, 1080.0), src, p, false);
                let b = place(&t, (1920.0, 1080.0), src, q, true);
                assert!((b.0 - p.0).abs() < 1e-4 && (b.1 - p.1).abs() < 1e-4, "{p:?} {b:?}");
            }
        }
        // compared with the real picture: a dot of the source found again in the result
        let mut s = crate::imgops::Img::filled(200, 100, [0.0, 0.0, 0.0, 1.0]);
        for y in 28..32 {
            for x in 138..142 {
                s.px[y * 200 + x] = [1.0; 4];
            }
        }
        let mut d = crate::imgops::Img::new(320, 180);
        let t = Transform { zoom_x: 0.9, zoom_y: 0.9, pos_x: 20.0, pos_y: 9.0, rotation: 15.0, ..Default::default() };
        crate::imgops::composite(&mut d, &s, &t, 1.0, 1.0);
        let (b, _) = d.px.iter().enumerate().max_by(|a, b| a.1[0].total_cmp(&b.1[0])).unwrap();
        let q = place(&t, (320.0, 180.0), (200.0, 100.0), (0.7, 0.3), true);
        assert!((q.0 * 320.0 - (b % 320) as f32).abs() < 4.0 && (q.1 * 180.0 - (b / 320) as f32).abs() < 4.0);
    }
}
