//! Viewers (timeline, source), transport controls, scopes.
use crate::app::*;
use crate::color::{scope, ScopeKind};
use crate::imgops::Img;
use crate::model::*;
use crate::render::{RenderOpts, Renderer, ViewerSources};
use egui::{pos2, vec2, Color32, Rect, RichText, Sense, Stroke, Ui};
use std::hash::{Hash, Hasher};

pub fn fit_rect(outer: Rect, aspect: f32) -> Rect {
    let w = outer.width().min(outer.height() * aspect);
    let h = w / aspect;
    Rect::from_center_size(outer.center(), vec2(w, h))
}

impl App {
    /// Render the timeline at the playhead into a texture; returns (texture, all frames ready)
    pub fn render_viewer_tex(&mut self, ui: &Ui, name: &str, px_w: f32, mut opts: RenderOpts) -> (egui::TextureId, bool) {
        let s = &self.project.settings;
        let aspect = s.width as f32 / s.height.max(1) as f32;
        let mut w = (px_w * ui.ctx().pixels_per_point()).min(s.width as f32).min(1280.0) / self.play_res as f32;
        if w < 64.0 {
            w = 64.0;
        }
        let w = (w as usize / 2 * 2).max(2);
        let h = ((w as f32 / aspect) as usize / 2 * 2).max(2);
        opts.bypass_fx |= self.x.bypass_fx;
        opts.fast = self.play.is_some();
        opts.live = true;
        opts.burn_timecode |= self.x.burn_view.0;
        opts.burn_clipname |= self.x.burn_view.1;
        let tl = self.tl();
        let frame = tl.playhead;
        // base hash: everything except the frame number (used by the render cache)
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let mut still = tl.clone();
        still.playhead = 0;
        serde_json::to_vec(&still).unwrap_or_default().hash(&mut hasher);
        serde_json::to_vec(&self.project.settings).unwrap_or_default().hash(&mut hasher);
        serde_json::to_vec(&self.project.ext.groups).unwrap_or_default().hash(&mut hasher);
        for m in &self.project.media {
            (m.id, m.offline, &m.path, &m.proxy, m.ext.input_cs, m.ext.matrix, m.ext.full_range, m.ext.raw.as_ref().map(|r| (r.exposure.to_bits(), r.kelvin.to_bits(), r.tint.to_bits(), r.recover, r.log))).hash(&mut hasher);
        }
        // nested timelines may have been changed
        if tl.video.iter().flat_map(|t| &t.clips).any(|c| self.project.media(c.media).is_some_and(|m| m.compound_timeline.is_some())) {
            for t in self.project.timelines.iter().filter(|t| t.id != tl.id) {
                serde_json::to_vec(&t.video).unwrap_or_default().hash(&mut hasher);
            }
        }
        (self.prefs.use_proxies, opts.alpha).hash(&mut hasher);
        (w, h).hash(&mut hasher);
        opts.bypass_grades.hash(&mut hasher);
        opts.bypass_fx.hash(&mut hasher);
        opts.matte.hash(&mut hasher);
        opts.only_clip.hash(&mut hasher);
        opts.ungraded_clip.hash(&mut hasher);
        opts.subtitles.hash(&mut hasher);
        opts.burn_timecode.hash(&mut hasher);
        opts.burn_clipname.hash(&mut hasher);
        let base = hasher.finish();
        let mut h2 = std::collections::hash_map::DefaultHasher::new();
        base.hash(&mut h2);
        frame.hash(&mut h2);
        self.x.broadcast_safe.hash(&mut h2);
        self.prefs.x.display_lut.hash(&mut h2);
        let key = h2.finish();
        let main_view = opts.only_clip.is_none() && opts.ungraded_clip.is_none() && opts.matte.is_none() && !name.ends_with("_before") && !name.ends_with("_wipe");
        if main_view {
            self.x.view_params = Some((w, h, opts.clone(), base));
        }
        if self.tex_keys.get(name) == Some(&key) {
            if let Some(t) = self.tex.get(name) {
                return (t.id(), true);
            }
        }
        let ckey = crate::extras::ext_hash(&base.to_le_bytes(), frame as u64);
        if let Some((cw, ch, data)) = self.x.cache.get(&ckey).cloned() {
            if cw == w && ch == h {
                let mut rgba = (*data).clone();
                self.post_display(&mut rgba, w, h);
                let id = self.tex_from(ui.ctx(), name, key, w, h, &rgba);
                return (id, true);
            }
        }
        let tl = self.tl();
        let proj = &self.project;
        let r = Renderer::new(proj, w, h, opts);
        let mut src = ViewerSources { svc: &self.frames, max_w: w, max_h: h, owner_salt: 0, all_ready: true, use_proxy: self.prefs.use_proxies };
        let img = r.render(tl, frame, &mut src);
        let ready = src.all_ready;
        let hdr = self.project.settings.hdr();
        let mut rgba = if hdr > 0 {
            // most screens cannot show it: bright parts are bent for the preview, the export keeps them
            let mut i = img.clone();
            crate::render::transform_img(&mut i, &crate::colorspace::Transform::hdr_to_sdr(hdr));
            i.to_rgba8()
        } else {
            img.to_rgba8()
        };
        self.last_img = Some(img);
        if ready && main_view && self.prefs.x.cache_mode == 1 && self.play.is_some() {
            // smart cache: keep frames rendered during playback for the next pass
            self.cache_insert(ckey, w, h, rgba.clone());
        }
        self.post_display(&mut rgba, w, h);
        let id = self.tex_from(ui.ctx(), name, if ready { key } else { key ^ 1 }, w, h, &rgba);
        if !ready {
            self.tex_keys.insert(name.to_string(), 0);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(15));
        }
        (id, ready)
    }

    /// add a frame to the render cache (max. ~400 MB, oldest first out)
    pub fn cache_insert(&mut self, key: u64, w: usize, h: usize, rgba: Vec<u8>) {
        if self.x.cache.insert(key, (w, h, std::sync::Arc::new(rgba))).is_none() {
            self.x.cache_order.push(key);
        }
        let mut total: usize = self.x.cache.values().map(|v| v.2.len()).sum();
        while total > (400usize << 20) && !self.x.cache_order.is_empty() {
            let k = self.x.cache_order.remove(0);
            if let Some(v) = self.x.cache.remove(&k) {
                total -= v.2.len();
            }
        }
    }

    /// display LUT and broadcast-safe warning (viewer only, never in exports)
    fn post_display(&self, rgba: &mut [u8], _w: usize, _h: usize) {
        if let Some(path) = self.prefs.x.display_lut.as_deref() {
            let lut = if path.starts_with("builtin:") { None } else { crate::color::get_lut(path) };
            for p in rgba.chunks_exact_mut(4) {
                let c = [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0];
                let o = match &lut {
                    Some(l) => l.apply(c),
                    None => crate::color::apply_builtin_lut(path, c),
                };
                for k in 0..3 {
                    p[k] = (o[k].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            }
        }
        if self.x.broadcast_safe {
            for p in rgba.chunks_exact_mut(4) {
                let y = 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32;
                if y > 235.0 {
                    p[0] = 255;
                    p[1] = 0;
                    p[2] = 0;
                } else if y < 16.0 {
                    p[0] = 0;
                    p[1] = 60;
                    p[2] = 255;
                }
            }
        }
    }

    /// Timeline viewer without transport (used directly by cinema mode and pages)
    pub fn timeline_viewer(&mut self, ui: &mut Ui, rect: Rect, name: &str, overlays: bool) {
        let s = &self.project.settings;
        let aspect = s.width as f32 / s.height.max(1) as f32;
        let r = fit_rect(rect, aspect);
        let mut opts = RenderOpts { subtitles: self.tl().sub_style.show, ..Default::default() };
        if self.page == Page::Color {
            if let Some(c) = self.color_clip() {
                let ni = self.color.node;
                if self.color.target == crate::grade_ui::GradeTarget::Clip && self.tl().clip(c).and_then(|cl| cl.grade.nodes.get(ni)).is_some_and(|n| n.qualifier.show_matte && (n.qualifier.enabled || n.x.ai.enabled)) {
                    opts.matte = Some((c, ni));
                }
            }
        }
        let r = if self.x.viewer_zoom > 0.0 {
            let ppp = ui.ctx().pixels_per_point();
            Rect::from_center_size(rect.center(), vec2(s.width as f32, s.height as f32) * self.x.viewer_zoom / ppp)
        } else {
            r
        };
        let (tex, _) = self.render_viewer_tex(ui, name, r.width().min(rect.width() * 2.0), opts);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::BLACK);
        p.image(tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        if self.page == Page::Color && self.x.wipe.is_some() && !self.color.split {
            self.wipe_view(ui, &p, r, name);
        }
        self.view_guides(&p, r);
        self.plugin_badge(ui, r);
        if self.page == Page::Color && self.color.split {
            if let Some(cid) = self.color_clip() {
                let opts = RenderOpts { ungraded_clip: Some(cid), ..Default::default() };
                let (tex2, _) = self.render_viewer_tex(ui, &format!("{name}_before"), r.width(), opts);
                let half = Rect::from_min_max(r.min, pos2(r.center().x, r.max.y));
                p.image(tex2, half, Rect::from_min_max(pos2(0.0, 0.0), pos2(0.5, 1.0)), Color32::WHITE);
                p.line_segment([pos2(r.center().x, r.top()), pos2(r.center().x, r.bottom())], Stroke::new(1.0, Color32::WHITE));
                p.text(r.left_top() + vec2(8.0, 8.0), egui::Align2::LEFT_TOP, "Vorher", egui::FontId::proportional(12.0), Color32::WHITE);
                p.text(r.right_top() + vec2(-8.0, 8.0), egui::Align2::RIGHT_TOP, "Nachher", egui::FontId::proportional(12.0), Color32::WHITE);
            }
        }
        if self.safe_area {
            for f in [0.9, 0.8] {
                let sr = Rect::from_center_size(r.center(), r.size() * f);
                p.rect_stroke(sr, 0.0, Stroke::new(1.0, Color32::from_white_alpha(90)), egui::StrokeKind::Middle);
            }
            p.line_segment([r.center() - vec2(8.0, 0.0), r.center() + vec2(8.0, 0.0)], Stroke::new(1.0, Color32::from_white_alpha(120)));
            p.line_segment([r.center() - vec2(0.0, 8.0), r.center() + vec2(0.0, 8.0)], Stroke::new(1.0, Color32::from_white_alpha(120)));
        }
        let overlays = overlays && !self.x.overlay_off;
        if overlays && self.page == Page::Color {
            // power window outline of the selected node
            if let Some(cid) = self.color_clip() {
                let ni = self.color.node;
                if let Some(win) = self.grade_ref().and_then(|g| g.nodes.get(ni)).map(|n| n.window.clone()) {
                    if win.enabled && self.color.pick == crate::grade_ui::Pick::None {
                        self.window_overlay(ui, r, cid, ni, win);
                    }
                }
            }
            if self.color.pick == crate::grade_ui::Pick::Ai {
                self.ai_overlay(ui, r);
            } else if self.color.pick != crate::grade_ui::Pick::None {
                self.pick_overlay(ui, r);
            }
        }
        if overlays && (self.page == Page::Edit || self.page == Page::Cut) && self.inspector_tab == 0 && self.show_inspector {
            self.transform_overlay(ui, r);
        }
        if self.cinema {
            let resp = ui.interact(rect, ui.id().with("cinema"), Sense::click());
            if resp.double_clicked() {
                self.cinema = false;
            }
            p.text(rect.right_bottom() - vec2(12.0, 12.0), egui::Align2::RIGHT_BOTTOM, "Esc oder Doppelklick beendet den Kino-Viewer", egui::FontId::proportional(11.0), Color32::from_white_alpha(80));
        }
    }

    /// Wischblende: left half shows the current clip with another grade
    fn wipe_view(&mut self, ui: &Ui, p: &egui::Painter, r: Rect, name: &str) {
        let Some(cid) = self.color_clip() else { return };
        let other: Option<Grade> = match self.x.wipe {
            Some(0) => self.x.sel_still.and_then(|s| self.project.stills.iter().find(|x| x.id == s)).or(self.project.stills.last()).map(|s| s.grade.clone()),
            Some(d) => {
                let clips: Vec<Clip> = self.tl().video.iter().flat_map(|t| t.clips.iter()).cloned().collect();
                let mut v: Vec<&Clip> = clips.iter().collect();
                v.sort_by_key(|c| c.start);
                let i = v.iter().position(|c| c.id == cid);
                i.and_then(|i| if d < 0 { i.checked_sub(1) } else { Some(i + 1) }).and_then(|j| v.get(j)).map(|c| c.grade.clone())
            }
            None => None,
        };
        let Some(g) = other else {
            p.text(r.left_top() + vec2(8.0, 8.0), egui::Align2::LEFT_TOP, "Wischblende: kein Vergleich vorhanden", egui::FontId::proportional(12.0), Color32::YELLOW);
            return;
        };
        let orig = self.tl().clip(cid).map(|c| c.grade.clone());
        if let Some(c) = self.tl_mut_silent(cid) {
            c.set_grade(g);
        }
        let (tex2, _) = self.render_viewer_tex(ui, &format!("{name}_wipe"), r.width(), RenderOpts { subtitles: false, ..Default::default() });
        if let (Some(o), Some(c)) = (orig, self.tl_mut_silent(cid)) {
            c.set_grade(o);
        }
        let half = Rect::from_min_max(r.min, pos2(r.center().x, r.max.y));
        p.image(tex2, half, Rect::from_min_max(pos2(0.0, 0.0), pos2(0.5, 1.0)), Color32::WHITE);
        p.line_segment([pos2(r.center().x, r.top()), pos2(r.center().x, r.bottom())], Stroke::new(1.0, Color32::WHITE));
        let lbl = match self.x.wipe {
            Some(-1) => "Vorheriger Clip",
            Some(1) => "Nächster Clip",
            _ => "Standbild",
        };
        p.text(r.left_top() + vec2(8.0, 8.0), egui::Align2::LEFT_TOP, lbl, egui::FontId::proportional(12.0), Color32::WHITE);
        p.text(r.right_top() + vec2(-8.0, 8.0), egui::Align2::RIGHT_TOP, "Aktuell", egui::FontId::proportional(12.0), Color32::WHITE);
    }

    fn tl_mut_silent(&mut self, cid: Id) -> Option<&mut Clip> {
        self.project.timeline_mut().and_then(|t| t.clip_mut(cid))
    }

    /// safe areas, grids and guides of the Anzeigen menu
    fn view_guides(&self, p: &egui::Painter, r: Rect) {
        let st = Stroke::new(1.0, Color32::from_white_alpha(110));
        let center_box = |a: f32| {
            let w = r.width().min(r.height() * a);
            Rect::from_center_size(r.center(), vec2(w, w / a))
        };
        match self.x.safe_mode {
            2 => { p.rect_stroke(center_box(4.0 / 3.0), 0.0, st, egui::StrokeKind::Middle); }
            3 => { p.rect_stroke(center_box(1.0), 0.0, st, egui::StrokeKind::Middle); }
            4 => { p.rect_stroke(center_box(9.0 / 16.0), 0.0, st, egui::StrokeKind::Middle); }
            5 => { p.rect_stroke(center_box(4.0 / 5.0), 0.0, st, egui::StrokeKind::Middle); }
            _ => {}
        }
        match self.x.grid {
            1 => {
                for k in 1..3 {
                    let f = k as f32 / 3.0;
                    p.line_segment([pos2(r.left() + r.width() * f, r.top()), pos2(r.left() + r.width() * f, r.bottom())], st);
                    p.line_segment([pos2(r.left(), r.top() + r.height() * f), pos2(r.right(), r.top() + r.height() * f)], st);
                }
            }
            2 => {
                let thin = Stroke::new(1.0, Color32::from_white_alpha(50));
                for k in 1..10 {
                    let f = k as f32 / 10.0;
                    p.line_segment([pos2(r.left() + r.width() * f, r.top()), pos2(r.left() + r.width() * f, r.bottom())], thin);
                    p.line_segment([pos2(r.left(), r.top() + r.height() * f), pos2(r.right(), r.top() + r.height() * f)], thin);
                }
            }
            3 => {
                for k in 0..=10 {
                    let f = k as f32 / 10.0;
                    let len = if k % 5 == 0 { 10.0 } else { 5.0 };
                    let x = r.left() + r.width() * f;
                    let y = r.top() + r.height() * f;
                    p.line_segment([pos2(x, r.top()), pos2(x, r.top() + len)], st);
                    p.line_segment([pos2(x, r.bottom()), pos2(x, r.bottom() - len)], st);
                    p.line_segment([pos2(r.left(), y), pos2(r.left() + len, y)], st);
                    p.line_segment([pos2(r.right(), y), pos2(r.right() - len, y)], st);
                    if k % 5 == 0 && k > 0 && k < 10 {
                        p.text(pos2(x, r.top() + 12.0), egui::Align2::CENTER_TOP, format!("{}%", k * 10), egui::FontId::proportional(10.0), Color32::from_white_alpha(140));
                    }
                }
            }
            _ => {}
        }
        match self.x.guides {
            1 => {
                p.line_segment([r.center() - vec2(14.0, 0.0), r.center() + vec2(14.0, 0.0)], st);
                p.line_segment([r.center() - vec2(0.0, 14.0), r.center() + vec2(0.0, 14.0)], st);
            }
            2 => {
                p.line_segment([pos2(r.center().x, r.top()), pos2(r.center().x, r.bottom())], st);
                p.line_segment([pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)], st);
            }
            3 => {
                p.line_segment([r.left_top(), r.right_bottom()], st);
                p.line_segment([r.right_top(), r.left_bottom()], st);
            }
            _ => {}
        }
        if self.x.spell_check && self.tl().sub_style.show {
            let ph = self.tl().playhead;
            if let Some(sub) = self.tl().subtitles.iter().find(|s| ph >= s.start && ph < s.end) {
                let iss = crate::extras::text_issues(&sub.text);
                if !iss.is_empty() {
                    p.text(r.left_bottom() + vec2(8.0, -8.0), egui::Align2::LEFT_BOTTOM, format!("Untertitel prüfen: {}", iss.join(", ")), egui::FontId::proportional(12.0), Color32::from_rgb(255, 90, 90));
                }
            }
        }
        if self.x.broadcast_safe {
            p.text(r.right_bottom() + vec2(-8.0, -8.0), egui::Align2::RIGHT_BOTTOM, "Sendesicher: rot = zu hell, blau = zu dunkel", egui::FontId::proportional(11.0), Color32::from_white_alpha(170));
        }
    }

    fn window_overlay(&mut self, ui: &mut Ui, r: Rect, cid: Id, ni: usize, mut win: PowerWindow) {
        // a tracked mask is drawn (and edited) where it is at the playhead
        let ph = self.tl().playhead;
        let off = self.tl().clip(cid).and_then(|c| crate::cmd_view::track_offset(&win.track, (ph - c.start) as f32)).unwrap_or((0.0, 0.0));
        win.cx += off.0;
        win.cy += off.1;
        let p = ui.painter_at(r);
        let c = pos2(r.left() + win.cx * r.width(), r.top() + win.cy * r.height());
        let stroke = Stroke::new(1.0, Color32::from_rgb(230, 230, 230));
        match win.shape {
            WindowShape::Circle => {
                let pts: Vec<egui::Pos2> = (0..64)
                    .map(|k| {
                        let a = k as f32 / 64.0 * std::f32::consts::TAU;
                        let (x, y) = (a.cos() * win.w * 0.5 * r.width(), a.sin() * win.h * 0.5 * r.height());
                        let (s, co) = win.angle.to_radians().sin_cos();
                        c + vec2(x * co - y * s, x * s + y * co)
                    })
                    .collect();
                p.add(egui::Shape::closed_line(pts, stroke));
            }
            WindowShape::Rectangle => {
                let (s, co) = win.angle.to_radians().sin_cos();
                let pts = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(a, b): (f32, f32)| {
                    let (x, y) = (a * win.w * r.width(), b * win.h * r.height());
                    c + vec2(x * co - y * s, x * s + y * co)
                });
                p.add(egui::Shape::closed_line(pts.to_vec(), stroke));
            }
            WindowShape::Linear => {
                let (s, co) = win.angle.to_radians().sin_cos();
                let d = vec2(co, s) * r.width();
                p.line_segment([c - d, c + d], stroke);
            }
            WindowShape::Polygon => self.polygon_overlay(ui, r, ni, &win),
        }
        if matches!(win.shape, WindowShape::Circle | WindowShape::Rectangle) {
            // handle at the lower right corner: size
            let (s, co) = win.angle.to_radians().sin_cos();
            let (hx, hy) = (win.w * 0.5 * r.width(), win.h * 0.5 * r.height());
            let h = c + vec2(hx * co - hy * s, hx * s + hy * co);
            let resp = ui.interact(Rect::from_center_size(h, vec2(14.0, 14.0)), ui.id().with("winsize"), Sense::drag());
            p.rect_filled(Rect::from_center_size(h, vec2(7.0, 7.0)), 0.0, if resp.hovered() || resp.dragged() { ACCENT } else { Color32::WHITE });
            if resp.dragged() {
                let q = h + resp.drag_delta() - c;
                let (x, y) = (q.x * co + q.y * s, -q.x * s + q.y * co);
                if let Some(n) = self.grade_mut().and_then(|g| g.nodes.get_mut(ni)) {
                    n.window.w = (x * 2.0 / r.width()).clamp(0.01, 2.0);
                    n.window.h = (y * 2.0 / r.height()).clamp(0.01, 2.0);
                }
                self.label("Fenstergröße");
            }
            resp.on_hover_text("Ziehen: Größe");
        }
        p.circle_filled(c, 4.0, Color32::WHITE);
        let resp = ui.interact(Rect::from_center_size(c, vec2(16.0, 16.0)), ui.id().with("winctr"), Sense::drag());
        if resp.dragged() {
            let d = resp.drag_delta();
            if let Some(n) = self.grade_mut().and_then(|g| g.nodes.get_mut(ni)) {
                n.window.cx = (n.window.cx + d.x / r.width()).clamp(-0.5, 1.5);
                n.window.cy = (n.window.cy + d.y / r.height()).clamp(-0.5, 1.5);
            }
        }
    }

    fn transform_overlay(&mut self, ui: &mut Ui, r: Rect) {
        let Some(cid) = self.current_clip() else { return };
        let Some(c) = self.tl().clip(cid) else { return };
        if self.tl().find_clip(cid).map(|x| x.0) != Some(TrackKind::Video) {
            return;
        }
        let ph = self.tl().playhead;
        if ph < c.start || ph >= c.end() {
            return;
        }
        let t = c.transform_at(ph);
        let s = &self.project.settings;
        let scale = r.width() / s.width as f32;
        let (sw, sh) = match self.project.media(c.media) {
            Some(m) if m.width > 0 && m.kind != MediaKind::Generator && m.kind != MediaKind::Title => (m.width as f32, m.height as f32),
            _ => (s.width as f32, s.height as f32),
        };
        let fit = (s.width as f32 / sw).min(s.height as f32 / sh);
        let size = vec2(sw * fit * t.zoom_x * scale, sh * fit * t.zoom_y * scale);
        let center = r.center() + vec2(t.pos_x * scale, -t.pos_y * scale);
        let br = Rect::from_center_size(center, size);
        let p = ui.painter_at(r);
        if t.is_identity() && !ui.rect_contains_pointer(r) {
            return;
        }
        p.rect_stroke(br, 0.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(240, 138, 36, 160)), egui::StrokeKind::Middle);
        for corner in [br.left_top(), br.right_top(), br.left_bottom(), br.right_bottom()] {
            p.rect_filled(Rect::from_center_size(corner, vec2(7.0, 7.0)), 0.0, ACCENT);
        }
        let resp = ui.interact(br.intersect(r), ui.id().with("xform"), Sense::drag());
        if resp.dragged() {
            let d = resp.drag_delta() / scale;
            let shift = ui.input(|i| i.modifiers.shift);
            if let Some(c) = self.tlm().clip_mut(cid) {
                if shift {
                    let z = (1.0 + d.x / 400.0).max(0.01);
                    c.edit_value(KeyParam::ZoomX, ph, t.zoom_x * z);
                    c.edit_value(KeyParam::ZoomY, ph, t.zoom_y * z);
                } else {
                    c.edit_value(KeyParam::PosX, ph, t.pos_x + d.x);
                    c.edit_value(KeyParam::PosY, ph, t.pos_y - d.y);
                }
            }
        }
        if resp.hovered() {
            resp.on_hover_text("Ziehen: Position · Umschalt+Ziehen: Zoom");
        }
    }

    /// transport controls for the timeline
    pub fn transport(&mut self, ui: &mut Ui, source: bool) {
        let fps = self.fps();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let b = |ui: &mut Ui, t: &str, tip: &str| ui.add(egui::Button::new(RichText::new(t).size(15.0)).frame(false).min_size(vec2(24.0, 22.0))).on_hover_text(tip).clicked();
            let playing = self.play.as_ref().filter(|p| p.source == source).map(|p| p.rate);
            if b(ui, "⏮", "Zum Anfang") {
                if source {
                    let s = self.source.media.and_then(|id| self.project.media(id)).and_then(|m| m.mark_in).unwrap_or(0.0);
                    self.seek_source(s);
                } else {
                    self.seek(0);
                }
            }
            if b(ui, "⏪", "Rückwärts abspielen (J)") {
                self.stop();
                self.start_play(-1.0, source);
            }
            if b(ui, "⏹", "Stopp (K)") {
                self.stop();
            }
            let pl = if playing.is_some() { "⏸" } else { "▶" };
            if b(ui, pl, "Abspielen/Pause (Leertaste)") {
                if playing.is_some() {
                    self.stop();
                } else {
                    self.stop();
                    self.toggle_play(source);
                }
            }
            if b(ui, "⏩", "Schneller vorwärts (L)") {
                let r = playing.filter(|r| *r > 0.0).map(|r| (r * 2.0).min(16.0)).unwrap_or(2.0);
                self.stop();
                self.start_play(r, source);
            }
            if b(ui, "⏭", "Zum Ende") {
                if source {
                    let d = self.source.media.and_then(|id| self.project.media(id)).map(|m| m.duration).unwrap_or(0.0);
                    self.seek_source(d);
                } else {
                    let e = self.tl().end();
                    self.seek(e);
                }
            }
            let lc = if self.looping { ACCENT } else { TXT_DIM };
            if ui.add(egui::Button::new(RichText::new("🔁").size(14.0).color(lc)).frame(false)).on_hover_text("Endlosschleife").clicked() {
                self.looping = !self.looping;
            }
            if let Some(r) = playing {
                if r != 1.0 {
                    ui.label(RichText::new(format!("{:+.0}×", r)).color(ACCENT));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let tc = if source {
                    let pos = self.source.pos;
                    fmt_tc((pos * fps).round() as i64, fps)
                } else {
                    let ph = self.tl().playhead;
                    match self.x.tc_mode {
                        1 => match self.tl().video.iter().rev().find_map(|t| t.clips.iter().find(|c| ph >= c.start && ph < c.end())) {
                            Some(c) => format!("Q {}", fmt_tc((c.source_time(ph, fps) * fps).round() as i64, fps)),
                            None => fmt_tc(ph + self.tl().start_tc, fps),
                        },
                        2 => format!("Bild {ph}"),
                        _ => fmt_tc(ph + self.tl().start_tc, fps),
                    }
                };
                let r = ui.add(egui::Label::new(RichText::new(tc).monospace().size(15.0).color(Color32::from_rgb(235, 235, 235))).sense(Sense::click()));
                if r.on_hover_text("Klicken: Gehe zu Timecode").clicked() && !source {
                    self.queue.push(crate::actions::Action::GoToTimecode);
                }
                if !source {
                    let tl = self.tl();
                    if let (Some(i), Some(o)) = (tl.mark_in, tl.mark_out) {
                        ui.label(RichText::new(format!("Dauer {}", fmt_tc(o - i, fps))).size(11.0).color(TXT_DIM));
                    }
                }
            });
        });
    }

    /// compact scrub bar for a viewer: whole timeline (or source) range
    pub fn scrub_bar(&mut self, ui: &mut Ui, source: bool) {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, BG0);
        let fps = self.fps();
        let (len, pos, mi, mo) = if source {
            let m = self.source.media.and_then(|id| self.project.media(id));
            let d = m.map(|m| m.duration).unwrap_or(1.0).max(0.01);
            (d, self.source.pos, m.and_then(|m| m.mark_in), m.and_then(|m| m.mark_out))
        } else {
            let tl = self.tl();
            let e = tl.end().max(1) as f64;
            (e, tl.playhead as f64, tl.mark_in.map(|x| x as f64), tl.mark_out.map(|x| x as f64))
        };
        let x = |v: f64| rect.left() + (v / len).clamp(0.0, 1.0) as f32 * rect.width();
        if mi.is_some() || mo.is_some() {
            let a = x(mi.unwrap_or(0.0));
            let b = x(mo.unwrap_or(len));
            p.rect_filled(Rect::from_min_max(pos2(a, rect.top()), pos2(b, rect.bottom())), 0.0, Color32::from_rgb(70, 70, 80));
        }
        let px = x(pos);
        p.line_segment([pos2(px, rect.top()), pos2(px, rect.bottom())], Stroke::new(2.0, PLAYHEAD));
        if let Some(pp) = resp.interact_pointer_pos() {
            if resp.dragged() || resp.clicked() {
                let v = ((pp.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * len;
                if source {
                    self.seek_source(v);
                } else {
                    self.seek(v as i64);
                }
            }
        }
        let _ = fps;
    }

    /// Source viewer: shows the media at self.source.pos
    pub fn source_viewer(&mut self, ui: &mut Ui, rect: Rect) {
        let fps = self.fps();
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::BLACK);
        let hover = ui.rect_contains_pointer(rect);
        ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("source_hover"), hover));
        let Some(m) = self.source.media.and_then(|id| self.project.media(id).cloned()) else {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "Kein Quellclip – Clip im Media Pool doppelklicken", egui::FontId::proportional(13.0), TXT_DIM);
            return;
        };
        let aspect = if m.width > 0 && m.height > 0 && m.kind != MediaKind::Generator && m.kind != MediaKind::Title {
            m.width as f32 / m.height as f32
        } else {
            self.project.settings.width as f32 / self.project.settings.height as f32
        };
        let r = fit_rect(rect, aspect);
        let pw = ((r.width() * ui.ctx().pixels_per_point()).min(1280.0) as usize / self.play_res).max(64);
        match m.kind {
            MediaKind::Video => {
                let key = crate::media::StreamKey { owner: 0x5_0000_0000 ^ m.id, media: m.id, w: pw };
                let (f, exact) = self.frames.frame(key, &m, self.source.pos.min((m.duration - 0.5 / m.fps).max(0.0)), pw * 9 / 16 + 600);
                if let Some(f) = f {
                    let k = (self.source.pos * 1000.0) as u64 ^ m.id << 20;
                    let id = self.tex_from(ui.ctx(), "source", if exact { k } else { k ^ 7 }, f.w, f.h, &f.rgba);
                    p.image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                if !exact {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(15));
                }
            }
            MediaKind::Image => {
                if let Some(f) = self.frames.image(&m) {
                    let id = self.tex_from(ui.ctx(), "source", m.id, f.w, f.h, &f.rgba);
                    p.image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
            }
            MediaKind::Generator | MediaKind::Title | MediaKind::Compound => {
                let w = pw.min(960);
                let h = (w as f32 / aspect) as usize;
                let img = match m.kind {
                    MediaKind::Generator => crate::imgops::render_generator(m.generator.unwrap_or(GeneratorKind::SolidColor), &GeneratorSettings::default(), w, h, 0),
                    MediaKind::Title => {
                        let c = crate::edit_ops::new_clip(&mut self.project.clone(), &m, 0, 125, 0.0);
                        let mut bg = Img::filled(w, h, [0.0, 0.0, 0.0, 1.0]);
                        let t = crate::titles::render_title(m.title.unwrap_or(TitleKind::Text), &c.title.unwrap_or_default(), w, h, (self.source.pos / m.duration.max(0.1) * 125.0) as i64, 125);
                        crate::imgops::composite(&mut bg, &t, &Transform::default(), 1.0, 1.0);
                        bg
                    }
                    _ => {
                        let tid = m.compound_timeline.unwrap_or(0);
                        match self.project.timelines.iter().find(|t| t.id == tid) {
                            Some(sub) => {
                                let r = Renderer::new(&self.project, w, h, RenderOpts::default());
                                let mut src = ViewerSources { svc: &self.frames, max_w: w, max_h: h, owner_salt: 0x77, all_ready: true, use_proxy: self.prefs.use_proxies };
                                r.render(sub, (self.source.pos * fps) as i64, &mut src)
                            }
                            None => Img::filled(w, h, [0.2, 0.0, 0.0, 1.0]),
                        }
                    }
                };
                let k = m.id ^ ((self.source.pos * 100.0) as u64) << 24;
                let id = self.tex_from(ui.ctx(), "source", k, w, h, &img.to_rgba8());
                p.image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            MediaKind::Audio => {
                let buf = self.audio_cache.get(&m);
                let wr = rect.shrink2(vec2(10.0, rect.height() * 0.2));
                match buf {
                    Some(b) => {
                        let n = b.peaks.len().max(1);
                        let cols = wr.width() as usize;
                        for x in 0..cols {
                            let i0 = x * n / cols;
                            let i1 = ((x + 1) * n / cols).max(i0 + 1).min(n);
                            let v = b.peaks[i0..i1].iter().cloned().fold(0.0, f32::max);
                            let hh = v * wr.height() / 2.0;
                            let xx = wr.left() + x as f32;
                            p.line_segment([pos2(xx, wr.center().y - hh), pos2(xx, wr.center().y + hh)], Stroke::new(1.0, Color32::from_rgb(90, 190, 120)));
                        }
                        let px = wr.left() + (self.source.pos / m.duration.max(0.01)) as f32 * wr.width();
                        p.line_segment([pos2(px, wr.top()), pos2(px, wr.bottom())], Stroke::new(1.5, PLAYHEAD));
                    }
                    None => {
                        p.text(rect.center(), egui::Align2::CENTER_CENTER, "Audio wird geladen …", egui::FontId::proportional(13.0), TXT_DIM);
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                    }
                }
            }
        }
        p.text(rect.left_top() + vec2(8.0, 6.0), egui::Align2::LEFT_TOP, &m.name, egui::FontId::proportional(12.0), Color32::from_white_alpha(170));
        if let (Some(i), Some(o)) = (m.mark_in, m.mark_out) {
            p.text(rect.right_top() + vec2(-8.0, 6.0), egui::Align2::RIGHT_TOP, format!("In/Out {}", fmt_tc(((o - i) * fps) as i64, fps)), egui::FontId::proportional(11.0), Color32::from_white_alpha(150));
        }
        // drag the source image into the timeline
        let resp = ui.interact(r, ui.id().with("srcdrag"), Sense::click_and_drag());
        if resp.drag_started() {
            egui::DragAndDrop::set_payload(ui.ctx(), DragItem::Media(vec![m.id]));
        }
        resp.on_hover_text("In die Timeline ziehen, um den Clip einzufügen");
    }

    /// source viewer with marks & transport (used on media and edit pages)
    pub fn source_panel(&mut self, ui: &mut Ui) {
        let avail = ui.available_rect_before_wrap();
        let vr = Rect::from_min_max(avail.min, pos2(avail.max.x, avail.max.y - 74.0));
        self.source_viewer(ui, vr);
        ui.allocate_rect(vr, Sense::hover());
        self.scrub_bar(ui, true);
        ui.horizontal(|ui| {
            self.transport(ui, true);
        });
        ui.horizontal(|ui| {
            if ui.small_button("In").on_hover_text("In-Punkt setzen (I)").clicked() {
                let pos = self.source.pos;
                if let Some(m) = self.source.media.and_then(|id| self.project.media_mut(id)) {
                    m.mark_in = Some(pos);
                }
            }
            if ui.small_button("Out").on_hover_text("Out-Punkt setzen (O)").clicked() {
                let pos = self.source.pos;
                if let Some(m) = self.source.media.and_then(|id| self.project.media_mut(id)) {
                    m.mark_out = Some(pos);
                }
            }
            if ui.small_button("✕").on_hover_text("In/Out löschen").clicked() {
                if let Some(m) = self.source.media.and_then(|id| self.project.media_mut(id)) {
                    m.mark_in = None;
                    m.mark_out = None;
                }
            }
        });
    }

    pub fn scope_ui(&mut self, ui: &mut Ui, size: egui::Vec2) {
        ui.horizontal(|ui| {
            for k in ScopeKind::ALL {
                ui.selectable_value(&mut self.color.scope, k, RichText::new(k.name()).size(11.0));
            }
        });
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let Some(img) = &self.last_img else { return };
        let (sw, sh) = if self.color.scope == ScopeKind::Vectorscope { (rect.height() as usize, rect.height() as usize) } else { (rect.width() as usize, rect.height() as usize) };
        let sw = sw.clamp(32, 512);
        let sh = sh.clamp(32, 300);
        let data = scope(img, self.color.scope, sw, sh);
        self.scope_tick += 1;
        let id = self.tex_from(ui.ctx(), "scope", self.scope_tick, sw, sh, &data);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::BLACK);
        let r = if self.color.scope == ScopeKind::Vectorscope { Rect::from_center_size(rect.center(), vec2(rect.height(), rect.height())) } else { rect };
        p.image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        if self.color.scope != ScopeKind::Vectorscope {
            for (v, t) in [(0.0, "0"), (0.5, "512"), (1.0, "1023")] {
                let y = rect.bottom() - v * rect.height();
                p.text(pos2(rect.left() + 2.0, y), egui::Align2::LEFT_CENTER, t, egui::FontId::proportional(9.0), Color32::from_white_alpha(100));
            }
        }
    }

    pub fn scopes_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        egui::Window::new("Messanzeigen").open(&mut open).default_size([520.0, 300.0]).show(ctx, |ui| {
            let sz = vec2(ui.available_width(), (ui.available_height() - 24.0).max(160.0));
            self.scope_ui(ui, sz);
        });
        if !open {
            self.show_scopes_win = false;
        }
    }
}
