//! Timeline compositor: renders a frame of a timeline (tracks, transforms,
//! transitions, effects, compositing node graphs, color grades).
use crate::color::apply_grade;
use crate::imgops::*;
use crate::media::Frame;
use crate::model::*;
use std::collections::HashMap;
use std::sync::Arc;

pub trait Sources {
    /// decoded frame for a clip of a video media at source time t
    fn video(&mut self, clip: Id, media: &MediaItem, t: f64) -> Option<Arc<Frame>>;
    fn image(&mut self, media: &MediaItem) -> Option<Arc<Frame>>;
}

#[derive(Default, Clone)]
pub struct RenderOpts {
    pub bypass_grades: bool,
    /// show the qualifier matte of (clip, node)
    pub matte: Option<(Id, usize)>,
    /// render only this clip (effects page / color page "solo")
    pub only_clip: Option<Id>,
    /// skip the grade of this clip after node index (for "before" split view)
    pub ungraded_clip: Option<Id>,
    /// draw the timeline's subtitles
    pub subtitles: bool,
    /// burn in record timecode / clip name (export)
    pub burn_timecode: bool,
    pub burn_clipname: bool,
    /// skip clip effects and compositions (Effekte umgehen)
    pub bypass_fx: bool,
}

pub struct Renderer<'a> {
    pub project: &'a Project,
    pub w: usize,
    pub h: usize,
    pub scale: f32,
    pub opts: RenderOpts,
    pub depth: u32,
}

impl<'a> Renderer<'a> {
    pub fn new(project: &'a Project, w: usize, h: usize, opts: RenderOpts) -> Self {
        let scale = w as f32 / project.settings.width.max(1) as f32;
        Renderer { project, w, h, scale, opts, depth: 0 }
    }

    pub fn render(&self, tl: &Timeline, frame: i64, src: &mut dyn Sources) -> Img {
        self.render_tracks(tl, frame, src, None)
    }

    /// Render a timeline; `only_track` limits the output to one video track (multicam angle).
    pub fn render_tracks(&self, tl: &Timeline, frame: i64, src: &mut dyn Sources, only_track: Option<usize>) -> Img {
        let mut canvas = Img::filled(self.w, self.h, [0.0, 0.0, 0.0, 1.0]);
        let fps = self.project.fps();
        for (tix, track) in tl.video.iter().enumerate() {
            if only_track.is_some_and(|o| o != tix) {
                continue;
            }
            if !track.enabled && only_track.is_none() {
                continue;
            }
            let Some(ci) = track.clips.iter().position(|c| frame >= c.start && frame < c.end()) else { continue };
            let clip = &track.clips[ci];
            if !clip.enabled {
                continue;
            }
            if let Some(only) = self.opts.only_clip {
                if clip.id != only {
                    continue;
                }
            }
            let mut layer = self.clip_layer(tl, clip, frame, src);
            // transition in
            if let Some(tr) = &clip.transition_in {
                let n = tr.frames.max(1);
                if frame < clip.start + n {
                    let t = (frame - clip.start) as f32 / n as f32;
                    let prev = if ci > 0 && track.clips[ci - 1].end() == clip.start && track.clips[ci - 1].enabled {
                        Some(self.clip_layer(tl, &track.clips[ci - 1], frame, src))
                    } else {
                        None
                    };
                    let a = prev.unwrap_or_else(|| Img::new(self.w, self.h));
                    let kind = tr.kind;
                    // smooth cut: short dissolve
                    layer = transition(kind, &a, &layer, t);
                }
            }
            if let Some(tr) = &clip.transition_out {
                let n = tr.frames.max(1);
                if frame >= clip.end() - n {
                    let t = (frame - (clip.end() - n)) as f32 / n as f32;
                    let next_has_in = track.clips.get(ci + 1).is_some_and(|c| c.start == clip.end() && c.transition_in.is_some());
                    if !next_has_in {
                        let empty = Img::new(self.w, self.h);
                        layer = transition(tr.kind, &layer, &empty, t);
                    }
                }
            }
            // video fades
            let mut op = clip.value_at(KeyParam::Opacity, frame);
            if clip.fade_in > 0 && frame < clip.start + clip.fade_in {
                op *= (frame - clip.start) as f32 / clip.fade_in as f32;
            }
            if clip.fade_out > 0 && frame >= clip.end() - clip.fade_out {
                op *= (clip.end() - frame) as f32 / clip.fade_out as f32;
            }
            let mut t = Transform::default();
            t.composite = clip.transform.composite;
            composite(&mut canvas, &layer, &t, op, 1.0);
            let _ = fps;
        }
        if self.depth == 0 && only_track.is_none() {
            self.overlays(tl, frame, &mut canvas);
        }
        canvas
    }

    /// subtitles and burn-in (top level only)
    fn overlays(&self, tl: &Timeline, frame: i64, canvas: &mut Img) {
        let (w, h) = (canvas.w as f32, canvas.h as f32);
        if tl.blanking > 0.0 {
            // output blanking: black bars for the chosen aspect ratio
            let target = tl.blanking;
            let cur = w / h.max(1.0);
            if target > cur + 0.001 {
                let bar = ((h - w / target) / 2.0).max(0.0) as usize;
                for y in (0..bar).chain(canvas.h.saturating_sub(bar)..canvas.h) {
                    for x in 0..canvas.w {
                        canvas.px[y * canvas.w + x] = [0.0, 0.0, 0.0, 1.0];
                    }
                }
            } else if target < cur - 0.001 {
                let bar = ((w - h * target) / 2.0).max(0.0) as usize;
                for y in 0..canvas.h {
                    for x in (0..bar).chain(canvas.w.saturating_sub(bar)..canvas.w) {
                        canvas.px[y * canvas.w + x] = [0.0, 0.0, 0.0, 1.0];
                    }
                }
            }
        }
        if self.opts.subtitles {
            let st = &tl.sub_style;
            for s in tl.subtitles.iter().filter(|s| frame >= s.start && frame < s.end) {
                draw_text(canvas, s.text.trim(), st.size * h, w / 2.0, st.pos_y * h, st.color, st.bold, 0.0, if st.background { Some(st.bg_color) } else { None });
            }
        }
        if self.opts.burn_timecode || self.opts.burn_clipname {
            let mut lines = vec![];
            if self.opts.burn_timecode {
                lines.push(fmt_tc(frame + tl.start_tc, self.project.fps()));
            }
            if self.opts.burn_clipname {
                if let Some(c) = tl.video.iter().rev().filter(|t| t.enabled).find_map(|t| t.clips.iter().find(|c| c.enabled && frame >= c.start && frame < c.end())) {
                    lines.push(c.name.clone());
                }
            }
            draw_text(canvas, &lines.join("\n"), 0.035 * h, w / 2.0, 0.06 * h + (lines.len() as f32 - 1.0) * 0.02 * h, [255, 255, 255, 255], true, 0.0, Some([0, 0, 0, 170]));
        }
    }

    /// Render a single clip (with transform) into a transparent canvas-size layer
    pub fn clip_layer(&self, tl: &Timeline, clip: &Clip, frame: i64, src: &mut dyn Sources) -> Img {
        let mut base = self.clip_source(tl, clip, frame, src);
        // grade + fx on source
        let bscale = base.w as f32 / self.project.settings.width.max(1) as f32;
        if !self.opts.bypass_fx {
            for fx in &clip.fx {
                apply_fx(&mut base, fx, frame, bscale);
            }
        }
        if !self.opts.bypass_grades && self.opts.ungraded_clip != Some(clip.id) {
            let highlight = self.opts.matte.filter(|(c, _)| *c == clip.id).map(|(_, n)| n);
            let bscale = base.w as f32 / self.project.settings.width.max(1) as f32;
            if clip.grade.nodes.iter().any(|n| !n.window.track.is_empty()) {
                // tracked windows follow the object
                let mut g = clip.grade.clone();
                let rel = (frame - clip.start) as f32;
                for n in g.nodes.iter_mut() {
                    if let Some((dx, dy)) = crate::cmd_view::track_offset(&n.window.track, rel) {
                        n.window.cx += dx;
                        n.window.cy += dy;
                    }
                }
                apply_grade(&mut base, &g, bscale, highlight);
            } else {
                apply_grade(&mut base, &clip.grade, bscale, highlight);
            }
        }
        let mut layer = Img::new(self.w, self.h);
        let mut t = clip.transform_at(frame);
        t.composite = CompositeMode::Normal;
        composite(&mut layer, &base, &t, 1.0, self.scale);
        if !clip.comp.is_trivial() && !self.opts.bypass_fx {
            layer = self.eval_comp(&clip.comp, layer, frame);
        }
        layer
    }

    fn clip_source(&self, tl: &Timeline, clip: &Clip, frame: i64, src: &mut dyn Sources) -> Img {
        let fps = self.project.fps();
        let Some(m) = self.project.media(clip.media) else {
            return offline(self.w.min(640), self.h.min(360));
        };
        let progress = ((frame - clip.start) as f32 / clip.duration.max(1) as f32).clamp(0.0, 1.0);
        match m.kind {
            MediaKind::Video => {
                let t = clip.source_time(frame, fps).clamp(0.0, (m.duration - 0.5 / m.fps.max(1.0)).max(0.0));
                match src.video(clip.id, m, t) {
                    Some(f) => Img::from_frame(&f),
                    None => Img::filled(16, 9, [0.0, 0.0, 0.0, 1.0]),
                }
            }
            MediaKind::Image => match src.image(m) {
                Some(f) => Img::from_frame(&f),
                None => offline(self.w.min(640), self.h.min(360)),
            },
            MediaKind::Generator => {
                let gs = clip.generator.clone().unwrap_or_default();
                render_generator(m.generator.unwrap_or(GeneratorKind::SolidColor), &gs, self.w, self.h, frame)
            }
            MediaKind::Title => {
                let ts = clip.title.clone().unwrap_or_default();
                render_title(m.title.unwrap_or(TitleKind::Text), &ts, self.w, self.h, progress)
            }
            MediaKind::Compound => {
                let Some(tid) = m.compound_timeline else { return offline(320, 180) };
                let Some(sub) = self.project.timelines.iter().find(|t| t.id == tid) else { return offline(320, 180) };
                if self.depth > 3 || sub.id == tl.id {
                    return offline(320, 180);
                }
                let sf = (clip.source_time(frame, fps) * fps).round() as i64;
                let mut opts = self.opts.clone();
                opts.only_clip = None;
                let r = Renderer { project: self.project, w: self.w, h: self.h, scale: self.scale, opts, depth: self.depth + 1 };
                if m.multicam {
                    r.render_tracks(sub, sf, src, Some(clip.angle.min(sub.video.len().saturating_sub(1))))
                } else {
                    r.render(sub, sf, src)
                }
            }
            MediaKind::Audio => Img::new(4, 4),
        }
    }

    fn eval_comp(&self, g: &CompGraph, media_in: Img, frame: i64) -> Img {
        let mut memo: HashMap<Id, Img> = HashMap::new();
        let out = g.nodes.iter().find(|n| n.kind == CompNodeKind::MediaOut);
        match out {
            Some(o) => self.eval_node(g, o.id, &media_in, &mut memo, frame, 0),
            None => media_in,
        }
    }

    fn eval_node(&self, g: &CompGraph, id: Id, media_in: &Img, memo: &mut HashMap<Id, Img>, frame: i64, depth: u32) -> Img {
        if let Some(i) = memo.get(&id) {
            return i.clone();
        }
        let (w, h) = (self.w, self.h);
        let empty = || Img::new(w, h);
        let Some(n) = g.node(id) else { return empty() };
        if depth > 64 {
            return empty();
        }
        let input = |k: usize, memo: &mut HashMap<Id, Img>| -> Option<Img> {
            n.inputs.get(k).copied().flatten().map(|i| self.eval_node(g, i, media_in, memo, frame, depth + 1))
        };
        let img0 = input(0, memo);
        let res = if !n.enabled {
            img0.unwrap_or_else(empty)
        } else {
            match n.kind {
                CompNodeKind::MediaIn => media_in.clone(),
                CompNodeKind::MediaOut => img0.unwrap_or_else(empty),
                CompNodeKind::Background => {
                    let c = n.p_color;
                    Img::filled(w, h, [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0])
                }
                CompNodeKind::Text => {
                    let mut i = empty();
                    draw_text(
                        &mut i,
                        &n.p_text,
                        n.p_size * h as f32,
                        w as f32 * (0.5 + n.p_x),
                        h as f32 * (0.5 - n.p_y),
                        n.p_color,
                        n.p_invert,
                        0.0,
                        None,
                    );
                    i
                }
                CompNodeKind::Ellipse | CompNodeKind::Rectangle => {
                    let mut i = empty();
                    let win = PowerWindow {
                        enabled: true,
                        shape: if n.kind == CompNodeKind::Ellipse { WindowShape::Circle } else { WindowShape::Rectangle },
                        cx: 0.5 + n.p_x,
                        cy: 0.5 - n.p_y,
                        w: n.p_w,
                        h: n.p_h,
                        angle: n.p_angle,
                        softness: n.p_soft,
                        invert: n.p_invert,
                        track: vec![],
                    };
                    let aspect = w as f32 / h as f32;
                    par_rows(&mut i, |y, row| {
                        for (x, p) in row.iter_mut().enumerate() {
                            let m = crate::color::window_mask(&win, (x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32, aspect);
                            *p = [m, m, m, m];
                        }
                    });
                    i
                }
                CompNodeKind::Merge => {
                    let mut bg = img0.unwrap_or_else(empty);
                    if let Some(fg) = input(1, memo) {
                        let mask = input(2, memo);
                        let mut t = Transform::default();
                        t.zoom_x = n.p_size;
                        t.zoom_y = n.p_size;
                        t.pos_x = n.p_x * self.project.settings.width as f32;
                        t.pos_y = n.p_y * self.project.settings.height as f32;
                        t.rotation = n.p_angle;
                        let before = bg.clone();
                        composite(&mut bg, &fg, &t, n.p_blend, self.scale);
                        if let Some(m) = mask {
                            apply_mask(&mut bg, &before, &m);
                        }
                    }
                    bg
                }
                _ => {
                    let src = img0.unwrap_or_else(empty);
                    let mut out = match n.kind {
                        CompNodeKind::Transform => {
                            let mut o = empty();
                            let mut t = Transform::default();
                            t.zoom_x = n.p_size;
                            t.zoom_y = n.p_size;
                            t.pos_x = n.p_x * self.project.settings.width as f32;
                            t.pos_y = n.p_y * self.project.settings.height as f32;
                            t.rotation = n.p_angle;
                            t.flip_h = n.p_invert;
                            composite(&mut o, &src, &t, 1.0, self.scale);
                            o
                        }
                        CompNodeKind::Blur => blur(&src, n.p_amount * self.scale),
                        CompNodeKind::Glow => {
                            let mut o = src.clone();
                            apply_fx(&mut o, &Fx { kind: FxKind::Glow, amount: n.p_amount, enabled: true }, frame, self.scale);
                            o
                        }
                        CompNodeKind::ColorCorrect => {
                            let mut gnode = GradeNode::new("cc");
                            gnode.saturation = n.p_amount;
                            gnode.gain = Wheel { r: 1.0, g: 1.0, b: 1.0, y: n.p_size };
                            gnode.hue = n.p_angle;
                            let mut o = src.clone();
                            apply_grade(&mut o, &Grade { nodes: vec![gnode], bypass: false }, self.scale, None);
                            o
                        }
                        CompNodeKind::Brightness => {
                            let mut o = src.clone();
                            for p in o.px.iter_mut() {
                                for c in 0..3 {
                                    p[c] = (p[c] - 0.5) * n.p_size + 0.5 + n.p_amount;
                                }
                            }
                            o
                        }
                        _ => src.clone(),
                    };
                    if let Some(m) = input(1, memo) {
                        apply_mask(&mut out, &src, &m);
                    }
                    out
                }
            }
        };
        memo.insert(id, res.clone());
        res
    }
}

fn apply_mask(out: &mut Img, before: &Img, mask: &Img) {
    for ((o, b), m) in out.px.iter_mut().zip(before.px.iter()).zip(mask.px.iter()) {
        let k = m[3];
        for c in 0..4 {
            o[c] = b[c] + (o[c] - b[c]) * k;
        }
    }
}

fn offline(w: usize, h: usize) -> Img {
    let mut i = Img::filled(w, h, [0.35, 0.0, 0.0, 1.0]);
    draw_text(&mut i, "Medien offline", h as f32 * 0.1, w as f32 / 2.0, h as f32 / 2.0, [255, 255, 255, 255], true, 0.0, None);
    i
}

// ------------------------------------------------------------------ blocking sources for export

pub struct ExportSources {
    pub decoders: HashMap<Id, crate::media::StreamDecoder>,
    pub images: HashMap<Id, Option<Arc<Frame>>>,
    pub w: usize,
    pub h: usize,
}

impl Sources for ExportSources {
    fn video(&mut self, clip: Id, m: &MediaItem, t: f64) -> Option<Arc<Frame>> {
        let (w, h) = crate::media::fit_size(m.width, m.height, self.w.max(2), self.h.max(2));
        let d = self.decoders.entry(clip).or_insert_with(|| crate::media::StreamDecoder::new(&m.path, w, h, m.fps));
        d.frame_at(t)
    }
    fn image(&mut self, m: &MediaItem) -> Option<Arc<Frame>> {
        self.images.entry(m.id).or_insert_with(|| crate::media::load_image(&m.path, 3840).map(Arc::new)).clone()
    }
}

/// viewer sources: non-blocking through the frame service
pub struct ViewerSources<'a> {
    pub svc: &'a crate::media::FrameService,
    pub max_w: usize,
    pub max_h: usize,
    pub owner_salt: Id,
    pub all_ready: bool,
    pub use_proxy: bool,
}

impl Sources for ViewerSources<'_> {
    fn video(&mut self, clip: Id, m: &MediaItem, t: f64) -> Option<Arc<Frame>> {
        let proxy = if self.use_proxy { m.proxy.as_ref().filter(|p| std::path::Path::new(p).exists()) } else { None };
        let pm;
        let (m, media_key) = match proxy {
            Some(p) => {
                let mut x = m.clone();
                x.path = p.clone();
                pm = x;
                (&pm, m.id ^ (1 << 40))
            }
            None => (m, m.id),
        };
        let key = crate::media::StreamKey { owner: clip ^ self.owner_salt, media: media_key, w: self.max_w };
        let (f, exact) = self.svc.frame(key, m, t, self.max_h);
        if !exact {
            self.all_ready = false;
        }
        f
    }
    fn image(&mut self, m: &MediaItem) -> Option<Arc<Frame>> {
        self.svc.image(m)
    }
}
