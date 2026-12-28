//! Controls of OpenFX plugins: built from the list the plugin hands over.
use crate::app::{App, DragItem};
use crate::model::*;
use crate::ofx::{self, OfxFx, ParamDesc, Shot, State};
use egui::{Color32, RichText, Sense, Ui};
use serde_json::{json, Value};

const DIM: Color32 = Color32::from_gray(150);

fn nums(v: &Value) -> Vec<f64> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default()
}
/// all controls of a plugin; true = a value was changed
pub fn controls(ui: &mut Ui, o: &mut OfxFx, s: Shot, size: (f64, f64)) -> bool {
    match ofx::state(s.key) {
        State::Error(e) => {
            ui.colored_label(Color32::from_rgb(235, 130, 110), format!("Plugin {e}."));
            if ui.button("Noch einmal versuchen").clicked() {
                ofx::retry(s.key);
            }
        }
        State::Busy(t) if t > 0.3 => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(format!("Plugin rechnet … {t:.0} s")).size(11.0));
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
        }
        State::Ready(ms) => {
            ui.label(RichText::new(format!("{ms:.0} ms je Bild")).size(10.5).color(DIM));
        }
        _ => {}
    }
    let asked = egui::Id::new(("ofx_asked", s.key));
    let Some(list) = ofx::params(s.key) else {
        if !ui.data(|d| d.get_temp::<bool>(asked).unwrap_or(false)) {
            ui.data_mut(|d| d.insert_temp(asked, true));
            ofx::edit(o, s, size, json!({}), "");
        }
        if !matches!(ofx::state(s.key), State::Error(_)) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Plugin wird geladen …");
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
        }
        return false;
    };
    let mut ch = false;
    let filter_id = egui::Id::new(("ofx_find", s.key));
    let mut find: String = ui.data(|d| d.get_temp(filter_id)).unwrap_or_default();
    let shown = list.iter().filter(|p| !p.secret).count();
    if shown > 20 {
        ui.add(egui::TextEdit::singleline(&mut find).hint_text("Regler suchen …").desired_width(f32::INFINITY));
        ui.data_mut(|d| d.insert_temp(filter_id, find.clone()));
    }
    let find = find.trim().to_lowercase();
    if find.is_empty() {
        level(ui, &list, "", o, s, size, &mut ch, 0);
    } else {
        let mut n = 0;
        for p in list.iter().filter(|p| !p.secret && p.label.to_lowercase().contains(&find)) {
            ch |= control(ui, p, o, s, size);
            n += 1;
        }
        if n == 0 {
            ui.label(RichText::new("Kein Regler mit diesem Namen").color(DIM));
        }
    }
    if ofx::editing() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
    }
    ch
}
#[allow(clippy::too_many_arguments)]
fn level(ui: &mut Ui, list: &[ParamDesc], parent: &str, o: &mut OfxFx, s: Shot, size: (f64, f64), ch: &mut bool, depth: usize) {
    if depth > 6 {
        return;
    }
    for p in list.iter().filter(|p| p.parent == parent && !p.secret) {
        if p.ty == "Group" {
            // an empty group would be a dead end
            if list.iter().any(|q| q.parent == p.name && !q.secret) {
                egui::CollapsingHeader::new(&p.label).id_salt((s.key, &p.name)).default_open(p.open).show(ui, |ui| level(ui, list, &p.name, o, s, size, ch, depth + 1));
            }
        } else {
            *ch |= control(ui, p, o, s, size);
        }
    }
}
fn control(ui: &mut Ui, p: &ParamDesc, o: &mut OfxFx, s: Shot, size: (f64, f64)) -> bool {
    let label = if p.label.is_empty() { &p.name } else { &p.label };
    if matches!(p.ty.as_str(), "Page" | "Custom" | "Parametric" | "Bytes" | "Group") {
        return false;
    }
    let cur = o.vals.get(&p.name).cloned().unwrap_or_else(|| p.value.clone());
    if p.ty == "PushButton" {
        let r = ui.add_enabled(p.enabled, egui::Button::new(label));
        let r = if p.hint.is_empty() { r } else { r.on_hover_text(&p.hint) };
        if r.clicked() {
            ofx::edit(o, s, size, json!({}), &p.name);
        }
        return false;
    }
    let mut new: Option<Value> = None;
    // dragging: the plugin itself is only told at the end
    let mut done = false;
    let r = ui
        .add_enabled_ui(p.enabled, |ui| {
            ui.horizontal(|ui| {
                match p.ty.as_str() {
                    "Boolean" => {
                        let mut b = nums(&cur).first().is_some_and(|v| *v != 0.0);
                        if ui.checkbox(&mut b, label).changed() {
                            new = Some(json!([b as i32]));
                            done = true;
                        }
                    }
                    "Choice" | "StrChoice" => {
                        ui.label(label);
                        let i = if p.ty == "Choice" { nums(&cur).first().map(|v| *v as usize) } else { p.enums.iter().position(|e| Some(e.as_str()) == cur.as_str()) };
                        let t = i.and_then(|i| p.choices.get(i)).cloned().unwrap_or_else(|| cur.as_str().unwrap_or("–").to_string());
                        egui::ComboBox::from_id_salt((s.key, &p.name)).selected_text(t).width(150.0).show_ui(ui, |ui| {
                            for (k, c) in p.choices.iter().enumerate() {
                                if ui.selectable_label(Some(k) == i, c).clicked() && Some(k) != i {
                                    new = Some(if p.ty == "Choice" { json!([k]) } else { json!(p.enums.get(k).unwrap_or(c)) });
                                    done = true;
                                }
                            }
                        });
                    }
                    "String" => {
                        let t = cur.as_str().unwrap_or("").to_string();
                        if p.mode == "Label" {
                            ui.label(label);
                            ui.label(RichText::new(t).color(DIM));
                            return;
                        }
                        ui.label(label);
                        let id = ui.id().with((s.key, &p.name));
                        let mut e: String = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| t.clone());
                        let r = if p.mode == "MultiLine" { ui.add(egui::TextEdit::multiline(&mut e).desired_rows(2)) } else { ui.add(egui::TextEdit::singleline(&mut e).desired_width(150.0)) };
                        if r.has_focus() {
                            ui.data_mut(|d| d.insert_temp(id, e.clone()));
                        }
                        if r.lost_focus() {
                            ui.data_mut(|d| d.remove::<String>(id));
                            if e != t {
                                new = Some(json!(e));
                                done = true;
                            }
                        }
                        if matches!(p.mode.as_str(), "FilePath" | "DirectoryPath") && ui.button("…").on_hover_text("Auswählen").clicked() {
                            let d = crate::dlg::file();
                            if let Some(f) = if p.mode == "FilePath" { d.pick_file() } else { d.pick_folder() } {
                                new = Some(json!(f.to_string_lossy()));
                                done = true;
                            }
                        }
                    }
                    ty => {
                        let int = ty.starts_with("Integer");
                        let mut v = nums(&cur);
                        if v.is_empty() {
                            v = nums(&p.value);
                        }
                        ui.label(label);
                        if ty == "RGB" || ty == "RGBA" {
                            let mut c = [v.first().copied().unwrap_or(0.0) as f32, v.get(1).copied().unwrap_or(0.0) as f32, v.get(2).copied().unwrap_or(0.0) as f32];
                            // plugins work in the picture's own values, not in linear light
                            let mut b = c.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
                            if ui.color_edit_button_srgb(&mut b).changed() {
                                c = b.map(|x| x as f32 / 255.0);
                                for (a, x) in v.iter_mut().zip(c) {
                                    *a = x as f64;
                                }
                                new = Some(json!(v));
                            }
                        }
                        let n = v.len();
                        for k in 0..n {
                            let g = |l: &[f64], d: f64| l.get(k).or(l.first()).copied().unwrap_or(d);
                            let (lo, hi) = (g(&p.min, -1e300), g(&p.max, 1e300));
                            let (dl, dh) = (g(&p.dmin, lo).max(lo), g(&p.dmax, hi).min(hi));
                            let old = v[k];
                            let digits = if int { 0 } else { p.digits.clamp(1.0, 5.0) as usize };
                            let r = if n == 1 && dh - dl < 1e6 && dh > dl {
                                let clamp = if lo < dl || hi > dh { egui::SliderClamping::Edits } else { egui::SliderClamping::Always };
                                ui.spacing_mut().slider_width = 110.0;
                                ui.add(egui::Slider::new(&mut v[k], dl..=dh).clamping(clamp).max_decimals(digits).step_by(if int { 1.0 } else { 0.0 }))
                            } else {
                                let sp = if dh - dl < 1e6 { (dh - dl) / 300.0 } else { 0.01 };
                                ui.add(egui::DragValue::new(&mut v[k]).speed(sp.max(if int { 0.1 } else { 1e-4 })).max_decimals(digits))
                            };
                            v[k] = v[k].clamp(lo, hi);
                            if r.double_clicked() {
                                o.vals.remove(&p.name);
                            }
                            if v[k] != old {
                                new = Some(if int { json!(v.iter().map(|x| x.round() as i64).collect::<Vec<_>>()) } else { json!(v) });
                            }
                            done |= r.drag_stopped() || (r.changed() && !r.dragged());
                        }
                    }
                }
            })
            .response
        })
        .inner;
    if !p.hint.is_empty() {
        r.on_hover_text(&p.hint);
    }
    let changed = new.is_some();
    if let Some(v) = new {
        o.vals.insert(p.name.clone(), v);
    }
    if done {
        let v = o.vals.get(&p.name).cloned().unwrap_or(p.value.clone());
        ofx::edit(o, s, size, json!({ p.name.clone(): v }), "");
    }
    changed
}

impl App {
    /// once per picture: news of the plugins, answers to changed controls
    pub fn poll_plugins(&mut self, ctx: &egui::Context) {
        if !self.x.plugins_checked {
            self.x.plugins_checked = true;
            if !cfg!(test) {
                ofx::look_for_plugins(false);
            }
        }
        for n in ofx::take_news() {
            self.notify(n);
        }
        let e = ofx::take_edits();
        if !e.is_empty() {
            let mut hit = false;
            for t in self.project.timelines.iter_mut() {
                for c in t.video.iter_mut().flat_map(|t| t.clips.iter_mut()) {
                    let id = c.id;
                    let fxs = c.fx.iter_mut().enumerate();
                    let nodes = c.comp.nodes.iter_mut().filter_map(|n| Some((1000 + n.id as usize, n.fx.as_mut()?)));
                    for (i, f) in fxs.chain(nodes) {
                        if let Some(o) = &mut f.ofx {
                            let k = ofx::place_key(id, i, o);
                            if let Some((_, v)) = e.iter().rev().find(|x| x.0 == k) {
                                if o.vals != *v {
                                    o.vals = v.clone();
                                    hit = true;
                                }
                            }
                        }
                    }
                }
            }
            if hit {
                self.label("Plugin-Regler");
            }
            ctx.request_repaint();
        }
        if ofx::looking().is_some() || ofx::editing() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// part of the effects library
    pub fn plugin_library(&mut self, ui: &mut Ui, ok: &dyn Fn(&str) -> bool) {
        egui::CollapsingHeader::new("OpenFX-Plugins").default_open(true).show(ui, |ui| {
            if let Some(t) = ofx::looking() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(t).size(11.0));
                });
            } else if ui.small_button("↻ Neu suchen").on_hover_text("Installierte OpenFX-Plugins erneut suchen und befragen").clicked() {
                ofx::look_for_plugins(true);
            }
            let l = ofx::list();
            if l.is_empty() && ofx::looking().is_none() {
                ui.label(RichText::new(format!("Keine Plugins gefunden in {}", ofx::folders().iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "))).size(11.0).color(DIM));
            }
            for p in l.iter().filter(|p| ok(&p.label) || ok(&p.group)) {
                if !p.error.is_empty() {
                    ui.label(RichText::new(format!("✖ {}", p.label)).color(DIM)).on_hover_text(format!("Nicht nutzbar: {}", p.error));
                    continue;
                }
                let r = ui.add(egui::Label::new(format!("🔌 {}", p.label)).sense(Sense::click_and_drag()));
                if r.drag_started() {
                    egui::DragAndDrop::set_payload(ui.ctx(), DragItem::Plugin(Box::new(p.clone())));
                }
                if r.double_clicked() {
                    let ids = self.target_clips();
                    if ids.is_empty() {
                        self.notify("Bitte einen Clip auswählen");
                    }
                    self.add_plugin(&ids, p);
                }
                r.on_hover_text(format!("{} {}\nAuf einen Clip ziehen oder doppelklicken", p.group, if p.cuda { "· rechnet auf der Grafikkarte" } else { "" }));
            }
        });
    }
    pub fn add_plugin(&mut self, ids: &[Id], p: &ofx::PluginInfo) {
        let mut n = 0;
        for id in ids {
            if let Some(c) = self.tlm().clip_mut(*id) {
                c.fx.push(Fx::plugin(p));
                n += 1;
            }
        }
        if n > 0 {
            self.sel = ids.iter().copied().collect();
            self.inspector_tab = 2;
            self.show_inspector = true;
            self.label("Plugin hinzufügen");
        }
    }
    /// small notice in the picture while a plugin needs its time
    pub fn plugin_badge(&self, ui: &Ui, r: egui::Rect) {
        let ph = self.tl().playhead;
        let mut worst: Option<(f32, String)> = None;
        for c in self.tl().video.iter().flat_map(|t| t.clips.iter()).filter(|c| c.start <= ph && c.end() > ph) {
            for (i, f) in c.fx.iter().enumerate().filter(|f| f.1.enabled) {
                if let Some(o) = &f.ofx {
                    if let State::Busy(t) = ofx::state(ofx::place_key(c.id, i, o)) {
                        if t > 0.35 && worst.as_ref().is_none_or(|w| t > w.0) {
                            worst = Some((t, o.label.clone()));
                        }
                    }
                }
            }
        }
        if let Some((t, l)) = worst {
            let b = egui::Rect::from_min_size(r.left_top() + egui::vec2(10.0, 10.0), egui::vec2(250.0, 28.0));
            let p = ui.painter_at(r);
            p.rect_filled(b, 5.0, Color32::from_black_alpha(190));
            let c = b.left_center() + egui::vec2(16.0, 0.0);
            for k in 0..8 {
                let a = ui.input(|i| i.time) as f32 * 5.0 + k as f32 * std::f32::consts::TAU / 8.0;
                p.circle_filled(c + egui::vec2(a.cos(), a.sin()) * 7.0, 1.6, Color32::from_white_alpha(40 + k * 25));
            }
            p.text(b.left_center() + egui::vec2(32.0, 0.0), egui::Align2::LEFT_CENTER, format!("{l} rechnet … {t:.0} s"), egui::FontId::proportional(12.5), Color32::WHITE);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
        }
    }
}
