//! controls of a 3D scene: list of bodies and lights, camera, keyframes
use crate::scene3d::*;
use crate::app::{ACCENT, BG0, TXT_DIM};
use eframe::egui::{self, vec2, RichText, Sense, Ui};

#[derive(Default)]
pub struct Said {
    pub changed: bool,
    pub jump: Option<i64>,
    pub note: Option<String>,
}

fn row(ui: &mut Ui, s: &mut Scene, o: &mut Said, of: u32, rel: i64, name: &str, ps: &[(u8, &str, f32, f32, f32)]) {
    ui.label(name);
    ui.horizontal(|ui| {
        let now = |s: &Scene, p: u8| s.at(rel as f64).value(of, p).copied().unwrap_or(0.0);
        let anim = |s: &Scene, p: u8| s.keys.iter().any(|k| k.of == of && k.p == p);
        for (p, pre, speed, lo, hi) in ps {
            let mut v = now(s, *p);
            if ui.add(egui::DragValue::new(&mut v).speed(*speed).range(*lo..=*hi).max_decimals(2).prefix(*pre)).changed() {
                if anim(s, *p) {
                    s.set_key(of, *p, rel, v);
                } else if let Some(x) = s.value(of, *p) {
                    *x = v;
                }
                o.changed = true;
            }
        }
        let any = ps.iter().any(|p| anim(s, p.0));
        let here = s.keys.iter().any(|k| k.of == of && k.frame == rel && ps.iter().any(|p| p.0 == k.p));
        let b = egui::Button::new(RichText::new(if here { "◆" } else { "◇" }).color(if any { ACCENT } else { TXT_DIM })).frame(false);
        if ui.add(b).on_hover_text(if here { "Keyframe entfernen" } else { "Keyframe setzen – der Wert wird animiert" }).clicked() {
            for p in ps {
                let v = now(s, p.0);
                if here {
                    s.keys.retain(|k| !(k.of == of && k.p == p.0 && k.frame == rel));
                    if !anim(s, p.0) {
                        if let Some(x) = s.value(of, p.0) {
                            *x = v;
                        }
                    }
                } else {
                    s.set_key(of, p.0, rel, v);
                }
            }
            o.changed = true;
        }
        if any {
            let f: Vec<i64> = s.keys.iter().filter(|k| k.of == of && ps.iter().any(|p| p.0 == k.p)).map(|k| k.frame).collect();
            for (t, to) in [("◂", f.iter().filter(|x| **x < rel).max()), ("▸", f.iter().filter(|x| **x > rel).min())] {
                if ui.add_enabled(to.is_some(), egui::Button::new(t).small()).clicked() {
                    o.jump = to.copied();
                }
            }
        }
    });
    ui.end_row();
}

/// turns the camera around the point it looks at
fn orbit(c: &mut Camera, dx: f32, dy: f32, zoom: f32) {
    let d = [0, 1, 2].map(|k| c.pos[k] - c.look[k]);
    let r = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(0.05);
    let (mut a, mut e) = (d[0].atan2(d[2]), (d[1] / r).clamp(-1.0, 1.0).asin());
    a -= dx * 0.01;
    e = (e + dy * 0.01).clamp(-1.5, 1.5);
    let r = (r * (1.0 - zoom * 0.002)).clamp(0.2, 200.0);
    c.pos = [c.look[0] + r * e.cos() * a.sin(), c.look[1] + r * e.sin(), c.look[2] + r * e.cos() * a.cos()];
}

fn models(o: &mut Said) -> Option<String> {
    let f = crate::dlg::file().add_filter("3D-Modelle", &["obj", "glb", "gltf", "stl"]).pick_file()?.to_string_lossy().to_string();
    match load(&f) {
        Ok(_) => Some(f),
        Err(e) => {
            o.note = Some(format!("Das Modell lässt sich nicht öffnen: {e}"));
            None
        }
    }
}

pub fn controls(ui: &mut Ui, s: &mut Scene, rel: i64) -> Said {
    let mut o = Said::default();
    let mem = ui.id().with("scene3dsel");
    let mut sel: u32 = ui.data(|d| d.get_temp(mem)).unwrap_or_else(|| s.bodies.first().map_or(0, |b| b.id));
    if sel != 0 && !s.bodies.iter().any(|b| b.id == sel) && !s.lights.iter().any(|l| l.id == sel) {
        sel = 0;
    }
    ui.horizontal_wrapped(|ui| {
        ui.menu_button("➕ Körper", |ui| {
            for shape in [Shape::Text("Text".into()), Shape::Plane, Shape::Cube, Shape::Sphere, Shape::Cylinder, Shape::Cone, Shape::Torus, Shape::Model(String::new())] {
                let model = matches!(shape, Shape::Model(_));
                if ui.button(if model { "Modell aus Datei …" } else { shape.name() }).clicked() {
                    ui.close();
                    let shape = if model { models(&mut o).map(Shape::Model) } else { Some(shape) };
                    if let Some(shape) = shape {
                        s.next += 1;
                        let name = match &shape {
                            Shape::Model(f) => std::path::Path::new(f).file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
                            x => x.name().into(),
                        };
                        s.bodies.push(Body { id: s.next, name, picture: shape == Shape::Plane, shape, ..Default::default() });
                        sel = s.next;
                        o.changed = true;
                    }
                }
            }
        });
        ui.menu_button("➕ Licht", |ui| {
            for (k, n) in [(LightKind::Sun, "Sonne"), (LightKind::Spot, "Scheinwerfer"), (LightKind::Point, "Glühbirne")] {
                if ui.button(n).clicked() {
                    s.next += 1;
                    s.lights.push(Light { id: s.next, kind: k, ..Default::default() });
                    sel = s.next;
                    o.changed = true;
                    ui.close();
                }
            }
        });
    });
    egui::Frame::new().fill(BG0).inner_margin(4.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.selectable_value(&mut sel, 0, "🎥 Kamera und Umgebung");
        let mut kill = None;
        for (id, name, on) in s.bodies.iter_mut().map(|b| (b.id, format!("■ {}", if b.name.is_empty() { b.shape.name() } else { &b.name }), &mut b.on)).chain(s.lights.iter_mut().map(|l| {
            let n = match l.kind {
                LightKind::Sun => "💡 Sonne",
                LightKind::Spot => "💡 Scheinwerfer",
                LightKind::Point => "💡 Glühbirne",
            };
            (l.id, n.to_string(), &mut l.on)
        })) {
            ui.horizontal(|ui| {
                o.changed |= ui.checkbox(on, "").on_hover_text("anzeigen").changed();
                ui.selectable_value(&mut sel, id, name);
                if ui.small_button("🗑").on_hover_text("Entfernen").clicked() {
                    kill = Some(id);
                }
            });
        }
        if let Some(k) = kill {
            s.bodies.retain(|b| b.id != k);
            s.lights.retain(|l| l.id != k);
            s.keys.retain(|x| x.of != k);
            o.changed = true;
        }
    });
    ui.add_space(4.0);
    const FAR: f32 = 1000.0;
    let xyz = |a: u8, speed: f32, lo: f32| [(a, "X ", speed, lo, FAR), (a + 1, "Y ", speed, lo, FAR), (a + 2, "Z ", speed, lo, FAR)];
    if sel == 0 {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click_and_drag());
        ui.painter().rect_filled(r, 4.0, if resp.dragged() { ACCENT.gamma_multiply(0.35) } else { BG0 });
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "Hier ziehen: um die Szene fahren · Mausrad: näher/weiter", egui::FontId::proportional(11.0), TXT_DIM);
        let wheel = if resp.hovered() { ui.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
        let d = resp.drag_delta();
        if d != egui::Vec2::ZERO || wheel != 0.0 {
            let mut c = s.at(rel as f64).cam;
            orbit(&mut c, d.x, d.y, wheel);
            for k in 0..3u8 {
                if s.keys.iter().any(|x| x.of == 0 && x.p == k) {
                    s.set_key(0, k, rel, c.pos[k as usize]);
                } else {
                    s.cam.pos[k as usize] = c.pos[k as usize];
                }
            }
            o.changed = true;
        }
        egui::Grid::new("scene_cam").num_columns(2).show(ui, |ui| {
            row(ui, s, &mut o, 0, rel, "Kamera steht", &xyz(0, 0.02, -FAR));
            row(ui, s, &mut o, 0, rel, "Kamera sieht auf", &xyz(3, 0.02, -FAR));
            row(ui, s, &mut o, 0, rel, "Brennweite", &[(6, "", 0.3, 8.0, 400.0)]);
            row(ui, s, &mut o, 0, rel, "Schräglage", &[(7, "", 0.3, -180.0, 180.0)]);
            ui.label("Umgebungslicht");
            o.changed |= ui.add(egui::Slider::new(&mut s.ambient, 0.0..=2.0)).changed();
            ui.end_row();
            ui.label("Himmel / Boden");
            ui.horizontal(|ui| {
                o.changed |= crate::widgets::color_edit_u8_3(ui, &mut s.sky);
                o.changed |= crate::widgets::color_edit_u8_3(ui, &mut s.ground);
                o.changed |= ui.checkbox(&mut s.backdrop, "als Hintergrund zeigen").changed();
            });
            ui.end_row();
        });
    } else if s.bodies.iter().any(|b| b.id == sel) {
        egui::Grid::new("scene_body").num_columns(2).show(ui, |ui| {
            let b = s.bodies.iter_mut().find(|b| b.id == sel).unwrap();
            ui.label("Name");
            o.changed |= ui.text_edit_singleline(&mut b.name).changed();
            ui.end_row();
            match &mut b.shape {
                Shape::Text(t) => {
                    ui.label("Text");
                    o.changed |= ui.add(egui::TextEdit::multiline(t).desired_rows(2)).changed();
                    ui.end_row();
                    ui.label("Fett");
                    o.changed |= ui.checkbox(&mut b.bold, "").changed();
                    ui.end_row();
                }
                Shape::Model(f) => {
                    ui.label("Datei");
                    ui.horizontal(|ui| {
                        if ui.button("Andere …").on_hover_text(f.as_str()).clicked() {
                            if let Some(n) = models(&mut o) {
                                *f = n;
                                o.changed = true;
                            }
                        }
                    });
                    ui.end_row();
                }
                _ => {}
            }
            if let Err(e) = mesh(b) {
                ui.label("");
                ui.colored_label(egui::Color32::from_rgb(240, 120, 100), e);
                ui.end_row();
            }
            row(ui, s, &mut o, sel, rel, "Lage", &xyz(0, 0.02, -FAR));
            row(ui, s, &mut o, sel, rel, "Drehung", &[(3, "X ", 0.5, -36000.0, 36000.0), (4, "Y ", 0.5, -36000.0, 36000.0), (5, "Z ", 0.5, -36000.0, 36000.0)]);
            row(ui, s, &mut o, sel, rel, "Größe", &xyz(6, 0.01, 0.001));
            let b = s.bodies.iter_mut().find(|b| b.id == sel).unwrap();
            ui.label("Oberfläche");
            ui.horizontal(|ui| {
                o.changed |= crate::widgets::color_edit_u8_3(ui, &mut b.color);
                o.changed |= ui.checkbox(&mut b.picture, "Bild vom Eingang").on_hover_text("Legt das Bild vom Eingang „Bild auf Körpern“ auf die Oberfläche").changed();
            });
            ui.end_row();
            for (n, v) in [("Metall", &mut b.metal), ("Rauheit", &mut b.rough)] {
                ui.label(n);
                o.changed |= ui.add(egui::Slider::new(v, 0.0..=1.0)).changed();
                ui.end_row();
            }
            row(ui, s, &mut o, sel, rel, "Deckkraft", &[(9, "", 0.01, 0.0, 1.0)]);
            row(ui, s, &mut o, sel, rel, "Selbstleuchten", &[(10, "", 0.01, 0.0, 4.0)]);
        });
    } else {
        egui::Grid::new("scene_light").num_columns(2).show(ui, |ui| {
            row(ui, s, &mut o, sel, rel, "Lage", &xyz(0, 0.02, -FAR));
            row(ui, s, &mut o, sel, rel, "Helligkeit", &[(3, "", 0.02, 0.0, 50.0)]);
            let l = s.lights.iter_mut().find(|l| l.id == sel).unwrap();
            ui.label("Farbe");
            o.changed |= crate::widgets::color_edit_u8_3(ui, &mut l.color);
            ui.end_row();
            if l.kind == LightKind::Point {
                return;
            }
            ui.label("Schatten");
            o.changed |= ui.checkbox(&mut l.shadow, "").changed();
            ui.end_row();
            if l.kind == LightKind::Spot {
                ui.label("Öffnung");
                o.changed |= ui.add(egui::Slider::new(&mut l.angle, 5.0..=150.0).suffix("°")).changed();
                ui.end_row();
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(mem, sel));
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orbit_keeps_the_distance_and_every_page_draws() {
        let mut c = Camera::default();
        let r = |c: &Camera| c.pos.iter().map(|v| v * v).sum::<f32>().sqrt();
        let a = r(&c);
        orbit(&mut c, 120.0, 40.0, 0.0);
        assert!((r(&c) - a).abs() < 1e-3 && c.pos[0].abs() > 1.0);
        orbit(&mut c, 0.0, 9999.0, 100.0);
        assert!(r(&c) < a && c.pos[1] > 0.0);
        let mut s = Scene::default();
        s.lights.push(Light { id: 7, kind: LightKind::Spot, ..Default::default() });
        s.bodies.push(Body { id: 8, shape: Shape::Text("A".into()), ..Default::default() });
        s.bodies.push(Body { id: 9, shape: Shape::Model("fehlt.obj".into()), ..Default::default() });
        s.set_key(0, 0, 3, 1.0);
        let ctx = egui::Context::default();
        for sel in [0u32, 1, 2, 7, 8, 9, 55] {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let id = ui.id().with("scene3dsel");
                    ui.data_mut(|d| d.insert_temp(id, sel));
                    assert!(!controls(ui, &mut s, 5).changed);
                });
            });
        }
    }
}
