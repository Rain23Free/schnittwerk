//! The timeline widget shared by all pages.
use crate::app::*;
use crate::edit_ops::{self, EditMode};
use crate::model::*;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, Ui};
use std::collections::HashSet;

pub struct TlCfg {
    pub id: &'static str,
    pub video: bool,
    pub audio: bool,
    pub header_w: f32,
    pub scale_h: f32,
    pub fit: bool,
    pub edit: bool,
    pub big_wave: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Zone {
    Body,
    Left,
    Right,
    FadeIn,
    FadeOut,
    TransIn,
    TransOut,
    Volume,
}

#[derive(Clone, Copy)]
struct Row {
    kind: TrackKind,
    ti: usize,
    top: f32,
    h: f32,
}

#[derive(Clone, Copy)]
struct Hit {
    kind: TrackKind,
    ti: usize,
    id: Id,
    zone: Zone,
}

fn darker(c: [u8; 3], f: f32) -> Color32 {
    Color32::from_rgb((c[0] as f32 * f) as u8, (c[1] as f32 * f) as u8, (c[2] as f32 * f) as u8)
}

impl App {
    pub fn timeline_ui(&mut self, ui: &mut Ui, cfg: &TlCfg) {
        let fps = self.fps();
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let ruler_h = 24.0;
        let sb_h = 10.0;
        let header = Rect::from_min_max(pos2(full.left(), full.top() + ruler_h), pos2(full.left() + cfg.header_w, full.bottom() - sb_h));
        let ruler = Rect::from_min_max(pos2(full.left() + cfg.header_w, full.top()), pos2(full.right(), full.top() + ruler_h));
        let content = Rect::from_min_max(pos2(full.left() + cfg.header_w, full.top() + ruler_h), pos2(full.right(), full.bottom() - sb_h));
        let sbar = Rect::from_min_max(pos2(content.left(), full.bottom() - sb_h), full.right_bottom());
        let mut view = self.view(cfg.id);
        let tl = self.tl().clone();
        let end = tl.end();
        let min_len = (fps * 30.0) as i64;
        if cfg.fit {
            view.ppf = (content.width() / (end.max(min_len) as f32 * 1.02)).max(0.001);
            view.scroll = 0.0;
        }
        // rows
        let mut rows: Vec<Row> = vec![];
        let mut y = content.top() - view.vscroll;
        if cfg.video {
            for ti in (0..tl.video.len()).rev() {
                let h = tl.video[ti].height * cfg.scale_h;
                rows.push(Row { kind: TrackKind::Video, ti, top: y, h });
                y += h + 1.0;
            }
        }
        let divider = y;
        if cfg.video && cfg.audio {
            y += 3.0;
        }
        if cfg.audio {
            for ti in 0..tl.audio.len() {
                let h = tl.audio[ti].height * cfg.scale_h * if cfg.big_wave { 1.8 } else { 1.0 };
                rows.push(Row { kind: TrackKind::Audio, ti, top: y, h });
                y += h + 1.0;
            }
        }
        let total_h = y + view.vscroll - content.top();
        let ppf = view.ppf;
        let scroll = view.scroll;
        let fx = |f: f64| content.left() + ((f - scroll as f64) * ppf as f64) as f32;
        let xf = |x: f32| ((x - content.left()) / ppf + scroll) as f64;
        let painter = ui.painter_at(full);
        painter.rect_filled(full, 0.0, Color32::from_rgb(24, 24, 27));
        // ---------------------------------------------------------------- ruler
        painter.rect_filled(ruler, 0.0, Color32::from_rgb(34, 34, 38));
        let steps = [1i64, 2, 5, 10, 25, 50, 125, 250, 750, 1500, 3000, 7500, 15000, 45000, 90000];
        let fpsr = fps.round().max(1.0) as i64;
        let step = steps.iter().map(|s| if *s >= 25 { s * fpsr / 25 } else { *s }).find(|s| *s as f32 * ppf >= 90.0).unwrap_or(90000);
        let f0 = (xf(content.left()) as i64 / step) * step;
        let f1 = xf(content.right()) as i64 + step;
        let mut f = f0.max(0);
        while f <= f1 {
            let x = fx(f as f64);
            painter.line_segment([pos2(x, ruler.bottom() - 10.0), pos2(x, ruler.bottom())], Stroke::new(1.0, TXT_DIM));
            painter.text(pos2(x + 3.0, ruler.top() + 2.0), Align2::LEFT_TOP, fmt_tc(f + tl.start_tc, fps), FontId::monospace(9.5), TXT_DIM);
            for k in 1..5 {
                let xs = fx((f + step * k / 5) as f64);
                painter.line_segment([pos2(xs, ruler.bottom() - 4.0), pos2(xs, ruler.bottom())], Stroke::new(1.0, Color32::from_gray(80)));
            }
            f += step;
        }
        // in/out on ruler
        if tl.mark_in.is_some() || tl.mark_out.is_some() {
            let a = fx(tl.mark_in.unwrap_or(0) as f64).max(ruler.left());
            let b = fx(tl.mark_out.unwrap_or(end) as f64).min(ruler.right());
            if b > a {
                painter.rect_filled(Rect::from_min_max(pos2(a, ruler.bottom() - 6.0), pos2(b, ruler.bottom())), 0.0, Color32::from_rgb(110, 110, 125));
                painter.rect_filled(Rect::from_min_max(pos2(a, content.top()), pos2(b, content.bottom())), 0.0, Color32::from_white_alpha(8));
            }
        }
        // split edit marks (video/audio in and out)
        for (i, m) in self.x.split_marks.iter().enumerate() {
            if let Some(f) = m {
                let x = fx(*f as f64);
                let col = if i < 2 { Color32::from_rgb(120, 170, 255) } else { Color32::from_rgb(120, 230, 150) };
                painter.text(pos2(x, ruler.bottom() - 6.0), Align2::CENTER_BOTTOM, ["V▸", "◂V", "A▸", "◂A"][i], FontId::proportional(9.0), col);
            }
        }
        // subtitles as a thin lane at the bottom of the ruler
        for s in tl.subtitles.iter().filter(|_| !self.x.hide_sub_lane) {
            let a = fx(s.start as f64).max(ruler.left());
            let b = fx(s.end as f64).min(ruler.right());
            if b > a {
                let r = Rect::from_min_max(pos2(a, ruler.bottom() - 4.0), pos2(b, ruler.bottom()));
                painter.rect_filled(r, 1.0, Color32::from_rgb(230, 200, 70));
            }
        }
        // markers on ruler
        for m in tl.markers.iter().filter(|m| !self.x.marker_hide.contains(&m.color)) {
            let x = fx(m.frame as f64);
            if x < ruler.left() - 10.0 || x > ruler.right() + 10.0 {
                continue;
            }
            let [r, g, b] = m.color.rgb();
            let col = Color32::from_rgb(r, g, b);
            if m.duration > 0 {
                // duration marker: a span on the ruler
                let xe = fx((m.frame + m.duration) as f64).min(ruler.right());
                painter.rect_filled(Rect::from_min_max(pos2(x.max(ruler.left()), ruler.top() + 12.0), pos2(xe, ruler.top() + 16.0)), 1.0, col.gamma_multiply(0.7));
            }
            let pts = vec![pos2(x - 5.0, ruler.top() + 12.0), pos2(x + 5.0, ruler.top() + 12.0), pos2(x + 5.0, ruler.top() + 18.0), pos2(x, ruler.bottom() - 1.0), pos2(x - 5.0, ruler.top() + 18.0)];
            painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
            if self.sel_marker == Some(m.frame) {
                painter.circle_stroke(pos2(x, ruler.top() + 16.0), 7.0, Stroke::new(1.0, Color32::WHITE));
            }
        }
        let rresp = ui.interact(ruler, ui.id().with((cfg.id, "ruler")), Sense::click_and_drag());
        if let Some(pp) = rresp.interact_pointer_pos() {
            if rresp.dragged() || rresp.clicked() || rresp.drag_started() {
                // marker hit?
                let hitm = tl.markers.iter().find(|m| (fx(m.frame as f64) - pp.x).abs() < 6.0 && pp.y > ruler.top() + 10.0).map(|m| m.frame);
                if rresp.double_clicked() {
                    if let Some(mf) = hitm {
                        if let Some(m) = tl.markers.iter().find(|m| m.frame == mf) {
                            self.dialog = Some(Dialog::Marker { frame: mf, clip: None, name: m.name.clone(), note: m.note.clone(), color: m.color });
                        }
                    }
                }
                if rresp.clicked() && hitm.is_some() {
                    self.sel_marker = hitm;
                }
                let mut fr = xf(pp.x).round().max(0.0) as i64;
                if self.snapping && !rresp.dragged() {
                    if let Some(m) = hitm {
                        fr = m;
                    }
                }
                self.seek(fr);
            }
        }
        rresp.context_menu(|ui| {
            if ui.button("Marker hier hinzufügen").clicked() {
                self.queue.push(crate::actions::Action::AddMarker);
                ui.close();
            }
            if ui.button("In-Punkt setzen").clicked() {
                self.queue.push(crate::actions::Action::MarkIn);
                ui.close();
            }
            if ui.button("Out-Punkt setzen").clicked() {
                self.queue.push(crate::actions::Action::MarkOut);
                ui.close();
            }
            if ui.button("In/Out löschen").clicked() {
                self.queue.push(crate::actions::Action::ClearInOut);
                ui.close();
            }
            if ui.button("Alle Marker löschen").clicked() {
                self.tlm().markers.clear();
                self.label("Marker löschen");
                ui.close();
            }
        });
        // ---------------------------------------------------------------- rows background & headers
        let hp = ui.painter_at(header);
        hp.rect_filled(header, 0.0, Color32::from_rgb(32, 32, 36));
        let cp = ui.painter_at(content);
        for row in &rows {
            let rr = Rect::from_min_max(pos2(content.left(), row.top), pos2(content.right(), row.top + row.h));
            if rr.bottom() < content.top() || rr.top() > content.bottom() {
                continue;
            }
            let track = tl.track(row.kind, row.ti).unwrap();
            let bg = if row.ti % 2 == 0 { Color32::from_rgb(28, 28, 31) } else { Color32::from_rgb(31, 31, 34) };
            cp.rect_filled(rr, 0.0, bg);
            if track.locked {
                cp.rect_filled(rr, 0.0, Color32::from_rgba_unmultiplied(60, 30, 30, 40));
            }
            self.track_header(ui, &hp, header, row.kind, row.ti, row.top, row.h, cfg);
        }
        if cfg.video && cfg.audio {
            cp.line_segment([pos2(content.left(), divider + 1.0), pos2(content.right(), divider + 1.0)], Stroke::new(2.0, Color32::from_rgb(12, 12, 14)));
            hp.line_segment([pos2(header.left(), divider + 1.0), pos2(header.right(), divider + 1.0)], Stroke::new(2.0, Color32::from_rgb(12, 12, 14)));
        }
        // ---------------------------------------------------------------- clips
        let row_of = |kind: TrackKind, ti: usize| rows.iter().find(|r| r.kind == kind && r.ti == ti).cloned();
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut hover_hit: Option<Hit> = None;
        let hit_at = |p: egui::Pos2| -> Option<Hit> {
            for row in &rows {
                if p.y < row.top || p.y > row.top + row.h {
                    continue;
                }
                let track = tl.track(row.kind, row.ti)?;
                for c in &track.clips {
                    let x0 = fx(c.start as f64);
                    let x1 = fx(c.end() as f64);
                    if p.x < x0 - 4.0 || p.x > x1 + 4.0 {
                        continue;
                    }
                    let w = x1 - x0;
                    let edge = (6.0f32).min(w / 4.0);
                    let top = p.y - row.top;
                    let zone = if top < 8.0 && p.x >= x0 + c.fade_in as f32 * ppf - 5.0 && p.x <= x0 + c.fade_in as f32 * ppf + 5.0 && w > 30.0 {
                        Zone::FadeIn
                    } else if top < 8.0 && p.x >= x1 - c.fade_out as f32 * ppf - 5.0 && p.x <= x1 - c.fade_out as f32 * ppf + 5.0 && w > 30.0 {
                        Zone::FadeOut
                    } else if c.transition_in.as_ref().is_some_and(|t| (p.x - (x0 + t.frames as f32 * ppf)).abs() < 4.0) && top > row.h - 14.0 {
                        Zone::TransIn
                    } else if c.transition_out.as_ref().is_some_and(|t| (p.x - (x1 - t.frames as f32 * ppf)).abs() < 4.0) && top > row.h - 14.0 {
                        Zone::TransOut
                    } else if p.x <= x0 + edge {
                        Zone::Left
                    } else if p.x >= x1 - edge {
                        Zone::Right
                    } else if row.kind == TrackKind::Audio && {
                        let vy = row.top + row.h * (1.0 - db_to_y(c.value_rel(KeyParam::Volume, xf(p.x) - c.start as f64)));
                        (p.y - vy).abs() < 3.0
                    } {
                        Zone::Volume
                    } else {
                        Zone::Body
                    };
                    if p.x < x0 || p.x > x1 {
                        if !(zone == Zone::Left || zone == Zone::Right) {
                            continue;
                        }
                    }
                    return Some(Hit { kind: row.kind, ti: row.ti, id: c.id, zone });
                }
            }
            None
        };
        if let Some(p) = pointer {
            if content.contains(p) {
                hover_hit = hit_at(p);
            }
        }
        let thumbs = self.prefs.show_thumbs;
        let waves = self.prefs.show_waveforms;
        for row in &rows {
            if row.top + row.h < content.top() || row.top > content.bottom() {
                continue;
            }
            let track = tl.track(row.kind, row.ti).unwrap();
            for c in &track.clips {
                let x0 = fx(c.start as f64);
                let x1 = fx(c.end() as f64);
                if x1 < content.left() || x0 > content.right() {
                    continue;
                }
                let r = Rect::from_min_max(pos2(x0, row.top + 1.0), pos2(x1.max(x0 + 1.0), row.top + row.h - 1.0));
                let m = self.project.media(c.media).cloned();
                let base = if c.color == ClipColor::None {
                    match row.kind {
                        TrackKind::Video => match m.as_ref().map(|m| m.kind) {
                            Some(MediaKind::Title) => [120, 80, 160],
                            Some(MediaKind::Generator) => [40, 130, 140],
                            Some(MediaKind::Compound) => [110, 120, 50],
                            _ => [52, 96, 150],
                        },
                        TrackKind::Audio => [40, 120, 80],
                    }
                } else {
                    c.color.rgb()
                };
                let selected = self.sel.contains(&c.id);
                let fill = if !c.enabled || !track.enabled { Color32::from_gray(60) } else if selected { darker(base, 0.95) } else { darker(base, 0.7) };
                cp.rect_filled(r, 2.0, fill);
                // thumbnail
                if row.kind == TrackKind::Video && thumbs && self.x.thumb_mode > 0 && r.width() > 40.0 && row.h > 26.0 {
                    if let Some(m) = &m {
                        if let Some(t) = self.thumb(ui.ctx(), m) {
                            let tw = ((row.h - 16.0) * 16.0 / 9.0).min(r.width() * 0.4);
                            let tmode = self.x.thumb_mode;
                            if tmode == 3 {
                                // film strip: thumbnails across the whole clip
                                let mut xx = r.left() + 2.0;
                                while xx + tw * 0.5 < r.right() {
                                    if xx + tw > content.left() && xx < content.right() {
                                        let tr = Rect::from_min_size(pos2(xx, r.top() + 14.0), vec2(tw.min(r.right() - xx - 1.0), row.h - 17.0));
                                        cp.image(t, tr, Rect::from_min_max(pos2(0.0, 0.0), pos2(tr.width() / tw, 1.0)), Color32::WHITE);
                                    }
                                    xx += tw + 1.0;
                                }
                            }
                            let tr = Rect::from_min_size(pos2(r.left() + 2.0, r.top() + 14.0), vec2(tw, row.h - 17.0));
                            if tmode != 3 {
                                cp.image(t, tr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                            }
                            if tmode == 2 && r.width() > tw * 2.5 {
                                let tr2 = Rect::from_min_size(pos2(r.right() - tw - 2.0, r.top() + 14.0), vec2(tw, row.h - 17.0));
                                cp.image(t, tr2, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                            }
                        }
                    }
                }
                // waveform
                if row.kind == TrackKind::Audio && waves {
                    if let Some(m) = &m {
                        if m.kind == MediaKind::Compound && m.has_audio && self.audio_cache.get(m).is_none() {
                            crate::audio::compound_buf(&self.project, m, &self.audio_cache, false, 0);
                        }
                        if let Some(buf) = self.audio_cache.get(m) {
                            let wr = Rect::from_min_max(pos2(r.left(), r.top() + 12.0), r.max);
                            let mid = wr.center().y;
                            let gain = crate::audio::db_to_gain(c.volume_db) * self.x.wave_zoom;
                            let x_start = wr.left().max(content.left()) as i32;
                            let x_end = wr.right().min(content.right()) as i32;
                            let wcol = Color32::from_rgb(140, 230, 170).gamma_multiply(if c.enabled { 0.9 } else { 0.4 });
                            for x in x_start..x_end {
                                let fa = xf(x as f32);
                                let fb = xf(x as f32 + 1.0);
                                let sa = c.source_in + c.src_offset(fa - c.start as f64, fps);
                                let sb = c.source_in + c.src_offset(fb - c.start as f64, fps);
                                let ia = ((sa * 100.0) as usize).min(buf.peaks.len());
                                let ib = ((sb * 100.0) as usize).max(ia + 1).min(buf.peaks.len());
                                if ia >= ib {
                                    continue;
                                }
                                let v = buf.peaks[ia..ib].iter().cloned().fold(0.0, f32::max) * gain;
                                let hh = (v.min(1.0) * wr.height() * 0.5).max(0.5);
                                cp.line_segment([pos2(x as f32, mid - hh), pos2(x as f32, mid + hh)], Stroke::new(1.0, wcol));
                            }
                        }
                    }
                    // volume line (with keyframes)
                    if !self.x.hide_gain_line {
                    let hl = hover_hit.is_some_and(|h| h.id == c.id && h.zone == Zone::Volume);
                    let vcol = Color32::from_rgba_unmultiplied(255, 255, 255, if hl { 220 } else { 90 });
                    let vy_at = |x: f32| row.top + row.h * (1.0 - db_to_y(c.value_rel(KeyParam::Volume, xf(x) - c.start as f64)));
                    if c.is_animated(KeyParam::Volume) {
                        let xa = r.left().max(content.left());
                        let xb = r.right().min(content.right());
                        let mut pts = vec![];
                        let mut x = xa;
                        while x < xb {
                            pts.push(pos2(x, vy_at(x)));
                            x += 3.0;
                        }
                        pts.push(pos2(xb, vy_at(xb)));
                        cp.add(egui::Shape::line(pts, Stroke::new(if hl { 2.0 } else { 1.2 }, vcol)));
                        for k in c.keys_of(KeyParam::Volume) {
                            let kx = fx((c.start + k.frame) as f64);
                            let ky = row.top + row.h * (1.0 - db_to_y(k.value));
                            cp.circle_filled(pos2(kx, ky), 3.5, ACCENT);
                            cp.circle_stroke(pos2(kx, ky), 3.5, Stroke::new(1.0, Color32::WHITE));
                        }
                    } else {
                        let vy = vy_at(r.left());
                        cp.line_segment([pos2(r.left(), vy), pos2(r.right(), vy)], Stroke::new(if hl { 2.0 } else { 1.0 }, vcol));
                    }
                    if hl {
                        if let Some(pp) = pointer {
                            let db = c.value_rel(KeyParam::Volume, xf(pp.x) - c.start as f64);
                            cp.text(pos2(pp.x + 8.0, vy_at(pp.x) - 2.0), Align2::LEFT_BOTTOM, format!("{:+.1} dB  (Alt+Klick: Keyframe)", db), FontId::proportional(10.0), Color32::WHITE);
                        }
                    }
                    }
                }
                // keyframe markers of video clips
                let kf_mode = self.x.kf_mode;
                let kf_ok = move |p: KeyParam| match kf_mode {
                    1 => !matches!(p, KeyParam::Volume | KeyParam::Opacity),
                    2 => p == KeyParam::Opacity,
                    3 => false,
                    _ => p != KeyParam::Volume,
                };
                if row.kind == TrackKind::Video && c.keys.iter().any(|k| kf_ok(k.param)) {
                    let mut seen = std::collections::BTreeSet::new();
                    for k in c.keys.iter().filter(|k| kf_ok(k.param)) {
                        seen.insert(k.frame);
                    }
                    for f in seen {
                        let kx = fx((c.start + f) as f64);
                        let ky = r.bottom() - 5.0;
                        cp.add(egui::Shape::convex_polygon(vec![pos2(kx, ky - 4.0), pos2(kx + 4.0, ky), pos2(kx, ky + 4.0), pos2(kx - 4.0, ky)], ACCENT, Stroke::new(1.0, Color32::BLACK)));
                    }
                }
                // fades
                if c.fade_in > 0 {
                    let fxp = x0 + c.fade_in as f32 * ppf;
                    cp.add(egui::Shape::convex_polygon(vec![pos2(x0, r.top()), pos2(fxp, r.top()), pos2(x0, r.bottom())], Color32::from_black_alpha(90), Stroke::NONE));
                }
                if c.fade_out > 0 {
                    let fxp = x1 - c.fade_out as f32 * ppf;
                    cp.add(egui::Shape::convex_polygon(vec![pos2(fxp, r.top()), pos2(x1, r.top()), pos2(x1, r.bottom())], Color32::from_black_alpha(90), Stroke::NONE));
                }
                if let Some(h) = hover_hit.filter(|h| h.id == c.id) {
                    if r.width() > 30.0 {
                        let a = pos2(x0 + c.fade_in as f32 * ppf, r.top() + 3.0);
                        let b = pos2(x1 - c.fade_out as f32 * ppf, r.top() + 3.0);
                        cp.circle_filled(a, if h.zone == Zone::FadeIn { 4.0 } else { 2.5 }, Color32::WHITE);
                        cp.circle_filled(b, if h.zone == Zone::FadeOut { 4.0 } else { 2.5 }, Color32::WHITE);
                    }
                }
                // transitions
                for (tr, at_start) in [(&c.transition_in, true), (&c.transition_out, false)] {
                    if let Some(t) = tr {
                        let w = t.frames as f32 * ppf;
                        let trr = if at_start {
                            Rect::from_min_max(pos2(x0, r.bottom() - 14.0), pos2(x0 + w, r.bottom()))
                        } else {
                            Rect::from_min_max(pos2(x1 - w, r.bottom() - 14.0), pos2(x1, r.bottom()))
                        };
                        cp.rect_filled(trr, 2.0, Color32::from_rgba_unmultiplied(220, 220, 230, 150));
                        cp.line_segment([trr.left_bottom(), trr.right_top()], Stroke::new(1.0, Color32::from_gray(40)));
                        if trr.width() > 50.0 {
                            cp.text(trr.center(), Align2::CENTER_CENTER, t.kind.name(), FontId::proportional(9.0), Color32::from_gray(20));
                        }
                    }
                }
                // handles: unused source media before/after the clip
                if self.x.show_handles && r.width() > 16.0 {
                    if let Some(mm) = m.as_ref().filter(|mm| matches!(mm.kind, MediaKind::Video | MediaKind::Audio)) {
                        let head = (c.source_in * fps / c.speed.abs().max(0.01)) as i64;
                        let tail = (((mm.duration - c.source_in) * fps / c.speed.abs().max(0.01)) as i64 - c.duration).max(0);
                        let hc = Color32::from_rgba_unmultiplied(255, 255, 255, 120);
                        cp.text(pos2(x0 + 3.0, r.bottom() - 2.0), Align2::LEFT_BOTTOM, format!("◂{head}"), FontId::proportional(9.0), hc);
                        cp.text(pos2(x1 - 3.0, r.bottom() - 2.0), Align2::RIGHT_BOTTOM, format!("{tail}▸"), FontId::proportional(9.0), hc);
                    }
                }
                // duplicate frames: same source used more than once in the timeline
                if self.x.show_dup_frames && row.kind == TrackKind::Video {
                    let my = (c.source_in, c.source_in + c.source_len(fps));
                    let dup = self.tl().video.iter().flat_map(|t| t.clips.iter()).any(|o| o.id != c.id && o.media == c.media && o.source_in < my.1 && o.source_in + o.source_len(fps) > my.0);
                    if dup {
                        cp.rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - 3.0), r.max), 0.0, Color32::from_rgb(230, 60, 60));
                    }
                }
                // flags of the clip
                let fl: Vec<ClipColor> = c.ext.flags.iter().cloned().filter(|f| !self.x.flag_hide.contains(f)).collect();
                for (i, f) in fl.iter().enumerate() {
                    let [rr, gg, bb] = f.rgb();
                    let fxp = r.right() - 8.0 - i as f32 * 9.0;
                    if fxp > r.left() + 8.0 {
                        cp.text(pos2(fxp, r.top() + 1.0), Align2::CENTER_TOP, "⚑", FontId::proportional(10.0), Color32::from_rgb(rr, gg, bb));
                    }
                }
                // label
                let mut name = if self.x.show_filenames {
                    m.as_ref().map(|mm| std::path::Path::new(&mm.path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| mm.name.clone())).unwrap_or_else(|| c.name.clone())
                } else {
                    c.name.clone()
                };
                if self.x.show_sync_names && row.kind == TrackKind::Audio {
                    if let Some(l) = c.link.and_then(|l| self.tl().clip(l)) {
                        name = format!("{name} ⇄ {}", l.name);
                    }
                }
                if self.x.thumb_info == 1 {
                    name += &format!("  {}", fmt_tc(c.duration, fps));
                }
                if m.as_ref().is_some_and(|m| m.multicam) {
                    name = format!("W{} · {}", c.angle + 1, name);
                }
                if (c.speed - 1.0).abs() > 1e-3 {
                    name += &format!(" ({:.0} %)", c.speed * 100.0);
                }
                if c.freeze {
                    name += " ❄";
                }
                if c.reverse {
                    name += " ⟲";
                }
                if !c.fx.is_empty() || !c.comp.is_trivial() {
                    name = format!("✦ {name}");
                }
                if !c.grade.is_identity() {
                    name = format!("◐ {name}");
                }
                if c.flagged {
                    name = format!("⚑ {name}");
                }
                if r.width() > 24.0 && self.x.thumb_info != 2 {
                    let pr = cp.with_clip_rect(r.intersect(content));
                    pr.text(pos2(r.left().max(content.left()) + 4.0, r.top() + 2.0), Align2::LEFT_TOP, name, FontId::proportional(11.0), Color32::from_gray(235));
                }
                // clip markers
                for mk in c.markers.iter().filter(|mk| !self.x.marker_hide.contains(&mk.color)) {
                    let x = fx((c.start + mk.frame) as f64);
                    let [rr, gg, bb] = mk.color.rgb();
                    cp.add(egui::Shape::convex_polygon(vec![pos2(x - 4.0, r.top()), pos2(x + 4.0, r.top()), pos2(x, r.top() + 6.0)], Color32::from_rgb(rr, gg, bb), Stroke::NONE));
                }
                let border = if selected { Stroke::new(2.0, ACCENT) } else { Stroke::new(1.0, Color32::from_black_alpha(140)) };
                cp.rect_stroke(r, 2.0, border, egui::StrokeKind::Inside);
                if let Some(h) = hover_hit.filter(|h| h.id == c.id) {
                    match h.zone {
                        Zone::Left => {
                            cp.line_segment([pos2(x0 + 1.0, r.top()), pos2(x0 + 1.0, r.bottom())], Stroke::new(3.0, if self.tool == Tool::Trim { Color32::YELLOW } else { ACCENT }));
                        }
                        Zone::Right => {
                            cp.line_segment([pos2(x1 - 1.0, r.top()), pos2(x1 - 1.0, r.bottom())], Stroke::new(3.0, if self.tool == Tool::Trim { Color32::YELLOW } else { ACCENT }));
                        }
                        _ => {}
                    }
                }
            }
        }
        // ---------------------------------------------------------------- interaction
        let resp = ui.interact(content, ui.id().with((cfg.id, "content")), Sense::click_and_drag());
        if cfg.edit {
            if let Some(h) = hover_hit {
                let icon = match (self.tool, h.zone) {
                    (Tool::Blade, _) => egui::CursorIcon::Crosshair,
                    (_, Zone::Left) | (_, Zone::Right) | (_, Zone::TransIn) | (_, Zone::TransOut) => egui::CursorIcon::ResizeHorizontal,
                    (_, Zone::FadeIn) | (_, Zone::FadeOut) => egui::CursorIcon::ResizeHorizontal,
                    (_, Zone::Volume) => egui::CursorIcon::ResizeVertical,
                    (Tool::Dynamic, Zone::Body) => egui::CursorIcon::ResizeColumn,
                    _ => egui::CursorIcon::Grab,
                };
                ui.ctx().set_cursor_icon(icon);
            } else if self.tool == Tool::Blade && resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }
        let modifiers = ui.input(|i| i.modifiers);
        // blade preview line
        if self.tool == Tool::Blade && cfg.edit {
            if let (Some(p), Some(_)) = (pointer, hover_hit) {
                cp.line_segment([pos2(p.x, content.top()), pos2(p.x, content.bottom())], Stroke::new(1.0, Color32::from_rgb(255, 80, 80)));
            }
        }
        let snap_targets = |exclude: &HashSet<Id>| -> Vec<i64> {
            let mut v = vec![0, tl.playhead];
            for c in tl.all_clips() {
                if !exclude.contains(&c.id) {
                    v.push(c.start);
                    v.push(c.end());
                }
            }
            v.extend(tl.markers.iter().map(|m| m.frame));
            if let Some(i) = tl.mark_in {
                v.push(i);
            }
            if let Some(o) = tl.mark_out {
                v.push(o);
            }
            v
        };
        let snap_px = 8.0 / ppf;
        let snap_to = |f: f64, targets: &[i64]| -> (f64, Option<i64>) {
            let mut best = None;
            let mut bd = snap_px as f64;
            for t in targets {
                let d = (*t as f64 - f).abs();
                if d < bd {
                    bd = d;
                    best = Some(*t);
                }
            }
            match best {
                Some(b) => (b as f64, Some(b)),
                None => (f, None),
            }
        };
        let mut snap_line: Option<i64> = None;
        if cfg.edit && resp.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(content.center());
            let mut h = if self.x.range_tool { None } else { hit_at(origin) };
            let gf = xf(origin.x).round() as i64;
            // focus mode: the lower half of a clip trims its nearer edge
            if self.x.focus_tool {
                if let Some(hh) = h.as_mut().filter(|hh| hh.zone == Zone::Body) {
                    if let Some(row) = rows.iter().find(|r| r.kind == hh.kind && r.ti == hh.ti) {
                        if origin.y > row.top + row.h * 0.5 {
                            if let Some(c) = tl.clip(hh.id) {
                                hh.zone = if gf - c.start < c.end() - gf { Zone::Left } else { Zone::Right };
                            }
                        }
                    }
                }
            }
            match (h, self.tool) {
                (Some(h), Tool::Blade) => {
                    let _ = h;
                    self.drag = Drag::None;
                }
                (Some(h), _) if tl.track(h.kind, h.ti).is_some_and(|t| t.locked) => {
                    self.notify("Spur ist gesperrt");
                }
                (Some(h), tool) => {
                    let c = tl.clip(h.id).cloned().unwrap();
                    match h.zone {
                        Zone::FadeIn | Zone::FadeOut => self.drag = Drag::Fade { id: h.id, left: h.zone == Zone::FadeIn },
                        Zone::TransIn | Zone::TransOut => self.drag = Drag::TransLen { id: h.id, out: h.zone == Zone::TransOut },
                        Zone::Volume => {
                            // Alt+click on the volume line adds a keyframe; an existing keyframe near the pointer is grabbed
                            let rel = (gf - c.start).clamp(0, c.duration - 1);
                            let near = c.keys_of(KeyParam::Volume).iter().map(|k| k.frame).find(|f| ((f - rel) as f32 * ppf).abs() < 6.0);
                            let alt = ui.input(|i| i.modifiers.alt);
                            let key = if let Some(f) = near {
                                Some(f)
                            } else if alt {
                                let v = c.value_rel(KeyParam::Volume, rel as f64);
                                if let Some(cm) = self.tlm().clip_mut(h.id) {
                                    if !cm.is_animated(KeyParam::Volume) {
                                        cm.set_base_value(KeyParam::Volume, v);
                                    }
                                    cm.set_key(KeyParam::Volume, rel, v);
                                }
                                self.notify("Lautstärke-Keyframe gesetzt");
                                Some(rel)
                            } else {
                                None
                            };
                            self.drag = Drag::Volume { id: h.id, orig: c.volume_db, key };
                        }
                        Zone::Left | Zone::Right => {
                            let left = h.zone == Zone::Left;
                            let ripple = tool == Tool::Trim;
                            let pivot = if left { c.start } else { c.end() };
                            let roll: Vec<Clip> = if tool == Tool::Dynamic {
                                let t = tl.track(h.kind, h.ti).unwrap();
                                t.clips.iter().filter(|o| if left { o.end() == c.start } else { o.start == c.end() }).cloned().collect()
                            } else {
                                vec![]
                            };
                            let others: Vec<(Id, i64)> = if ripple {
                                tl.video
                                    .iter()
                                    .chain(tl.audio.iter())
                                    .filter(|t| !t.locked)
                                    .flat_map(|t| t.clips.iter())
                                    .filter(|o| o.id != c.id && o.start >= pivot && !(c.link.is_some() && o.link == c.link))
                                    .map(|o| (o.id, o.start))
                                    .collect()
                            } else {
                                vec![]
                            };
                            let linked: Vec<Clip> = if self.linked_sel { c.link.map(|l| tl.all_clips().filter(|o| o.link == Some(l) && o.id != c.id).cloned().collect()).unwrap_or_default() } else { vec![] };
                            self.drag = Drag::Trim { id: h.id, left, ripple, orig: c.clone(), others, linked, roll };
                            if !self.sel.contains(&h.id) {
                                self.select_clip(h.id, false);
                            }
                        }
                        Zone::Body => {
                            if tool == Tool::Dynamic {
                                // slip
                                self.drag = Drag::Trim { id: h.id, left: false, ripple: false, orig: c.clone(), others: vec![(u64::MAX, gf)], linked: vec![], roll: vec![] };
                            } else {
                                if !self.sel.contains(&h.id) {
                                    self.select_clip(h.id, modifiers.command || modifiers.shift);
                                }
                                let orig: Vec<(Id, i64, TrackKind, usize)> = tl
                                    .video
                                    .iter()
                                    .enumerate()
                                    .map(|(i, t)| (TrackKind::Video, i, t))
                                    .chain(tl.audio.iter().enumerate().map(|(i, t)| (TrackKind::Audio, i, t)))
                                    .filter(|(_, _, t)| !t.locked)
                                    .flat_map(|(k, i, t)| t.clips.iter().filter(|c| self.sel.contains(&c.id)).map(move |c| (c.id, c.start, k, i)))
                                    .collect();
                                self.drag = Drag::Move { grab: gf, track_kind: h.kind, grab_track: h.ti, orig, delta: 0, tdelta: 0 };
                            }
                        }
                    }
                }
                (None, _) => {
                    self.drag = Drag::Rubber { origin, add: modifiers.command || modifiers.shift };
                }
            }
        }
        if cfg.edit && resp.dragged() {
            if let Some(pp) = resp.interact_pointer_pos() {
                let cur = xf(pp.x);
                let drag = self.drag.clone();
                match drag {
                    Drag::Move { grab, track_kind, grab_track, orig, .. } => {
                        let ids: HashSet<Id> = orig.iter().map(|o| o.0).collect();
                        let mut delta = (cur.round() as i64) - grab;
                        if self.snapping {
                            let targets = snap_targets(&ids);
                            let mut best: Option<(i64, i64)> = None;
                            for (id, s, _, _) in &orig {
                                let c = tl.clip(*id).unwrap();
                                for edge in [*s + delta, *s + delta + c.duration] {
                                    let (sn, hit) = snap_to(edge as f64, &targets);
                                    if let Some(hf) = hit {
                                        let d = sn as i64 - edge;
                                        if best.is_none_or(|b| d.abs() < b.0.abs()) {
                                            best = Some((d, hf));
                                        }
                                    }
                                }
                            }
                            if let Some((d, hf)) = best {
                                delta += d;
                                snap_line = Some(hf);
                            }
                        }
                        let minstart = orig.iter().map(|o| o.1).min().unwrap_or(0);
                        if minstart + delta < 0 {
                            delta = -minstart;
                        }
                        // track delta
                        let mut tdelta = 0i64;
                        if let Some(row) = rows.iter().find(|r| pp.y >= r.top && pp.y <= r.top + r.h && r.kind == track_kind) {
                            tdelta = row.ti as i64 - grab_track as i64;
                        }
                        let nk = tl.tracks(track_kind).len() as i64;
                        let minti = orig.iter().filter(|o| o.2 == track_kind).map(|o| o.3 as i64).min().unwrap_or(0);
                        let maxti = orig.iter().filter(|o| o.2 == track_kind).map(|o| o.3 as i64).max().unwrap_or(0);
                        tdelta = tdelta.clamp(-minti, nk - 1 - maxti);
                        // apply live
                        let tlm = self.tlm();
                        for (id, s, k, ti) in &orig {
                            let nti = if *k == track_kind { (*ti as i64 + tdelta) as usize } else { *ti };
                            if let Some((ck, cti, ci)) = tlm.find_clip(*id) {
                                let mut c = tlm.tracks_mut(ck)[cti].clips.remove(ci);
                                c.start = s + delta;
                                if tlm.tracks(*k)[nti].locked {
                                    c.start = *s;
                                    tlm.tracks_mut(ck)[cti].clips.push(c);
                                } else {
                                    tlm.tracks_mut(*k)[nti].clips.push(c);
                                }
                            }
                        }
                        if let Drag::Move { delta: d, tdelta: td, .. } = &mut self.drag {
                            *d = delta;
                            *td = tdelta;
                        }
                    }
                    Drag::Trim { id, left, ripple, orig, others, linked, roll: roll_clips } => {
                        let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pp);
                        let mut d = (cur - xf(origin.x)).round() as i64;
                        let media = self.project.media(orig.media).cloned();
                        let still = media.as_ref().is_none_or(|m| m.is_still() || m.kind == MediaKind::Compound && false);
                        let mdur = media.as_ref().map(|m| m.duration).unwrap_or(0.0);
                        let slip = others.first().is_some_and(|o| o.0 == u64::MAX);
                        if slip {
                            // slip source content
                            let mut ns = orig.source_in - d as f64 / fps * orig.speed;
                            if !still {
                                ns = ns.clamp(0.0, (mdur - orig.source_len(fps)).max(0.0));
                            } else {
                                ns = ns.max(0.0);
                            }
                            if let Some(c) = self.tlm().clip_mut(id) {
                                c.source_in = ns;
                            }
                        } else {
                            if self.snapping {
                                let mut ex = HashSet::new();
                                ex.insert(id);
                                let targets = snap_targets(&ex);
                                let edge = if left { orig.start + d } else { orig.end() + d };
                                let (sn, hit) = snap_to(edge as f64, &targets);
                                if hit.is_some() {
                                    d = sn as i64 - if left { orig.start } else { orig.end() };
                                    snap_line = hit;
                                }
                            }
                            let track = tl.track(tl.find_clip(id).map(|x| x.0).unwrap_or(TrackKind::Video), tl.find_clip(id).map(|x| x.1).unwrap_or(0));
                            let roll = !roll_clips.is_empty();
                            // limits
                            if left {
                                let max_d = orig.duration - 1;
                                let min_d = if still { -orig.start.max(0) } else { -((orig.source_in * fps / orig.speed).floor() as i64) };
                                let min_d = if ripple { min_d } else { min_d.max(-orig.start) };
                                let mut lo = min_d;
                                if !ripple && !roll {
                                    if let Some(t) = track {
                                        let prev_end = t.clips.iter().filter(|o| o.end() <= orig.start && o.id != id).map(|o| o.end()).max().unwrap_or(0);
                                        lo = lo.max(prev_end - orig.start);
                                    }
                                }
                                if roll {
                                    for o in &roll_clips {
                                        lo = lo.max(-(o.duration - 1));
                                    }
                                }
                                d = d.clamp(lo, max_d);
                            } else {
                                let min_d = -(orig.duration - 1);
                                let max_d = if still { i64::MAX / 4 } else { ((mdur - orig.source_in - orig.source_len(fps)) * fps / orig.speed).floor() as i64 };
                                let mut hi = max_d;
                                if !ripple && !roll {
                                    if let Some(t) = track {
                                        if let Some(next) = t.clips.iter().filter(|o| o.start >= orig.end() && o.id != id).map(|o| o.start).min() {
                                            hi = hi.min(next - orig.end());
                                        }
                                    }
                                }
                                if roll {
                                    for o in &roll_clips {
                                        hi = hi.min(o.duration - 1);
                                    }
                                }
                                d = d.clamp(min_d, hi.max(min_d));
                            }
                            let apply = |c: &mut Clip, o: &Clip| {
                                *c = o.clone();
                                if left {
                                    if d >= 0 {
                                        edit_ops::trim_head(c, d, fps);
                                    } else {
                                        c.start += d;
                                        c.duration -= d;
                                        if !c.reverse {
                                            c.source_in = (c.source_in + c.src_offset(d as f64, fps)).max(0.0);
                                        }
                                    }
                                    if ripple {
                                        c.start = o.start;
                                    }
                                } else if d <= 0 {
                                    edit_ops::trim_tail(c, -d, fps);
                                } else {
                                    c.duration += d;
                                    if c.reverse {
                                        c.source_in = (c.source_in - d as f64 / fps * c.speed).max(0.0);
                                    }
                                }
                            };
                            let tlm = self.tlm();
                            if let Some(c) = tlm.clip_mut(id) {
                                apply(c, &orig);
                            }
                            for l in &linked {
                                if let Some(c) = tlm.clip_mut(l.id) {
                                    apply(c, l);
                                }
                            }
                            if ripple {
                                let shift = if left { -d } else { d };
                                for (oid, s) in &others {
                                    if let Some(c) = tlm.clip_mut(*oid) {
                                        c.start = s + shift;
                                    }
                                }
                            } else if roll {
                                for o in &roll_clips {
                                    if let Some(c) = tlm.clip_mut(o.id) {
                                        *c = o.clone();
                                        if left {
                                            // neighbour on the left: change its end
                                            if d < 0 {
                                                edit_ops::trim_tail(c, -d, fps);
                                            } else {
                                                c.duration += d;
                                            }
                                        } else if d > 0 {
                                            edit_ops::trim_head(c, d, fps);
                                        } else {
                                            c.start += d;
                                            c.duration -= d;
                                            c.source_in = (c.source_in + c.src_offset(d as f64, fps)).max(0.0);
                                        }
                                    }
                                }
                                // update roll originals only once: store new state at end of drag
                            }
                        }
                    }
                    Drag::Fade { id, left } => {
                        if let Some(c) = self.tlm().clip_mut(id) {
                            let f = cur.round() as i64;
                            if left {
                                c.fade_in = (f - c.start).clamp(0, c.duration);
                            } else {
                                c.fade_out = (c.end() - f).clamp(0, c.duration);
                            }
                        }
                    }
                    Drag::TransLen { id, out } => {
                        if let Some(c) = self.tlm().clip_mut(id) {
                            let f = cur.round() as i64;
                            let (cs, ce, cd) = (c.start, c.end(), c.duration);
                            if out {
                                if let Some(t) = &mut c.transition_out {
                                    t.frames = (ce - f).clamp(1, cd);
                                }
                            } else if let Some(t) = &mut c.transition_in {
                                t.frames = (f - cs).clamp(1, cd);
                            }
                        }
                    }
                    Drag::Volume { id, key, .. } => {
                        if let Some(row) = rows.iter().find(|r| tl.track(r.kind, r.ti).is_some_and(|t| t.clips.iter().any(|c| c.id == id))) {
                            let v = 1.0 - ((pp.y - row.top) / row.h).clamp(0.0, 1.0);
                            let db = (y_to_db(v) * 10.0).round() / 10.0;
                            if let Some(c) = self.tlm().clip_mut(id) {
                                match key {
                                    Some(f) => c.set_key(KeyParam::Volume, f, db),
                                    None if c.is_animated(KeyParam::Volume) => {
                                        // move the whole envelope
                                        let cur = c.value_rel(KeyParam::Volume, 0.0);
                                        for k in c.keys.iter_mut().filter(|k| k.param == KeyParam::Volume) {
                                            k.value += db - cur;
                                        }
                                    }
                                    None => c.volume_db = db,
                                }
                            }
                        }
                    }
                    Drag::Rubber { origin, .. } => {
                        let rr = Rect::from_two_pos(origin, pp);
                        cp.rect_filled(rr, 0.0, ACCENT.gamma_multiply(0.12));
                        cp.rect_stroke(rr, 0.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Middle);
                    }
                    _ => {}
                }
            }
        }
        if cfg.edit && resp.drag_stopped() {
            let drag = std::mem::replace(&mut self.drag, Drag::None);
            match drag {
                Drag::Move { orig, delta, tdelta, .. } => {
                    if delta != 0 || tdelta != 0 {
                        let ids: HashSet<Id> = orig.iter().map(|o| o.0).collect();
                        let mut next = self.project.next_id;
                        let mut idf = || {
                            next += 1;
                            next
                        };
                        edit_ops::commit_move(self.project.timeline_mut().unwrap(), &ids, fps, &mut idf);
                        self.project.next_id = next;
                        self.label("Clip verschieben");
                    }
                }
                Drag::Trim { ripple, .. } => self.label(if ripple { "Ripple-Trimmen" } else { "Trimmen" }),
                Drag::Fade { .. } => self.label("Blende"),
                Drag::TransLen { .. } => self.label("Übergangsdauer"),
                Drag::Volume { .. } => self.label("Clip-Lautstärke"),
                Drag::Rubber { origin, add } => {
                    if let Some(pp) = ui.input(|i| i.pointer.interact_pos()) {
                        let rr = Rect::from_two_pos(origin, pp);
                        if self.x.range_tool {
                            // range selection: sets In/Out to the dragged range
                            let a = xf(rr.left()).round().max(0.0) as i64;
                            let b = xf(rr.right()).round().max(0.0) as i64;
                            if b > a {
                                self.tlm().mark_in = Some(a);
                                self.tlm().mark_out = Some(b);
                                self.label("Auswahlbereich");
                                self.notify(format!("Bereich {} – {} markiert", fmt_tc(a + tl.start_tc, fps), fmt_tc(b + tl.start_tc, fps)));
                            }
                        }
                        if !add {
                            self.sel.clear();
                        }
                        for row in &rows {
                            let t = tl.track(row.kind, row.ti).unwrap();
                            for c in &t.clips {
                                let r = Rect::from_min_max(pos2(fx(c.start as f64), row.top), pos2(fx(c.end() as f64), row.top + row.h));
                                if r.intersects(rr) {
                                    self.sel.insert(c.id);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            self.tlm().sort_clips();
        }
        if cfg.edit && resp.clicked() {
            if let Some(pp) = resp.interact_pointer_pos() {
                let h = hit_at(pp);
                match (h, self.tool) {
                    (Some(h), Tool::Blade) => {
                        let mut f = xf(pp.x).round() as i64;
                        if self.snapping && (fx(tl.playhead as f64) - pp.x).abs() < 8.0 {
                            f = tl.playhead;
                        }
                        let mut only = HashSet::new();
                        only.insert(h.id);
                        if self.linked_sel {
                            if let Some(l) = tl.clip(h.id).and_then(|c| c.link) {
                                for c in tl.all_clips() {
                                    if c.link == Some(l) {
                                        only.insert(c.id);
                                    }
                                }
                            }
                        }
                        let mut next = self.project.next_id;
                        let mut idf = || {
                            next += 1;
                            next
                        };
                        let n = edit_ops::split_at(self.project.timeline_mut().unwrap(), f, fps, &mut idf, Some(&only));
                        self.project.next_id = next;
                        if n > 0 {
                            self.label("Klinge");
                        }
                    }
                    (Some(h), _) if h.zone == Zone::Volume && modifiers.alt => {
                        let f = xf(pp.x).round() as i64;
                        if let Some(c) = self.tlm().clip_mut(h.id) {
                            let rel = (f - c.start).clamp(0, c.duration - 1);
                            let v = c.value_rel(KeyParam::Volume, rel as f64);
                            if let Some(i) = c.key_at(KeyParam::Volume, rel) {
                                c.keys.remove(i);
                            } else {
                                if !c.is_animated(KeyParam::Volume) {
                                    c.set_base_value(KeyParam::Volume, v);
                                }
                                c.set_key(KeyParam::Volume, rel, v);
                            }
                        }
                        self.label("Lautstärke-Keyframe");
                        self.notify("Lautstärke-Keyframe gesetzt/entfernt");
                    }
                    (Some(h), _) => {
                        self.select_clip(h.id, modifiers.command || modifiers.shift);
                        self.sel_marker = None;
                        if self.page == Page::Color || self.page == Page::Fx {
                            let c = tl.clip(h.id).unwrap();
                            if tl.playhead < c.start || tl.playhead >= c.end() {
                                self.seek(c.start);
                            }
                        }
                    }
                    (None, _) => {
                        self.sel.clear();
                        self.sel_marker = None;
                        if !cfg.fit || self.page == Page::Cut {
                            let f = xf(pp.x).round().max(0.0) as i64;
                            if self.page == Page::Cut || self.page == Page::Audio || self.page == Page::Deliver || self.page == Page::Color {
                                self.seek(f);
                            }
                        }
                    }
                }
            }
        }
        if !cfg.edit && (resp.clicked() || resp.dragged()) {
            if let Some(pp) = resp.interact_pointer_pos() {
                let f = xf(pp.x).round().max(0.0) as i64;
                self.seek(f);
            }
        }
        if resp.double_clicked() {
            if let Some(h) = resp.interact_pointer_pos().and_then(hit_at) {
                let c = tl.clip(h.id).cloned().unwrap();
                self.source.media = Some(c.media);
                self.source.pos = c.source_in;
                if self.page == Page::Edit {
                    self.show_source = true;
                }
                if self.page == Page::Edit || self.page == Page::Cut {
                    self.show_inspector = true;
                }
            }
        }
        if resp.secondary_clicked() {
            if let Some(pp) = resp.interact_pointer_pos() {
                if let Some(h) = hit_at(pp) {
                    if !self.sel.contains(&h.id) {
                        self.select_clip(h.id, false);
                    }
                    ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("ctxclip"), Some(h.id)));
                } else {
                    ui.ctx().memory_mut(|m| m.data.insert_temp::<Option<Id>>(egui::Id::new("ctxclip"), None));
                    let f = xf(pp.x).round().max(0.0) as i64;
                    let row = rows.iter().find(|r| pp.y >= r.top && pp.y <= r.top + r.h).map(|r| (r.kind, r.ti));
                    ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("ctxgap"), (f, row)));
                }
            }
        }
        if cfg.edit {
            resp.context_menu(|ui| self.clip_context_menu(ui));
        }
        // ---------------------------------------------------------------- drop from pool / library
        if cfg.edit {
            if let (Some(p), true) = (pointer, egui::DragAndDrop::has_any_payload(ui.ctx())) {
                if content.contains(p) {
                    let row = rows.iter().find(|r| p.y >= r.top && p.y <= r.top + r.h).cloned();
                    let mut f = xf(p.x).round().max(0.0) as i64;
                    if self.snapping {
                        let (sn, hit) = snap_to(f as f64, &snap_targets(&HashSet::new()));
                        if hit.is_some() {
                            f = sn as i64;
                        }
                    }
                    cp.line_segment([pos2(fx(f as f64), content.top()), pos2(fx(f as f64), content.bottom())], Stroke::new(2.0, ACCENT));
                    if let Some(r) = row {
                        cp.rect_stroke(Rect::from_min_max(pos2(content.left(), r.top), pos2(content.right(), r.top + r.h)), 0.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
                    }
                    if ui.input(|i| i.pointer.any_released()) {
                        if let Some(item) = egui::DragAndDrop::take_payload::<DragItem>(ui.ctx()) {
                            self.drop_item((*item).clone(), f, row.map(|r| (r.kind, r.ti)), hit_at(p).map(|h| h.id));
                        }
                    }
                }
            }
        }
        // ---------------------------------------------------------------- wheel / zoom / scroll
        if ui.rect_contains_pointer(full) && !cfg.fit {
            let (zoom, scroll_d, shift) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta, i.modifiers.shift));
            if zoom != 1.0 {
                let at_mouse = !self.prefs.x.zoom_at_mouse_off;
                let ptr = if at_mouse { pointer } else { None };
                let anchor = ptr.map(|p| xf(p.x)).unwrap_or(tl.playhead as f64);
                let ax = ptr.map(|p| p.x).unwrap_or_else(|| fx(tl.playhead as f64).clamp(content.left(), content.right()));
                view.ppf = (view.ppf * zoom).clamp(0.002, 60.0);
                view.scroll = (anchor - ((ax - content.left()) / view.ppf) as f64) as f32;
            } else if scroll_d != egui::Vec2::ZERO {
                if shift || scroll_d.x.abs() > scroll_d.y.abs() {
                    let d = if scroll_d.x != 0.0 { scroll_d.x } else { scroll_d.y };
                    view.scroll -= d / view.ppf;
                } else {
                    view.vscroll -= scroll_d.y;
                }
            }
        }
        view.scroll = view.scroll.max(-20.0 / view.ppf);
        view.vscroll = view.vscroll.clamp(0.0, (total_h - content.height() + 10.0).max(0.0));
        // follow playhead
        if self.is_playing() && !cfg.fit {
            let px = content.left() + (tl.playhead as f32 - view.scroll) * view.ppf;
            match self.x.scroll_mode {
                1 => view.scroll = tl.playhead as f32 - content.width() * 0.5 / view.ppf,
                2 => {}
                _ => {
                    if px > content.right() - 20.0 || px < content.left() {
                        view.scroll = tl.playhead as f32 - 20.0 / view.ppf;
                    }
                }
            }
        }
        // selected edit point
        if let Some(ep) = self.x.edit_point {
            let x = fx(ep.frame as f64);
            if x >= content.left() && x <= content.right() {
                let col = Color32::from_rgb(120, 220, 90);
                let ep_p = ui.painter_at(content);
                ep_p.line_segment([pos2(x, content.top()), pos2(x, content.bottom())], Stroke::new(2.0, col));
                let (dx, lbl) = match ep.side {
                    0 => (-8.0, "]"),
                    2 => (8.0, "["),
                    _ => (0.0, "]["),
                };
                ep_p.text(pos2(x + dx, content.top() + 2.0), Align2::CENTER_TOP, lbl, FontId::monospace(12.0), col);
            }
        }
        // scrollbar
        cp.rect_filled(sbar, 0.0, BG0);
        let total = (end.max(min_len) as f32 * 1.1).max(1.0);
        let vis = content.width() / view.ppf;
        let a = sbar.left() + (view.scroll / total).clamp(0.0, 1.0) * sbar.width();
        let w = (vis / total * sbar.width()).max(20.0).min(sbar.width().max(1.0));
        let thumb = Rect::from_min_size(pos2(a, sbar.top() + 2.0), vec2(w, sbar.height() - 4.0));
        let p2 = ui.painter_at(sbar);
        p2.rect_filled(thumb, 3.0, BG3);
        let sresp = ui.interact(sbar, ui.id().with((cfg.id, "sbar")), Sense::drag());
        if sresp.dragged() {
            view.scroll += sresp.drag_delta().x / sbar.width() * total;
        }
        // playhead
        let phx = fx(tl.playhead as f64);
        if phx >= content.left() - 1.0 && phx <= content.right() + 1.0 {
            let lp = ui.painter_at(Rect::from_min_max(ruler.min, content.max));
            lp.line_segment([pos2(phx, ruler.top()), pos2(phx, content.bottom())], Stroke::new(1.5, PLAYHEAD));
            lp.add(egui::Shape::convex_polygon(vec![pos2(phx - 6.0, ruler.top()), pos2(phx + 6.0, ruler.top()), pos2(phx + 6.0, ruler.top() + 6.0), pos2(phx, ruler.top() + 12.0), pos2(phx - 6.0, ruler.top() + 6.0)], PLAYHEAD, Stroke::NONE));
        }
        if let Some(s) = snap_line {
            let x = fx(s as f64);
            cp.line_segment([pos2(x, content.top()), pos2(x, content.bottom())], Stroke::new(1.0, Color32::from_rgb(255, 220, 80)));
        }
        // top-left corner: timecode
        let corner = Rect::from_min_max(full.min, pos2(full.left() + cfg.header_w, full.top() + ruler_h));
        painter.rect_filled(corner, 0.0, Color32::from_rgb(34, 34, 38));
        if cfg.header_w >= 90.0 {
            painter.text(corner.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, fmt_tc(tl.playhead + tl.start_tc, fps), FontId::monospace(12.0), Color32::from_rgb(240, 120, 110));
        }
        self.set_view(cfg.id, view);
    }

    #[allow(clippy::too_many_arguments)]
    fn track_header(&mut self, ui: &mut Ui, hp: &egui::Painter, header: Rect, kind: TrackKind, ti: usize, top: f32, h: f32, cfg: &TlCfg) {
        let r = Rect::from_min_max(pos2(header.left(), top), pos2(header.right(), top + h));
        if r.bottom() < header.top() || r.top() > header.bottom() {
            return;
        }
        let Some(track) = self.tl().track(kind, ti).cloned() else { return };
        let target = match kind {
            TrackKind::Video => self.target_v == ti,
            TrackKind::Audio => self.target_a == ti,
        };
        hp.rect_filled(r.shrink(0.5), 0.0, if target { Color32::from_rgb(44, 44, 52) } else { Color32::from_rgb(36, 36, 40) });
        let tag = match kind {
            TrackKind::Video => format!("V{}", ti + 1),
            TrackKind::Audio => format!("A{}", ti + 1),
        };
        let tag_h = (h - 6.0).clamp(10.0, 16.0);
        let tagr = Rect::from_min_size(r.min + vec2(4.0, ((h - tag_h) / 2.0).min(4.0).max(1.0)), vec2(26.0, tag_h));
        hp.rect_filled(tagr, 2.0, if target { if kind == TrackKind::Video { Color32::from_rgb(200, 60, 60) } else { Color32::from_rgb(60, 160, 90) } } else { Color32::from_rgb(60, 60, 66) });
        hp.text(tagr.center(), Align2::CENTER_CENTER, &tag, FontId::proportional(10.0), Color32::WHITE);
        let tresp = ui.interact(tagr, ui.id().with((cfg.id, "tag", tag.clone())), Sense::click());
        if tresp.on_hover_text("Zielspur für Einfügen/Überschreiben").clicked() {
            match kind {
                TrackKind::Video => self.target_v = ti,
                TrackKind::Audio => self.target_a = ti,
            }
        }
        if cfg.header_w > 90.0 {
            hp.text(pos2(r.left() + 36.0, r.top() + 12.0), Align2::LEFT_CENTER, &track.name, FontId::proportional(11.0), TXT);
            if h > 34.0 {
                let n = track.clips.len();
                let sub = if kind == TrackKind::Audio { format!("{} Clip(s) · {:+.1} dB", n, track.volume_db) } else { format!("{} Clip(s)", n) };
                hp.text(pos2(r.left() + 6.0, r.top() + 28.0), Align2::LEFT_CENTER, sub, FontId::proportional(9.5), TXT_DIM);
            }
        }
        // buttons on the right
        let mut bx = r.right() - 4.0;
        let mut btn = |ui: &mut Ui, label: &str, on: bool, on_col: Color32, tip: &str| -> bool {
            if bx - 18.0 < tagr.right() + 2.0 {
                return false;
            }
            let br = Rect::from_min_size(pos2(bx - 18.0, tagr.top()), vec2(18.0, tag_h));
            bx -= 20.0;
            let resp = ui.interact(br, ui.id().with((cfg.id, kind as u8, ti, label.to_string())), Sense::click());
            hp.rect_filled(br, 2.0, if on { on_col } else if resp.hovered() { BG3 } else { Color32::from_rgb(46, 46, 52) });
            hp.text(br.center(), Align2::CENTER_CENTER, label, FontId::proportional(10.0), if on { Color32::BLACK } else { TXT });
            resp.on_hover_text(tip).clicked()
        };
        let lock = btn(ui, "🔒", track.locked, Color32::from_rgb(220, 120, 100), "Spur sperren");
        let mut changes: Vec<Box<dyn FnOnce(&mut Track)>> = vec![];
        if lock {
            changes.push(Box::new(|t: &mut Track| t.locked = !t.locked));
        }
        match kind {
            TrackKind::Video => {
                if btn(ui, "👁", !track.enabled, Color32::from_rgb(150, 150, 150), "Videospur aus-/einblenden") {
                    changes.push(Box::new(|t: &mut Track| t.enabled = !t.enabled));
                }
            }
            TrackKind::Audio => {
                if btn(ui, "S", track.solo, Color32::from_rgb(230, 200, 60), "Solo") {
                    changes.push(Box::new(|t: &mut Track| t.solo = !t.solo));
                }
                if btn(ui, "M", track.mute, Color32::from_rgb(230, 90, 80), "Stumm") {
                    changes.push(Box::new(|t: &mut Track| t.mute = !t.mute));
                }
                if cfg.header_w > 150.0 && btn(ui, "R", track.armed, Color32::from_rgb(230, 60, 60), "Für Aufnahme scharf schalten") {
                    changes.push(Box::new(|t: &mut Track| t.armed = !t.armed));
                }
            }
        }
        if !changes.is_empty() {
            if let Some(t) = self.tlm().tracks_mut(kind).get_mut(ti) {
                for c in changes {
                    c(t);
                }
            }
            self.label("Spur");
        }
        let resp = ui.interact(Rect::from_min_max(pos2(r.left(), r.top() + 22.0), r.max), ui.id().with((cfg.id, "hdr", kind as u8, ti)), Sense::click());
        if resp.clicked() {
            match kind {
                TrackKind::Video => self.target_v = ti,
                TrackKind::Audio => self.target_a = ti,
            }
            if kind == TrackKind::Audio {
                self.audio_sel_track = ti;
            }
        }
        resp.context_menu(|ui| {
            if ui.button("Spur umbenennen …").clicked() {
                self.dialog = Some(Dialog::Rename { what: RenameTarget::Track(kind, ti), text: track.name.clone() });
                ui.close();
            }
            if ui.button("Spur darüber hinzufügen").clicked() {
                let id = self.project.id();
                let tl = self.tlm();
                let v = tl.tracks_mut(kind);
                let at = (ti + 1).min(v.len());
                v.insert(at, Track::new(id, kind, at));
                for (i, t) in v.iter_mut().enumerate() {
                    if t.name.starts_with("Video ") || t.name.starts_with("Audio ") {
                        t.name = Track::new(0, kind, i).name;
                    }
                }
                self.label("Spur hinzufügen");
                ui.close();
            }
            if ui.button("Spur löschen").clicked() {
                let tl = self.tlm();
                if tl.tracks(kind).len() > 1 || kind == TrackKind::Audio {
                    tl.tracks_mut(kind).remove(ti);
                    for (i, t) in tl.tracks_mut(kind).iter_mut().enumerate() {
                        if t.name.starts_with("Video ") || t.name.starts_with("Audio ") {
                            t.name = Track::new(0, kind, i).name;
                        }
                    }
                    self.target_v = 0;
                    self.target_a = 0;
                    self.label("Spur löschen");
                }
                ui.close();
            }
            ui.separator();
            ui.label("Spurhöhe");
            ui.horizontal(|ui| {
                for (n, hh) in [("Klein", 28.0), ("Mittel", 46.0), ("Groß", 80.0)] {
                    if ui.button(n).clicked() {
                        if let Some(t) = self.tlm().tracks_mut(kind).get_mut(ti) {
                            t.height = hh;
                        }
                        ui.close();
                    }
                }
            });
            ui.menu_button("Spurfarbe", |ui| {
                for c in ClipColor::ALL {
                    let [r, g, b] = c.rgb();
                    if ui.button(egui::RichText::new(format!("■ {}", c.name())).color(Color32::from_rgb(r, g, b))).clicked() {
                        let tl = self.tlm();
                        if let Some(t) = tl.tracks_mut(kind).get_mut(ti) {
                            t.color = c;
                            for cl in t.clips.iter_mut() {
                                cl.color = c;
                            }
                        }
                        self.label("Spurfarbe");
                        ui.close();
                    }
                }
            });
        });
    }

    fn clip_context_menu(&mut self, ui: &mut Ui) {
        use crate::actions::Action as A;
        let clip: Option<Id> = ui.ctx().memory(|m| m.data.get_temp::<Option<Id>>(egui::Id::new("ctxclip"))).flatten();
        if clip.is_none() {
            let gap: Option<(i64, Option<(TrackKind, usize)>)> = ui.ctx().memory(|m| m.data.get_temp(egui::Id::new("ctxgap")));
            if ui.button("Lücke hier löschen (Ripple)").clicked() {
                if let Some((f, Some((k, ti)))) = gap {
                    if edit_ops::delete_gap_at(self.tlm(), k, ti, f) {
                        self.label("Lücke löschen");
                    } else {
                        self.notify("Hier ist keine Lücke");
                    }
                }
                ui.close();
            }
            for a in [A::Paste, A::AddVideoTrack, A::AddAudioTrack, A::CloseGaps, A::SelectAll] {
                self.mi(ui, a);
            }
            return;
        }
        for a in [A::Cut, A::Copy, A::Paste, A::PasteAttributes, A::Delete, A::RippleDelete] {
            self.mi(ui, a);
        }
        ui.separator();
        let enabled = clip.and_then(|id| self.tl().clip(id)).map(|c| c.enabled).unwrap_or(true);
        self.mi_check(ui, A::ToggleClipEnabled, enabled);
        for a in [A::ChangeSpeed, A::FreezeFrame, A::ReverseClip, A::Split] {
            self.mi(ui, a);
        }
        ui.separator();
        self.mi(ui, A::SyncByAudio);
        ui.menu_button("Bearbeiten mit …", |ui| {
            for a in [A::StabilizeClip, A::DenoiseLight, A::DenoiseStrong] {
                self.mi(ui, a);
            }
        });
        if let Some(c) = clip.and_then(|id| self.tl().clip(id)).cloned() {
            if self.project.media(c.media).is_some_and(|m| m.multicam) {
                let names = self.multicam_angles(&c);
                ui.menu_button("Mehrkamera-Winkel", |ui| {
                    for (i, n) in names.iter().enumerate() {
                        if ui.radio(c.angle == i, n.as_str()).clicked() {
                            if let Some(x) = self.tlm().clip_mut(c.id) {
                                x.angle = i;
                            }
                            self.label("Winkel wechseln");
                            ui.close();
                        }
                    }
                });
            }
        }
        ui.separator();
        ui.menu_button("Übergang am Anfang", |ui| {
            for k in TransitionKind::VIDEO {
                if ui.button(k.name()).clicked() {
                    let fr = self.project.settings.default_transition_frames;
                    for id in self.sel.clone() {
                        if let Some(c) = self.tlm().clip_mut(id) {
                            c.transition_in = Some(Transition { kind: k, frames: fr.min(c.duration) });
                        }
                    }
                    self.label("Übergang");
                    ui.close();
                }
            }
            if ui.button("Entfernen").clicked() {
                for id in self.sel.clone() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.transition_in = None;
                    }
                }
                self.label("Übergang entfernen");
                ui.close();
            }
        });
        ui.menu_button("Übergang am Ende", |ui| {
            for k in TransitionKind::VIDEO {
                if ui.button(k.name()).clicked() {
                    let fr = self.project.settings.default_transition_frames;
                    for id in self.sel.clone() {
                        if let Some(c) = self.tlm().clip_mut(id) {
                            c.transition_out = Some(Transition { kind: k, frames: fr.min(c.duration) });
                        }
                    }
                    self.label("Übergang");
                    ui.close();
                }
            }
            if ui.button("Entfernen").clicked() {
                for id in self.sel.clone() {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.transition_out = None;
                    }
                }
                self.label("Übergang entfernen");
                ui.close();
            }
        });
        ui.menu_button("Clipfarbe", |ui| {
            for c in ClipColor::ALL {
                let [r, g, b] = c.rgb();
                if ui.button(egui::RichText::new(format!("■ {}", c.name())).color(Color32::from_rgb(r, g, b))).clicked() {
                    for id in self.sel.clone() {
                        if let Some(cl) = self.tlm().clip_mut(id) {
                            cl.color = c;
                        }
                    }
                    self.label("Clipfarbe");
                    ui.close();
                }
            }
        });
        for a in [A::LinkClips, A::UnlinkClips, A::NewCompound, A::RenameClip, A::FlagClip, A::MatchFrame, A::NormalizeAudio, A::AudioFadeIn, A::AudioFadeOut, A::DetectScenes, A::ResetTransform] {
            self.mi(ui, a);
        }
        ui.separator();
        if ui.button("Im Farbbereich öffnen").clicked() {
            if let Some(id) = clip {
                let s = self.tl().clip(id).map(|c| c.start).unwrap_or(0);
                self.seek(s);
            }
            self.page = Page::Color;
            ui.close();
        }
        if ui.button("Im Effektbereich öffnen").clicked() {
            if let Some(id) = clip {
                let s = self.tl().clip(id).map(|c| c.start).unwrap_or(0);
                self.seek(s);
            }
            self.page = Page::Fx;
            ui.close();
        }
    }

    pub fn drop_item(&mut self, item: DragItem, f: i64, row: Option<(TrackKind, usize)>, on_clip: Option<Id>) {
        let fps = self.fps();
        match item {
            DragItem::Media(ids) => {
                let (vt, at) = match row {
                    Some((TrackKind::Video, ti)) => (ti, self.target_a),
                    Some((TrackKind::Audio, ti)) => (self.target_v, ti),
                    None => (self.target_v, self.target_a),
                };
                let mut pos = f;
                let mut sel = vec![];
                for id in ids {
                    match edit_ops::edit_media(&mut self.project, id, EditMode::Overwrite, vt, at, Some(pos)) {
                        Ok(c) => {
                            pos = self.tl().playhead;
                            sel.extend(c);
                        }
                        Err(e) => self.notify(e),
                    }
                }
                self.sel = sel.into_iter().collect();
                self.label("Clip in Timeline ziehen");
            }
            DragItem::Fx(kind) => match on_clip {
                Some(id) => {
                    if let Some(c) = self.tlm().clip_mut(id) {
                        c.fx.push(Fx::new(kind));
                    }
                    self.sel.clear();
                    self.sel.insert(id);
                    self.show_inspector = true;
                    self.inspector_tab = 2;
                    self.label("Effekt hinzufügen");
                }
                None => self.notify("Effekt auf einen Clip ziehen"),
            },
            DragItem::Plugin(p) => match on_clip {
                Some(id) => self.add_plugin(&[id], &p),
                None => self.notify("Plugin auf einen Clip ziehen"),
            },
            DragItem::Transition(kind) => match on_clip {
                Some(id) => {
                    let len = self.project.settings.default_transition_frames;
                    if let Some(c) = self.tlm().clip_mut(id) {
                        let mid = c.start + c.duration / 2;
                        if f < mid {
                            c.transition_in = Some(Transition { kind, frames: len.min(c.duration) });
                        } else {
                            c.transition_out = Some(Transition { kind, frames: len.min(c.duration) });
                        }
                    }
                    self.label("Übergang");
                }
                None => self.notify("Übergang auf einen Clip ziehen (Anfang oder Ende)"),
            },
            DragItem::Title(_) | DragItem::Generator(_) => {
                let (g, t, kind) = match item {
                    DragItem::Title(t) => (None, Some(t), MediaKind::Title),
                    DragItem::Generator(g) => (Some(g), None, MediaKind::Generator),
                    _ => unreachable!(),
                };
                let mid = self.add_generated_media(kind, g, t);
                let vt = match row {
                    Some((TrackKind::Video, ti)) => ti,
                    _ => self.target_v,
                };
                match edit_ops::edit_media(&mut self.project, mid, EditMode::Overwrite, vt, self.target_a, Some(f)) {
                    Ok(c) => self.sel = c.into_iter().collect(),
                    Err(e) => self.notify(e),
                }
                self.show_inspector = true;
                self.inspector_tab = 0;
                self.label("Titel/Generator einfügen");
                let _ = fps;
            }
            DragItem::Still(sid) => match on_clip {
                Some(id) => {
                    if let Some(g) = self.project.stills.iter().find(|s| s.id == sid).map(|s| s.grade.clone()) {
                        if let Some(c) = self.tlm().clip_mut(id) {
                            c.set_grade(g);
                        }
                        self.label("Grade aus Galerie");
                    }
                }
                None => self.notify("Standbild auf einen Clip ziehen"),
            },
        }
    }
}

pub fn db_to_y(db: f32) -> f32 {
    // -60..+12 dB mapped to 0..1, with 0 dB at ~0.75
    ((db.clamp(-60.0, 12.0) + 60.0) / 72.0).powf(1.5)
}
pub fn y_to_db(y: f32) -> f32 {
    y.clamp(0.0, 1.0).powf(1.0 / 1.5) * 72.0 - 60.0
}
