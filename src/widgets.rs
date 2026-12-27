//! Custom widgets: color wheels, curves, knobs, faders, meters.
use crate::app::*;
use crate::model::*;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, Ui};

fn dir(theta: f32) -> [f32; 3] {
    use std::f32::consts::TAU;
    [theta.cos(), (theta - TAU / 3.0).cos(), (theta + TAU / 3.0).cos()]
}

/// A color wheel editing (r,g,b) offsets around `neutral` and a master value (y) via the ring below.
/// Returns true if changed.
pub fn color_wheel(ui: &mut Ui, id: &str, label: &str, w: &mut Wheel, neutral: f32, range: f32, y_range: (f32, f32), size: f32) -> bool {
    let mut changed = false;
    ui.vertical(|ui| {
        ui.set_width(size + 8.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(label).size(11.5).color(TXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new(egui::RichText::new("↺").size(11.0)).frame(false)).on_hover_text("Zurücksetzen").clicked() {
                    w.r = neutral;
                    w.g = neutral;
                    w.b = neutral;
                    w.y = if neutral == 1.0 { 1.0 } else { 0.0 };
                    changed = true;
                }
            });
        });
        let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
        let p = ui.painter_at(rect.expand(2.0));
        let c = rect.center();
        let rad = size / 2.0 - 4.0;
        // hue ring
        let n = 96;
        for i in 0..n {
            let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
            let d = dir(a0);
            let col = Color32::from_rgb(((0.5 + 0.45 * d[0]) * 255.0) as u8, ((0.5 + 0.45 * d[1]) * 255.0) as u8, ((0.5 + 0.45 * d[2]) * 255.0) as u8);
            let pts = vec![c + vec2(a0.cos(), -a0.sin()) * rad, c + vec2(a1.cos(), -a1.sin()) * rad, c + vec2(a1.cos(), -a1.sin()) * (rad - 5.0), c + vec2(a0.cos(), -a0.sin()) * (rad - 5.0)];
            p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
        }
        p.circle_filled(c, rad - 6.0, Color32::from_rgb(30, 30, 33));
        p.line_segment([c - vec2(rad - 8.0, 0.0), c + vec2(rad - 8.0, 0.0)], Stroke::new(1.0, Color32::from_gray(55)));
        p.line_segment([c - vec2(0.0, rad - 8.0), c + vec2(0.0, rad - 8.0)], Stroke::new(1.0, Color32::from_gray(55)));
        // puck from rgb
        let o = [w.r - neutral, w.g - neutral, w.b - neutral];
        let mean = (o[0] + o[1] + o[2]) / 3.0;
        let x = o[0] - mean;
        let yv = (o[1] - o[2]) / 3f32.sqrt();
        let scale = (rad - 10.0) / range;
        let puck = c + vec2(x * scale, -yv * scale);
        p.circle_stroke(puck, 5.0, Stroke::new(1.5, Color32::WHITE));
        p.circle_filled(puck, 2.0, Color32::WHITE);
        if resp.dragged() {
            let d = resp.drag_delta();
            let fine = ui.input(|i| i.modifiers.shift);
            let k = if fine { 0.25 } else { 1.0 };
            let nx = (x + d.x / scale * k).clamp(-range, range);
            let ny = (yv - d.y / scale * k).clamp(-range, range);
            // back to rgb: o = nx*dir_r + ... ; dir(theta): r=cos, g=cos(t-120), b=cos(t+120)
            let m = (nx * nx + ny * ny).sqrt();
            let th = ny.atan2(nx);
            let dd = dir(th);
            w.r = neutral + mean + m * dd[0];
            w.g = neutral + mean + m * dd[1];
            w.b = neutral + mean + m * dd[2];
            changed = true;
        }
        if resp.double_clicked() {
            let m = (w.r + w.g + w.b) / 3.0 - neutral;
            w.r = neutral + m;
            w.g = neutral + m;
            w.b = neutral + m;
            changed = true;
        }
        // master jog
        let (jr, jresp) = ui.allocate_exact_size(vec2(size, 12.0), Sense::drag());
        let jp = ui.painter_at(jr);
        jp.rect_filled(jr, 6.0, Color32::from_rgb(44, 44, 50));
        let t = ((w.y - y_range.0) / (y_range.1 - y_range.0)).clamp(0.0, 1.0);
        let tx = jr.left() + 6.0 + t * (jr.width() - 12.0);
        for k in 0..12 {
            let xx = jr.left() + 6.0 + (k as f32 / 11.0) * (jr.width() - 12.0);
            jp.line_segment([pos2(xx, jr.top() + 3.0), pos2(xx, jr.bottom() - 3.0)], Stroke::new(1.0, Color32::from_gray(70)));
        }
        jp.circle_filled(pos2(tx, jr.center().y), 5.0, Color32::from_gray(210));
        if jresp.dragged() {
            let fine = ui.input(|i| i.modifiers.shift);
            w.y = (w.y + jresp.drag_delta().x / jr.width() * (y_range.1 - y_range.0) * if fine { 0.2 } else { 0.5 }).clamp(y_range.0, y_range.1);
            changed = true;
        }
        jresp.on_hover_text("Ziehen: Master (Umschalt = fein)");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let fmt = |v: f32| format!("{:.2}", v);
            for (lbl, col, v) in [("Y", Color32::from_gray(220), &mut w.y), ("R", Color32::from_rgb(230, 90, 90), &mut w.r), ("G", Color32::from_rgb(90, 210, 110), &mut w.g), ("B", Color32::from_rgb(100, 140, 240), &mut w.b)] {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(lbl).size(9.0).color(col));
                    if ui.add(egui::DragValue::new(v).speed(0.002).custom_formatter(|v, _| fmt(v as f32)).min_decimals(2)).changed() {
                        changed = true;
                    }
                });
            }
        });
        let _ = id;
    });
    changed
}

/// horizontal bar slider like a primaries bar
pub fn param(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, def: f32) -> bool {
    let mut ch = false;
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(label).size(10.0).color(TXT_DIM));
        let r = ui.add(egui::DragValue::new(v).speed((range.end() - range.start()) / 400.0).range(range).max_decimals(3));
        if r.double_clicked() {
            *v = def;
            ch = true;
        }
        ch |= r.changed();
        r.on_hover_text("Ziehen zum Ändern, Doppelklick = Standard");
    });
    ch
}

pub fn knob(ui: &mut Ui, label: &str, v: &mut f32, min: f32, max: f32, def: f32, unit: &str) -> bool {
    let size = 34.0;
    let mut ch = false;
    ui.vertical(|ui| {
        ui.set_width(size + 10.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        let c = rect.center();
        let r = size / 2.0 - 3.0;
        p.circle_filled(c, r, Color32::from_rgb(50, 50, 56));
        p.circle_stroke(c, r, Stroke::new(1.0, Color32::from_gray(80)));
        let t = ((*v - min) / (max - min)).clamp(0.0, 1.0);
        let a = (-225.0 + t * 270.0f32).to_radians();
        let tip = c + vec2(a.cos(), a.sin()) * (r - 3.0);
        p.line_segment([c, tip], Stroke::new(2.0, ACCENT));
        if resp.dragged() {
            let d = resp.drag_delta();
            *v = (*v + (d.x - d.y) / 150.0 * (max - min)).clamp(min, max);
            ch = true;
        }
        if resp.double_clicked() {
            *v = def;
            ch = true;
        }
        resp.on_hover_text(format!("{label}: {:.1}{unit} (Doppelklick = Standard)", v));
        ui.label(egui::RichText::new(label).size(9.0).color(TXT_DIM));
    });
    ch
}

pub fn meter(p: &egui::Painter, r: Rect, l: f32, rr: f32) {
    p.rect_filled(r, 1.0, Color32::from_rgb(14, 14, 16));
    let half = r.width() / 2.0;
    for (i, v) in [l, rr].iter().enumerate() {
        let db = crate::audio::gain_to_db(*v).max(-60.0);
        let t = (db + 60.0) / 60.0;
        let bar = Rect::from_min_max(pos2(r.left() + i as f32 * half + 1.0, r.bottom() - t * r.height()), pos2(r.left() + (i + 1) as f32 * half - 1.0, r.bottom()));
        // gradient segments
        let segs = 30;
        for s in 0..segs {
            let y0 = r.bottom() - (s as f32 / segs as f32) * r.height();
            let y1 = r.bottom() - ((s + 1) as f32 / segs as f32) * r.height();
            if y1 < bar.top() - 0.5 {
                continue;
            }
            let frac = s as f32 / segs as f32;
            let col = if frac > 0.9 { Color32::from_rgb(230, 60, 50) } else if frac > 0.75 { Color32::from_rgb(230, 200, 60) } else { Color32::from_rgb(60, 200, 90) };
            p.rect_filled(Rect::from_min_max(pos2(bar.left(), y1.max(bar.top()) + 0.5), pos2(bar.right(), y0)), 0.0, col);
        }
    }
}

pub fn fader(ui: &mut Ui, id: egui::Id, db: &mut f32, h: f32, meter_lr: (f32, f32)) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(44.0, h), Sense::click_and_drag());
    let p = ui.painter_at(rect);
    let track = Rect::from_min_max(pos2(rect.left() + 8.0, rect.top() + 6.0), pos2(rect.left() + 12.0, rect.bottom() - 6.0));
    p.rect_filled(track, 2.0, Color32::from_rgb(14, 14, 16));
    let to_y = |d: f32| track.bottom() - crate::timeline_ui::db_to_y(d) * track.height();
    for mark in [12.0, 6.0, 0.0, -6.0, -12.0, -24.0, -40.0] {
        let y = to_y(mark);
        p.line_segment([pos2(track.right() + 2.0, y), pos2(track.right() + 6.0, y)], Stroke::new(1.0, Color32::from_gray(90)));
        p.text(pos2(track.right() + 7.0, y), Align2::LEFT_CENTER, format!("{}", mark as i32), FontId::proportional(8.0), TXT_DIM);
    }
    let y = to_y(*db);
    let cap = Rect::from_center_size(pos2(track.center().x, y), vec2(18.0, 10.0));
    p.rect_filled(cap, 2.0, Color32::from_gray(200));
    p.line_segment([pos2(cap.left(), y), pos2(cap.right(), y)], Stroke::new(1.0, Color32::BLACK));
    let mr = Rect::from_min_max(pos2(rect.right() - 10.0, track.top()), pos2(rect.right() - 1.0, track.bottom()));
    meter(&p, mr, meter_lr.0, meter_lr.1);
    let mut ch = false;
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let cur = crate::timeline_ui::db_to_y(*db);
        let nv = (cur - resp.drag_delta().y / track.height() * if fine { 0.2 } else { 1.0 }).clamp(0.0, 1.0);
        *db = (crate::timeline_ui::y_to_db(nv) * 10.0).round() / 10.0;
        if *db < -59.5 {
            *db = -100.0;
        }
        ch = true;
    }
    if resp.double_clicked() {
        *db = 0.0;
        ch = true;
    }
    let _ = id;
    resp.on_hover_text(format!("{:+.1} dB (Doppelklick = 0 dB)", db));
    ch
}

/// Curve editor; returns true when changed
pub fn curve_editor(ui: &mut Ui, id: &str, pts: &mut Vec<[f32; 2]>, col: Color32, size: egui::Vec2) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, Color32::from_rgb(22, 22, 25));
    for k in 1..4 {
        let x = rect.left() + rect.width() * k as f32 / 4.0;
        let y = rect.top() + rect.height() * k as f32 / 4.0;
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0, Color32::from_gray(45)));
        p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, Color32::from_gray(45)));
    }
    p.line_segment([rect.left_bottom(), rect.right_top()], Stroke::new(1.0, Color32::from_gray(60)));
    let to_s = |q: [f32; 2]| pos2(rect.left() + q[0] * rect.width(), rect.bottom() - q[1] * rect.height());
    let from_s = |s: egui::Pos2| [((s.x - rect.left()) / rect.width()).clamp(0.0, 1.0), ((rect.bottom() - s.y) / rect.height()).clamp(0.0, 1.0)];
    let tbl = crate::color::curve_table(pts);
    let mut line = vec![];
    for i in 0..=100 {
        let x = i as f32 / 100.0;
        let y = tbl.as_ref().map(|t| t[(x * 1023.0) as usize]).unwrap_or(x);
        line.push(to_s([x, y]));
    }
    p.add(egui::Shape::line(line, Stroke::new(1.5, col)));
    let mut changed = false;
    let mem = egui::Id::new(("curvedrag", id));
    let mut dragging: Option<usize> = ui.ctx().memory(|m| m.data.get_temp(mem)).flatten();
    if resp.drag_started() {
        if let Some(pp) = ui.input(|i| i.pointer.press_origin()) {
            let hit = pts.iter().position(|q| to_s(*q).distance(pp) < 8.0);
            dragging = match hit {
                Some(i) => Some(i),
                None => {
                    pts.push(from_s(pp));
                    pts.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
                    let np = from_s(pp);
                    changed = true;
                    pts.iter().position(|q| *q == np)
                }
            };
        }
    }
    if resp.dragged() {
        if let (Some(i), Some(pp)) = (dragging, resp.interact_pointer_pos()) {
            if i < pts.len() {
                let mut np = from_s(pp);
                let n = pts.len();
                if i == 0 {
                    np[0] = np[0].min(pts.get(1).map(|q| q[0] - 0.01).unwrap_or(1.0));
                } else if i == n - 1 {
                    np[0] = np[0].max(pts[i - 1][0] + 0.01);
                } else {
                    np[0] = np[0].clamp(pts[i - 1][0] + 0.01, pts[i + 1][0] - 0.01);
                }
                pts[i] = np;
                changed = true;
            }
        }
    }
    if resp.drag_stopped() {
        dragging = None;
    }
    if resp.clicked() {
        if let Some(pp) = resp.interact_pointer_pos() {
            if !pts.iter().any(|q| to_s(*q).distance(pp) < 8.0) {
                pts.push(from_s(pp));
                pts.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
                changed = true;
            }
        }
    }
    if resp.secondary_clicked() {
        if let Some(pp) = resp.interact_pointer_pos() {
            if let Some(i) = pts.iter().position(|q| to_s(*q).distance(pp) < 8.0) {
                if pts.len() > 2 {
                    pts.remove(i);
                    changed = true;
                }
            }
        }
    }
    ui.ctx().memory_mut(|m| m.data.insert_temp(mem, dragging));
    for q in pts.iter() {
        p.circle_filled(to_s(*q), 4.0, col);
        p.circle_stroke(to_s(*q), 4.0, Stroke::new(1.0, Color32::BLACK));
    }
    resp.on_hover_text("Klicken: Punkt hinzufügen · Ziehen: verschieben · Rechtsklick: Punkt löschen");
    changed
}

pub fn color_edit_u8(ui: &mut Ui, c: &mut [u8; 4]) -> bool {
    let mut col = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
    let r = egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::OnlyBlend);
    if r.changed() {
        *c = col.to_srgba_unmultiplied();
        return true;
    }
    false
}

pub fn color_edit_u8_3(ui: &mut Ui, c: &mut [u8; 3]) -> bool {
    let mut col = [c[0], c[1], c[2]];
    let r = ui.color_edit_button_srgb(&mut col);
    if r.changed() {
        *c = col;
        return true;
    }
    false
}

pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(title).size(12.0).strong().color(Color32::from_gray(225)));
    ui.separator();
}

pub fn panel_title(ui: &mut Ui, title: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, Color32::from_rgb(36, 36, 40));
    ui.painter().text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, title, FontId::proportional(12.0), TXT);
}
