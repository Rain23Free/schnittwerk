//! Colour page, second part: what a grade applies to (clip, group, timeline), animated grades,
//! groups, hue curves, zones, colour space, drawn masks and the picker in the viewer.
use crate::actions::Action;
use crate::app::*;
use crate::color::hsl_to_rgb;
use crate::model::*;
use crate::render::{RenderOpts, Renderer, ViewerSources};
use crate::widgets::*;
use egui::{pos2, vec2, Color32, Rect, RichText, Sense, Stroke, Ui};

/// what the colour page edits
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GradeTarget {
    #[default]
    Clip,
    GroupPre,
    GroupPost,
    Timeline,
}
impl GradeTarget {
    pub const ALL: [GradeTarget; 4] = [GradeTarget::Clip, GradeTarget::GroupPre, GradeTarget::GroupPost, GradeTarget::Timeline];
    pub fn name(self) -> &'static str {
        match self {
            GradeTarget::Clip => "Clip",
            GradeTarget::GroupPre => "Gruppe (vor dem Clip)",
            GradeTarget::GroupPost => "Gruppe (nach dem Clip)",
            GradeTarget::Timeline => "Ganze Timeline",
        }
    }
}

/// what a click into the viewer picks up
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Pick {
    #[default]
    None,
    Qualifier,
    HueCurve,
    /// clicks for a mask
    Ai,
}

/// carries everything that cannot be animated from `new` to a key's node, if it was changed against `old`
fn copy_static(old: &GradeNode, new: &GradeNode, k: &mut GradeNode) {
    macro_rules! c { ($($($f:ident).+),*) => { $( if old.$($f).+ != new.$($f).+ { k.$($f).+ = new.$($f).+.clone(); } )* } }
    c!(label, enabled, lut, mixer_enabled, window.enabled, window.shape, window.invert, window.track, qualifier.enabled, qualifier.invert, qualifier.show_matte, x.mix, x.cst, x.ai);
    if old.window.poly.len() != new.window.poly.len() {
        k.window.poly = new.window.poly.clone();
    }
    for i in 0..6 {
        if old.x.hc[i].len() != new.x.hc[i].len() {
            k.x.hc[i] = new.x.hc[i].clone();
        }
    }
    for (o, n, k) in [(&old.curve_y, &new.curve_y, &mut k.curve_y), (&old.curve_r, &new.curve_r, &mut k.curve_r), (&old.curve_g, &new.curve_g, &mut k.curve_g), (&old.curve_b, &new.curve_b, &mut k.curve_b)] {
        if o.len() != n.len() {
            *k = n.clone();
        }
    }
}

/// writes an edited grade back into the keys of an animated clip
pub fn store_grade_keys(keys: &mut Vec<GradeKey>, old: &Grade, new: &Grade, rel: i64) {
    if old == new {
        return;
    }
    let bare = |n: &GradeNode| {
        let mut n = n.clone();
        n.label.clear();
        n
    };
    if old.nodes.len() != new.nodes.len() {
        // nodes added or removed: the same change in every key
        let (a, b): (Vec<_>, Vec<_>) = (old.nodes.iter().map(bare).collect(), new.nodes.iter().map(bare).collect());
        let m = a.len().min(b.len());
        let pre = (0..m).take_while(|i| a[*i] == b[*i]).count();
        let post = (0..m - pre).take_while(|i| a[a.len() - 1 - i] == b[b.len() - 1 - i]).count();
        for k in keys.iter_mut() {
            if k.grade.nodes.len() == old.nodes.len() {
                let end = k.grade.nodes.len() - post;
                k.grade.nodes.splice(pre..end, new.nodes[pre..new.nodes.len() - post].iter().cloned());
                for (x, y) in k.grade.nodes.iter_mut().zip(&new.nodes) {
                    x.label = y.label.clone();
                }
            }
        }
        return;
    }
    for k in keys.iter_mut() {
        for (i, n) in new.nodes.iter().enumerate() {
            if let Some(x) = k.grade.nodes.get_mut(i) {
                copy_static(&old.nodes[i], n, x);
            }
        }
        k.grade.bypass = new.bypass;
    }
    match keys.iter_mut().find(|k| k.frame == rel) {
        Some(k) => k.grade = new.clone(),
        None => {
            // only a new key if a value that can be animated was changed
            let mut o = old.clone();
            for (x, (a, b)) in o.nodes.iter_mut().zip(old.nodes.iter().zip(&new.nodes)) {
                copy_static(a, b, x);
            }
            o.bypass = new.bypass;
            if o != *new {
                keys.push(GradeKey { frame: rel, grade: new.clone() });
                keys.sort_by_key(|k| k.frame);
            }
        }
    }
}

impl App {
    // ------------------------------------------------------------ animated grades
    /// Start of the frame: `clip.grade` of animated clips becomes the state at the playhead, so that every
    /// tool can edit it like a normal grade.
    pub fn grade_keys_begin(&mut self) {
        self.color.snaps.clear();
        let ph = self.tl().playhead;
        let mut snaps = vec![];
        if let Some(tl) = self.project.timeline_mut() {
            for c in tl.video.iter_mut().flat_map(|t| t.clips.iter_mut()).filter(|c| !c.ext.grade_keys.is_empty()) {
                let rel = (ph - c.start).clamp(0, (c.duration - 1).max(0));
                let g = c.grade_at(c.start + rel);
                c.grade = g.clone();
                snaps.push((c.id, g, rel));
            }
        }
        self.color.snaps = snaps;
    }
    /// End of the frame: changes go into the keyframes.
    pub fn grade_keys_end(&mut self) {
        for (id, old, rel) in std::mem::take(&mut self.color.snaps) {
            let Some(c) = self.project.timelines.iter_mut().find_map(|t| t.clip_mut(id)) else { continue };
            if c.ext.grade_keys.is_empty() {
                continue;
            }
            let new = c.grade.clone();
            store_grade_keys(&mut c.ext.grade_keys, &old, &new, rel);
            // a fixed state, so that moving the playhead is not a change of the project
            c.grade = c.ext.grade_keys[0].grade.clone();
        }
    }
    pub fn grade_key_toggle(&mut self) {
        let ph = self.tl().playhead;
        let Some(cid) = self.color_clip() else {
            self.notify("Kein Clip am Playhead");
            return;
        };
        let mut msg = "";
        if let Some(c) = self.tlm().clip_mut(cid) {
            let rel = (ph - c.start).clamp(0, (c.duration - 1).max(0));
            if let Some(i) = c.ext.grade_keys.iter().position(|k| k.frame == rel) {
                let last = c.ext.grade_keys.remove(i);
                if c.ext.grade_keys.is_empty() {
                    c.grade = last.grade;
                }
                msg = "Farb-Keyframe entfernt";
            } else {
                let g = c.grade.clone();
                c.ext.grade_keys.push(GradeKey { frame: rel, grade: g });
                c.ext.grade_keys.sort_by_key(|k| k.frame);
                msg = "Farb-Keyframe gesetzt – an einer anderen Stelle ändern, und die Farbe wandert dazwischen";
            }
        }
        // the clip may just have become animated: compare against the current state from now on
        self.label("Farb-Keyframe");
        self.notify(msg);
    }
    pub fn grade_key_jump(&mut self, forward: bool) {
        let ph = self.tl().playhead;
        let Some(c) = self.color_clip().and_then(|id| self.tl().clip(id)) else {
            self.notify("Kein Clip am Playhead");
            return;
        };
        let mut f: Vec<i64> = c.ext.grade_keys.iter().map(|k| k.frame + c.start).filter(|f| if forward { *f > ph } else { *f < ph }).collect();
        f.sort();
        match if forward { f.first() } else { f.last() } {
            Some(x) => self.seek(*x),
            None => self.notify(if forward { "Kein weiterer Farb-Keyframe in diesem Clip" } else { "Kein früherer Farb-Keyframe in diesem Clip" }),
        }
    }
    pub fn grade_keys_clear(&mut self) {
        let Some(cid) = self.color_clip() else {
            self.notify("Kein Clip am Playhead");
            return;
        };
        let mut n = 0;
        if let Some(c) = self.tlm().clip_mut(cid) {
            n = c.ext.grade_keys.len();
            c.ext.grade_keys.clear();
        }
        self.label("Farb-Keyframes löschen");
        self.notify(if n > 0 { format!("{n} Farb-Keyframe(s) gelöscht – der Stand am Playhead bleibt") } else { "Der Clip hat keine Farb-Keyframes".into() });
    }

    // ------------------------------------------------------------ target
    /// the grade the colour page shows (clip, group or timeline)
    pub fn grade_ref(&self) -> Option<&Grade> {
        match self.color.target {
            GradeTarget::Timeline => Some(&self.tl().ext.grade),
            GradeTarget::Clip => self.color_clip().and_then(|id| self.tl().clip(id)).map(|c| &c.grade),
            t => {
                let g = self.color_clip().and_then(|id| self.tl().clip(id)).and_then(|c| c.ext.group)?;
                let g = self.project.ext.groups.iter().find(|x| x.id == g)?;
                Some(if t == GradeTarget::GroupPre { &g.pre } else { &g.post })
            }
        }
    }
    pub fn grade_mut(&mut self) -> Option<&mut Grade> {
        match self.color.target {
            GradeTarget::Timeline => Some(&mut self.tlm().ext.grade),
            GradeTarget::Clip => {
                let id = self.color_clip()?;
                self.tlm().clip_mut(id).map(|c| &mut c.grade)
            }
            t => {
                let id = self.color_clip()?;
                let g = self.tl().clip(id)?.ext.group?;
                let g = self.project.ext.groups.iter_mut().find(|x| x.id == g)?;
                Some(if t == GradeTarget::GroupPre { &mut g.pre } else { &mut g.post })
            }
        }
    }
    /// why there is nothing to edit right now
    pub fn grade_missing(&self) -> &'static str {
        match self.color.target {
            GradeTarget::Timeline => "Keine Timeline geöffnet",
            GradeTarget::Clip => "Kein Clip am Playhead",
            _ if self.color_clip().is_none() => "Kein Clip am Playhead",
            _ => "Der Clip gehört zu keiner Gruppe – oben unter „Gruppe“ eine anlegen",
        }
    }

    /// row above the node graph: target, group, keyframes
    pub fn grade_target_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Bearbeiten:").size(11.0).color(TXT_DIM));
            let cur = self.color.target;
            egui::ComboBox::from_id_salt("gradetarget").selected_text(cur.name()).width(150.0).show_ui(ui, |ui| {
                for t in GradeTarget::ALL {
                    if ui.selectable_label(cur == t, t.name()).clicked() {
                        self.set_grade_target(t);
                    }
                }
            });
            self.group_menu(ui);
        });
        if self.color.target != GradeTarget::Clip {
            return;
        }
        let ph = self.tl().playhead;
        let Some((frames, rel)) = self.color_clip().and_then(|id| self.tl().clip(id)).map(|c| (c.ext.grade_keys.iter().map(|k| k.frame).collect::<Vec<_>>(), ph - c.start)) else { return };
        ui.horizontal(|ui| {
            let here = frames.contains(&rel);
            let any = !frames.is_empty();
            let txt = RichText::new(if here { "◆ Keyframe" } else { "◇ Keyframe" }).color(if any { ACCENT } else { TXT });
            if ui.button(txt).on_hover_text(if here { "Farb-Keyframe am Playhead entfernen" } else { "Farb-Keyframe setzen: Danach wird jede Änderung am Playhead aufgezeichnet" }).clicked() {
                self.queue.push(Action::GradeKeyToggle);
            }
            if any {
                if ui.button("◂").on_hover_text("Voriger Farb-Keyframe").clicked() {
                    self.queue.push(Action::GradeKeyPrev);
                }
                if ui.button("▸").on_hover_text("Nächster Farb-Keyframe").clicked() {
                    self.queue.push(Action::GradeKeyNext);
                }
                if ui.button("🗑 ◆").on_hover_text("Alle Farb-Keyframes des Clips löschen").clicked() {
                    self.queue.push(Action::GradeKeysClear);
                }
                ui.label(RichText::new(format!("{} Keyframe(s)", frames.len())).size(11.0).color(TXT_DIM));
            }
        });
    }
    pub fn set_grade_target(&mut self, t: GradeTarget) {
        self.color.target = t;
        self.color.node = 0;
        if self.grade_ref().is_none() {
            self.notify(self.grade_missing());
        } else {
            self.notify(format!("Farbe bearbeiten: {}", t.name()));
        }
    }

    // ------------------------------------------------------------ groups
    fn group_menu(&mut self, ui: &mut Ui) {
        let cur = self.color_clip().and_then(|id| self.tl().clip(id)).and_then(|c| c.ext.group);
        let groups: Vec<(Id, String)> = self.project.ext.groups.iter().map(|g| (g.id, g.name.clone())).collect();
        let name = cur.and_then(|c| groups.iter().find(|g| g.0 == c)).map(|g| g.1.clone()).unwrap_or_else(|| "keine".into());
        ui.menu_button(format!("Gruppe: {name}"), |ui| {
            self.mi(ui, Action::GroupNew);
            for (id, n) in &groups {
                if ui.selectable_label(cur == Some(*id), format!("Zu „{n}“ hinzufügen")).clicked() {
                    self.group_assign(Some(*id));
                    ui.close();
                }
            }
            if let Some(id) = cur {
                ui.separator();
                self.mi(ui, Action::GroupLeave);
                if ui.button("Alle Clips der Gruppe auswählen").clicked() {
                    let ids: Vec<Id> = self.tl().all_clips().filter(|c| c.ext.group == Some(id)).map(|c| c.id).collect();
                    self.notify(format!("{} Clip(s) der Gruppe ausgewählt", ids.len()));
                    self.sel = ids.into_iter().collect();
                    ui.close();
                }
                if ui.button("Gruppe umbenennen …").clicked() {
                    self.dialog = Some(Dialog::Rename { what: RenameTarget::GradeGroup(id), text: name.clone() });
                    ui.close();
                }
                if ui.button("Gruppe auflösen").clicked() {
                    self.project.ext.groups.retain(|g| g.id != id);
                    for c in self.project.timelines.iter_mut().flat_map(|t| t.video.iter_mut()).flat_map(|t| t.clips.iter_mut()) {
                        if c.ext.group == Some(id) {
                            c.ext.group = None;
                        }
                    }
                    self.color.target = GradeTarget::Clip;
                    self.label("Farbgruppe auflösen");
                    self.notify(format!("Gruppe „{name}“ aufgelöst"));
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("Clips einer Gruppe teilen sich Korrekturen vor und nach ihrer eigenen Farbe");
    }
    fn group_clips(&self) -> Vec<Id> {
        let tl = self.tl();
        let v: Vec<Id> = tl.video.iter().flat_map(|t| &t.clips).filter(|c| self.sel.contains(&c.id)).map(|c| c.id).collect();
        if v.is_empty() {
            self.color_clip().into_iter().collect()
        } else {
            v
        }
    }
    pub fn group_new(&mut self) {
        let ids = self.group_clips();
        if ids.is_empty() {
            self.notify("Bitte zuerst Videoclips auswählen");
            return;
        }
        let id = self.project.id();
        let name = format!("Gruppe {}", self.project.ext.groups.len() + 1);
        self.project.ext.groups.push(GradeGroup { id, name: name.clone(), pre: Grade::default(), post: Grade::default() });
        for c in &ids {
            if let Some(c) = self.tlm().clip_mut(*c) {
                c.ext.group = Some(id);
            }
        }
        self.label("Farbgruppe anlegen");
        self.notify(format!("„{name}“ mit {} Clip(s) angelegt – oben „Gruppe (nach dem Clip)“ wählen, um alle gemeinsam zu ändern", ids.len()));
    }
    pub fn group_assign(&mut self, g: Option<Id>) {
        let ids = self.group_clips();
        for c in &ids {
            if let Some(c) = self.tlm().clip_mut(*c) {
                c.ext.group = g;
            }
        }
        if g.is_none() {
            self.color.target = GradeTarget::Clip;
        }
        self.label("Farbgruppe");
        self.notify(match (ids.is_empty(), g) {
            (true, _) => "Bitte zuerst Videoclips auswählen".to_string(),
            (_, Some(_)) => format!("{} Clip(s) zur Gruppe hinzugefügt", ids.len()),
            _ => format!("{} Clip(s) aus der Gruppe genommen", ids.len()),
        });
    }

    // ------------------------------------------------------------ palettes
    pub fn hue_palette(&mut self, ui: &mut Ui, node: &mut GradeNode, id: &str) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for (i, n) in NodeExt::HC.iter().enumerate() {
                let t = if node.x.hc[i].is_empty() { RichText::new(*n) } else { RichText::new(format!("● {n}")).color(ACCENT) };
                if ui.selectable_label(self.color.hue_curve == i, t).clicked() {
                    self.color.hue_curve = i;
                }
            }
        });
        let i = self.color.hue_curve;
        ui.horizontal(|ui| {
            let on = self.color.pick == Pick::HueCurve;
            if ui.selectable_label(on, "🖉 Farbe im Viewer anklicken").on_hover_text("Setzt drei Punkte um die angeklickte Farbe – den mittleren dann hoch oder runter ziehen").clicked() {
                self.color.pick = if on { Pick::None } else { Pick::HueCurve };
            }
            if ui.button("Kurve zurücksetzen").clicked() {
                node.x.hc[i].clear();
                changed = true;
            }
            ui.label(RichText::new("Klick: Punkt setzen · Ziehen: verschieben · Rechtsklick: löschen").size(11.0).color(TXT_DIM));
        });
        let s = (ui.available_height() - 10.0).clamp(130.0, 230.0);
        let w = (ui.available_width() - 10.0).clamp(280.0, 620.0);
        changed |= hue_curve(ui, &format!("hc{id}{i}"), &mut node.x.hc[i], i, vec2(w, s));
        changed
    }

    pub fn sample_node_input(&mut self, u: f32, v: f32) -> Option<[f32; 3]> {
        let ni = self.color.node;
        let s = &self.project.settings;
        let (w, h) = (640usize, ((640.0 * s.height as f32 / s.width.max(1) as f32) as usize).max(2));
        let mut proj = self.project.clone();
        // everything behind the current node is left out
        match self.color.target {
            GradeTarget::Clip => {
                let cid = self.color_clip()?;
                let tid = proj.current_timeline;
                let gid = proj.timelines.iter().find(|t| t.id == tid)?.clip(cid)?.ext.group;
                if let Some(c) = proj.timeline_mut().and_then(|t| t.clip_mut(cid)) {
                    c.grade.nodes.truncate(ni);
                    c.ext.grade_keys.clear();
                }
                if let Some(g) = proj.ext.groups.iter_mut().find(|g| Some(g.id) == gid) {
                    g.post.nodes.clear();
                }
                proj.timeline_mut()?.ext.grade.nodes.clear();
            }
            GradeTarget::Timeline => proj.timeline_mut()?.ext.grade.nodes.truncate(ni),
            t => {
                let cid = self.color_clip()?;
                let gid = self.tl().clip(cid)?.ext.group?;
                let g = proj.ext.groups.iter_mut().find(|g| g.id == gid)?;
                if t == GradeTarget::GroupPre {
                    g.pre.nodes.truncate(ni);
                    g.post.nodes.clear();
                    let c = proj.timeline_mut()?.clip_mut(cid)?;
                    c.grade.nodes.clear();
                    c.ext.grade_keys.clear();
                } else {
                    g.post.nodes.truncate(ni);
                }
                proj.timeline_mut()?.ext.grade.nodes.clear();
            }
        }
        let tl = proj.timeline()?.clone();
        let mut src = ViewerSources { svc: &self.frames, max_w: w, max_h: h, owner_salt: 0, all_ready: true, use_proxy: self.prefs.use_proxies };
        let img = Renderer::new(&proj, w, h, RenderOpts::default()).render(&tl, tl.playhead, &mut src);
        let (cx, cy) = ((u * w as f32) as i32, (v * h as f32) as i32);
        let mut sum = [0f32; 4];
        for y in (cy - 2).max(0)..(cy + 3).min(h as i32) {
            for x in (cx - 2).max(0)..(cx + 3).min(w as i32) {
                let p = img.px[y as usize * w + x as usize];
                for k in 0..3 {
                    sum[k] += p[k];
                }
                sum[3] += 1.0;
            }
        }
        (sum[3] > 0.0).then(|| [sum[0] / sum[3], sum[1] / sum[3], sum[2] / sum[3]])
    }

    /// click into the viewer while the picker is on
    pub fn pick_overlay(&mut self, ui: &mut Ui, r: Rect) {
        let resp = ui.interact(r, ui.id().with("gradepick"), Sense::click()).on_hover_cursor(egui::CursorIcon::Crosshair);
        ui.painter_at(r).text(r.center_top() + vec2(0.0, 8.0), egui::Align2::CENTER_TOP, "Farbe anklicken · Esc bricht ab", egui::FontId::proportional(13.0), Color32::WHITE);
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.color.pick = Pick::None;
            return;
        }
        let Some(pp) = resp.interact_pointer_pos().filter(|_| resp.clicked()) else { return };
        let Some(c) = self.sample_node_input((pp.x - r.left()) / r.width(), (pp.y - r.top()) / r.height()) else {
            self.notify(self.grade_missing());
            return;
        };
        self.apply_pick(c);
    }
    pub fn apply_pick(&mut self, c: [f32; 3]) {
        let (hue, sat, lum) = crate::color::rgb_to_hsl(c);
        let (what, hc, ni) = (self.color.pick, self.color.hue_curve, self.color.node);
        self.color.pick = Pick::None;
        let Some(n) = self.grade_mut().and_then(|g| g.nodes.get_mut(ni)) else {
            self.notify(self.grade_missing());
            return;
        };
        match what {
            Pick::Qualifier => {
                let q = &mut n.qualifier;
                q.enabled = true;
                q.hue_center = hue;
                q.hue_width = if sat < 0.08 { 360.0 } else { 40.0 };
                q.sat_low = (sat - 0.25).max(0.0);
                q.sat_high = (sat + 0.25).min(1.0);
                q.lum_low = (lum - 0.25).max(0.0);
                q.lum_high = (lum + 0.25).min(1.0);
            }
            _ => {
                let x = match hc {
                    0..=2 => hue / 360.0,
                    3 => lum,
                    _ => sat,
                };
                let p = &mut n.x.hc[hc];
                let d = 0.07;
                p.retain(|q| {
                    let e = (q[0] - x).abs();
                    e.min(if hc < 3 { 1.0 - e } else { e }) > d + 0.01
                });
                for o in [-d, 0.0, d] {
                    let mut v = x + o;
                    if hc < 3 {
                        v = v.rem_euclid(1.0);
                    } else if !(0.0..=1.0).contains(&v) {
                        continue;
                    }
                    p.push([v, 0.5]);
                }
                p.sort_by(|a, b| a[0].total_cmp(&b[0]));
            }
        }
        self.label("Farbe aufnehmen");
        self.notify(format!("Farbe aufgenommen: Farbton {hue:.0}°, Sättigung {:.0} %, Helligkeit {:.0} %", sat * 100.0, lum * 100.0));
    }

    /// drawn mask: points can be moved, added and deleted in the viewer
    pub fn polygon_overlay(&mut self, ui: &mut Ui, r: Rect, ni: usize, win: &PowerWindow) {
        let p = ui.painter_at(r);
        let (s, co) = win.angle.to_radians().sin_cos();
        let to_s = |q: [f32; 2]| {
            let (x, y) = (q[0] * r.width(), q[1] * r.height());
            pos2(r.left() + win.cx * r.width() + x * co - y * s, r.top() + win.cy * r.height() + x * s + y * co)
        };
        let from_s = |q: egui::Pos2| {
            let (x, y) = (q.x - r.left() - win.cx * r.width(), q.y - r.top() - win.cy * r.height());
            [(x * co + y * s) / r.width(), (-x * s + y * co) / r.height()]
        };
        let pts: Vec<egui::Pos2> = win.poly.iter().map(|q| to_s(*q)).collect();
        let n = pts.len();
        if n >= 2 {
            p.add(egui::Shape::closed_line(pts.clone(), Stroke::new(1.0, Color32::from_rgb(230, 230, 230))));
        }
        let mut op: Option<Box<dyn FnOnce(&mut Vec<[f32; 2]>)>> = None;
        // small diamonds in the middle of every side add a point
        for i in 0..n {
            let m = pts[i] + (pts[(i + 1) % n] - pts[i]) * 0.5;
            let resp = ui.interact(Rect::from_center_size(m, vec2(12.0, 12.0)), ui.id().with(("polymid", i)), Sense::click());
            p.circle_stroke(m, 3.0, Stroke::new(1.0, if resp.hovered() { ACCENT } else { Color32::from_white_alpha(120) }));
            if resp.clicked() {
                let q = from_s(m);
                op = Some(Box::new(move |v| v.insert(i + 1, q)));
            }
            resp.on_hover_text("Klick: Punkt einfügen");
        }
        for (i, q) in pts.iter().enumerate() {
            let resp = ui.interact(Rect::from_center_size(*q, vec2(14.0, 14.0)), ui.id().with(("polypt", i)), Sense::click_and_drag());
            p.circle_filled(*q, 4.5, if resp.hovered() || resp.dragged() { ACCENT } else { Color32::WHITE });
            if resp.dragged() {
                let v = from_s(*q + resp.drag_delta());
                op = Some(Box::new(move |l| l[i] = v));
            }
            if resp.secondary_clicked() {
                if n > 3 {
                    op = Some(Box::new(move |l| {
                        l.remove(i);
                    }));
                } else {
                    self.notify("Eine gezeichnete Maske braucht mindestens drei Punkte");
                }
            }
            resp.on_hover_text("Ziehen: verschieben · Rechtsklick: Punkt löschen");
        }
        if let Some(op) = op {
            if let Some(n) = self.grade_mut().and_then(|g| g.nodes.get_mut(ni)) {
                op(&mut n.window.poly);
            }
            self.label("Maske zeichnen");
        }
    }

    pub fn export_cube(&mut self) {
        let Some(g) = self.grade_ref().cloned() else {
            self.notify(self.grade_missing());
            return;
        };
        let spatial = g.nodes.iter().any(|n| n.enabled && (n.window.enabled || n.blur > 0.0 || n.sharpen > 0.0 || n.noise_reduction > 0.0 || n.midtone_detail != 0.0));
        let Some(p) = crate::dlg::file().add_filter("3D-LUT", &["cube"]).set_file_name("Mein Look.cube").save_file() else {
            self.notify("Export abgebrochen");
            return;
        };
        let title = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        match std::fs::write(&p, crate::color::grade_to_cube(&g, &title, 33)) {
            Ok(_) => self.notify(format!("LUT gespeichert: {}{}", p.display(), if spatial { " – Masken, Schärfe und Rauschminderung passen nicht in eine LUT und fehlen darin" } else { "" })),
            Err(e) => self.notify(format!("LUT konnte nicht gespeichert werden: {e}")),
        }
    }
}

/// zones, log wheels, colour space
pub fn zones_palette(ui: &mut Ui, node: &mut GradeNode) -> bool {
    let mut ch = false;
    ui.label(RichText::new("Belichtung und Sättigung getrennt nach Helligkeit – die Übergänge sind weich.").size(11.0).color(TXT_DIM));
    egui::Grid::new("zones").num_columns(7).spacing([14.0, 4.0]).show(ui, |ui| {
        ui.label("");
        for (i, n) in NodeExt::ZONES.iter().enumerate() {
            let g = (30 + i * 40) as u8;
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, Color32::from_gray(g));
                ui.label(*n);
            });
        }
        ui.end_row();
        for (k, (n, a, b, unit)) in [("Belichtung", -3.0, 3.0, " Blenden"), ("Sättigung", 0.0, 2.0, "")].iter().enumerate() {
            ui.label(*n);
            for z in node.x.zones.iter_mut() {
                ui.vertical(|ui| {
                    ch |= ui.add(egui::Slider::new(&mut z[k], *a..=*b).vertical().show_value(false)).changed();
                    ch |= ui.add(egui::DragValue::new(&mut z[k]).speed(0.01).range(*a..=*b).max_decimals(2).suffix(*unit)).changed();
                });
            }
            ui.end_row();
        }
    });
    if ui.button("Zonen zurücksetzen").clicked() {
        node.x.zones = [[0.0, 1.0]; 6];
        ch = true;
    }
    ch
}

pub fn log_palette(ui: &mut Ui, node: &mut GradeNode, size: f32) -> bool {
    let mut ch = false;
    ui.horizontal(|ui| {
        let [a, b, c] = &mut node.x.log;
        ch |= color_wheel(ui, "log0", "Schatten", a, 0.0, 0.25, (-0.5, 0.5), size);
        ch |= color_wheel(ui, "log1", "Mitten", b, 0.0, 0.25, (-0.5, 0.5), size);
        ch |= color_wheel(ui, "log2", "Lichter", c, 0.0, 0.25, (-0.5, 0.5), size);
        ch |= color_wheel(ui, "log3", "Offset", &mut node.offset, 0.0, 0.25, (-0.5, 0.5), size);
    });
    ui.horizontal(|ui| {
        ch |= param(ui, "Grenze Schatten", &mut node.x.log_low, 0.05..=0.6, 0.333);
        ch |= param(ui, "Grenze Lichter", &mut node.x.log_high, 0.4..=0.95, 0.55);
        if ui.button("Log-Räder zurücksetzen").clicked() {
            let d = NodeExt::default();
            node.x.log = d.log;
            node.x.log_low = d.log_low;
            node.x.log_high = d.log_high;
            ch = true;
        }
    });
    ch
}

pub fn cst_palette(ui: &mut Ui, node: &mut GradeNode) -> bool {
    use crate::colorspace::{CURVES, GAMUTS};
    let mut ch = false;
    let c = &mut node.x.cst;
    ch |= ui.checkbox(&mut c.enabled, "Farbraum in diesem Node umrechnen").changed();
    ui.add_enabled_ui(c.enabled, |ui| {
        egui::Grid::new("cst").num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("");
            ui.label("Farbraum");
            ui.label("Kurve");
            ui.end_row();
            for (n, g, k) in [("Von", &mut c.gamut_in, &mut c.curve_in), ("Nach", &mut c.gamut_out, &mut c.curve_out)] {
                ui.label(n);
                egui::ComboBox::from_id_salt(("cstg", n)).width(190.0).selected_text(GAMUTS.get(*g as usize).map(|x| x.0).unwrap_or("?")).show_ui(ui, |ui| {
                    for (i, x) in GAMUTS.iter().enumerate() {
                        ch |= ui.selectable_value(g, i as u8, x.0).changed();
                    }
                });
                egui::ComboBox::from_id_salt(("cstk", n)).width(170.0).selected_text(CURVES.get(*k as usize).copied().unwrap_or("?")).show_ui(ui, |ui| {
                    for (i, x) in CURVES.iter().enumerate() {
                        ch |= ui.selectable_value(k, i as u8, *x).changed();
                    }
                });
                ui.end_row();
            }
        });
        ch |= ui.checkbox(&mut c.tonemap, "Helle Stellen weich in den Zielbereich holen").changed();
        ui.horizontal_wrapped(|ui| {
            ui.label("Schnellwahl:");
            for (name, gi, ci) in crate::colorspace::INPUTS.iter().skip(1) {
                if ui.small_button(*name).on_hover_text("nach Rec.709").clicked() {
                    *c = Cst { enabled: true, gamut_in: *gi, curve_in: *ci, gamut_out: 0, curve_out: 0, tonemap: true };
                    ch = true;
                }
            }
        });
    });
    section(ui, "Weich begrenzen");
    ui.horizontal(|ui| {
        ch |= param(ui, "Lichter", &mut node.x.clip_high, 0.0..=1.0, 0.0);
        ch |= param(ui, "Schatten", &mut node.x.clip_low, 0.0..=1.0, 0.0);
    });
    ch
}

fn hue_curve(ui: &mut Ui, id: &str, pts: &mut Vec<[f32; 2]>, kind: usize, size: egui::Vec2) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, Color32::from_rgb(22, 22, 25));
    // what the horizontal axis means
    let n = 72;
    for i in 0..n {
        let x = (i as f32 + 0.5) / n as f32;
        let c = match kind {
            0..=2 => hsl_to_rgb(x * 360.0, 0.75, 0.5),
            4 | 5 => hsl_to_rgb(210.0, x, 0.5),
            _ => [x; 3],
        };
        let c = Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
        let r = Rect::from_min_size(pos2(rect.left() + rect.width() * i as f32 / n as f32, rect.top()), vec2(rect.width() / n as f32 + 1.0, rect.height()));
        p.rect_filled(r, 0.0, c.gamma_multiply(0.22));
        p.rect_filled(Rect::from_min_max(pos2(r.left(), rect.bottom() - 8.0), r.max), 0.0, c);
    }
    let mid = rect.center().y;
    p.line_segment([pos2(rect.left(), mid), pos2(rect.right(), mid)], Stroke::new(1.0, Color32::from_gray(90)));
    let to_s = |q: [f32; 2]| pos2(rect.left() + q[0] * rect.width(), rect.bottom() - q[1] * rect.height());
    let from_s = |s: egui::Pos2| [((s.x - rect.left()) / rect.width()).clamp(0.0, 1.0), ((rect.bottom() - s.y) / rect.height()).clamp(0.0, 1.0)];
    let tbl = crate::color::hue_table(pts, kind < 3);
    let line: Vec<_> = (0..=160)
        .map(|i| {
            let x = i as f32 / 160.0;
            to_s([x, tbl.as_ref().map(|t| t[((x * (t.len() - 1) as f32) as usize).min(t.len() - 1)]).unwrap_or(0.5)])
        })
        .collect();
    p.add(egui::Shape::line(line, Stroke::new(1.8, Color32::WHITE)));
    let mut ch = false;
    let mem = egui::Id::new(("hcdrag", id));
    let mut drag: Option<usize> = ui.ctx().memory(|m| m.data.get_temp(mem)).flatten();
    let hit = |pts: &Vec<[f32; 2]>, s: egui::Pos2| pts.iter().position(|q| to_s(*q).distance(s) < 9.0);
    let add = |pts: &mut Vec<[f32; 2]>, s: egui::Pos2| {
        let q = from_s(s);
        let i = pts.iter().position(|x| x[0] > q[0]).unwrap_or(pts.len());
        pts.insert(i, q);
        i
    };
    if resp.drag_started() {
        if let Some(s) = ui.input(|i| i.pointer.press_origin()) {
            drag = hit(pts, s).or_else(|| {
                ch = true;
                Some(add(pts, s))
            });
        }
    }
    if resp.dragged() {
        if let (Some(i), Some(s)) = (drag.filter(|i| *i < pts.len()), resp.interact_pointer_pos()) {
            let mut q = from_s(s);
            let lo = if i > 0 { pts[i - 1][0] + 0.005 } else { 0.0 };
            let hi = if i + 1 < pts.len() { pts[i + 1][0] - 0.005 } else { 1.0 };
            q[0] = q[0].max(lo).min(hi);
            pts[i] = q;
            ch = true;
        }
    }
    if resp.drag_stopped() {
        drag = None;
    }
    if resp.clicked() {
        if let Some(s) = resp.interact_pointer_pos().filter(|s| hit(pts, *s).is_none()) {
            add(pts, s);
            ch = true;
        }
    }
    if resp.secondary_clicked() {
        if let Some(i) = resp.interact_pointer_pos().and_then(|s| hit(pts, s)) {
            pts.remove(i);
            ch = true;
        }
    }
    ui.ctx().memory_mut(|m| m.data.insert_temp(mem, drag));
    for q in pts.iter() {
        p.circle_filled(to_s(*q), 4.0, Color32::WHITE);
        p.circle_stroke(to_s(*q), 4.0, Stroke::new(1.0, Color32::BLACK));
    }
    ch
}

#[cfg(test)]
mod tests {
    use super::*;
    fn g(sat: &[f32]) -> Grade {
        Grade {
            nodes: sat
                .iter()
                .map(|s| {
                    let mut n = GradeNode::new("");
                    n.saturation = *s;
                    n
                })
                .collect(),
            bypass: false,
        }
    }
    #[test]
    fn edits_go_into_the_right_key() {
        let mut k = vec![GradeKey { frame: 0, grade: g(&[1.0]) }];
        store_grade_keys(&mut k, &g(&[1.0]), &g(&[1.0]), 10);
        assert_eq!(k.len(), 1, "ohne Änderung kein neuer Keyframe");
        store_grade_keys(&mut k, &g(&[1.0]), &g(&[0.5]), 10);
        assert_eq!((k.len(), k[1].frame, k[1].grade.nodes[0].saturation), (2, 10, 0.5));
        store_grade_keys(&mut k, &g(&[0.5]), &g(&[0.2]), 10);
        assert_eq!((k.len(), k[1].grade.nodes[0].saturation), (2, 0.2));
    }
    #[test]
    fn nodes_are_added_and_removed_in_all_keys() {
        let mut k = vec![GradeKey { frame: 0, grade: g(&[1.1, 1.2]) }, GradeKey { frame: 10, grade: g(&[1.3, 1.4]) }];
        // state between the keys: node inserted in the middle
        store_grade_keys(&mut k, &g(&[1.2, 1.3]), &g(&[1.2, 1.0, 1.3]), 5);
        let sat = |k: &GradeKey| k.grade.nodes.iter().map(|n| n.saturation).collect::<Vec<_>>();
        assert_eq!((k.len(), sat(&k[0]), sat(&k[1])), (2, vec![1.1, 1.0, 1.2], vec![1.3, 1.0, 1.4]));
        store_grade_keys(&mut k, &g(&[1.2, 1.0, 1.3]), &g(&[1.0, 1.3]), 5);
        assert_eq!((sat(&k[0]), sat(&k[1])), (vec![1.0, 1.2], vec![1.0, 1.4]));
    }
    #[test]
    fn switches_apply_to_all_keys_without_a_new_one() {
        let mut k = vec![GradeKey { frame: 0, grade: g(&[1.1]) }, GradeKey { frame: 10, grade: g(&[1.3]) }];
        let mut n = g(&[1.2]);
        n.nodes[0].window.enabled = true;
        n.nodes[0].lut = Some("x".into());
        store_grade_keys(&mut k, &g(&[1.2]), &n, 5);
        assert_eq!(k.len(), 2);
        assert!(k.iter().all(|k| k.grade.nodes[0].window.enabled && k.grade.nodes[0].lut.is_some()));
        assert_eq!(k[0].grade.nodes[0].saturation, 1.1);
    }
}
