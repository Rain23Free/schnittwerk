//! Timeline compositor: renders a frame of a timeline (tracks, transforms,
//! transitions, effects, compositing node graphs, color grades).
use crate::color::apply_grade;
use crate::gpu::{Ctx, GImg, Pic};
use crate::imgops::*;
use crate::media::Frame;
use crate::model::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

pub trait Sources {
    /// decoded frame for a clip of a video media at source time t
    fn video(&mut self, clip: Id, media: &MediaItem, t: f64) -> Option<Arc<Frame>>;
    fn image(&mut self, media: &MediaItem) -> Option<Arc<Frame>>;
    /// enlargement of the next picture (more source resolution is useful)
    fn zoom(&mut self, _z: f32) {}
    /// false = a picture shown so far is only provisional
    fn ready(&self) -> bool {
        true
    }
    fn not_ready(&mut self) {}
    /// up to `n` pictures before and after the current one will be asked for
    fn neighbours(&mut self, _n: usize) {}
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
    /// transparent instead of black background
    pub alpha: bool,
    /// playback: skip slow in-between frame calculation
    pub fast: bool,
    /// viewer: never wait for a plugin
    pub live: bool,
    /// HDR timeline as an ordinary picture
    pub sdr: bool,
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

    /// finished picture as bytes for an encoder
    pub fn render_bytes(&self, tl: &Timeline, frame: i64, src: &mut dyn Sources, deep: bool) -> Vec<u8> {
        let alpha = self.opts.alpha;
        let hdr = self.project.settings.hdr();
        let sdr = (self.opts.sdr && hdr > 0).then(|| crate::colorspace::Transform::hdr_to_sdr(hdr));
        if self.worth_card() {
            if let Some(b) = self.on_card(tl, frame, src, None, |c, mut i| {
                if let Some(t) = &sdr {
                    c.input_cs(&mut i, t);
                }
                c.pack(&i, deep, deep && alpha)
            }) {
                return b;
            }
        }
        let mut img = self.render_cpu(tl, frame, src, None);
        if let Some(t) = &sdr {
            transform_img(&mut img, t);
        }
        if deep {
            img.to_rgba16(alpha)
        } else {
            img.to_rgba8()
        }
    }

    /// Render a timeline; `only_track` limits the output to one video track (multicam angle).
    pub fn render_tracks(&self, tl: &Timeline, frame: i64, src: &mut dyn Sources, only_track: Option<usize>) -> Img {
        if self.worth_card() {
            if let Some(i) = self.on_card(tl, frame, src, only_track, |c, i| c.download(&i)) {
                return i;
            }
        }
        self.render_cpu(tl, frame, src, only_track)
    }

    /// for very small pictures the way to the card and back takes longer than the work
    fn worth_card(&self) -> bool {
        self.w * self.h >= 100_000
    }

    fn on_card<T>(&self, tl: &Timeline, frame: i64, src: &mut dyn Sources, only_track: Option<usize>, end: impl FnOnce(&Rc<Ctx>, GImg) -> Option<T>) -> Option<T> {
        let c = Ctx::new()?;
        if !c.fits(self.w, self.h) {
            return None;
        }
        let i = self.render_gpu(&c, tl, frame, src, only_track)?;
        end(&c, i)
    }

    /// the same steps as `render_cpu`, on the graphics card. Whatever only exists for the
    /// processor (some effects, transitions, compositions) is fetched and brought back.
    fn render_gpu(&self, c: &Rc<Ctx>, tl: &Timeline, frame: i64, src: &mut dyn Sources, only_track: Option<usize>) -> Option<GImg> {
        let clear = if self.opts.alpha || self.depth > 0 { [0.0; 4] } else { [0.0, 0.0, 0.0, 1.0] };
        let mut canvas = c.filled(self.w, self.h, clear);
        for (tix, track) in tl.video.iter().enumerate() {
            let Some(ci) = self.visible(tix, track, frame, only_track) else { continue };
            let clip = &track.clips[ci];
            let mut layer = self.layer_gpu(c, tl, clip, frame, src, &canvas)?;
            if let Some((t, prev)) = trans_in(track, ci, frame) {
                let a = match prev {
                    Some(p) => self.layer_gpu(c, tl, p, frame, src, &canvas)?,
                    None => c.filled(self.w, self.h, [0.0; 4]),
                };
                layer = self.transition_gpu(c, clip.transition_in.as_ref()?.kind, a, layer, t)?;
            }
            if let Some(t) = trans_out(track, ci, frame) {
                let b = c.filled(self.w, self.h, [0.0; 4]);
                layer = self.transition_gpu(c, clip.transition_out.as_ref()?.kind, layer, b, t)?;
            }
            let mut t = Transform::default();
            t.composite = clip.transform.composite;
            c.composite(&canvas, &layer, &t, clip_opacity(clip, frame), 1.0);
        }
        if only_track.is_none() && !self.opts.bypass_grades && self.opts.only_clip.is_none() {
            c.grade(&mut canvas, &tl.ext.grade, self.scale, None);
        }
        if self.depth == 0 && only_track.is_none() && self.has_overlays(tl, frame) {
            let mut i = c.download(&canvas)?;
            self.overlays(tl, frame, &mut i);
            canvas = c.upload(&i)?;
        }
        Some(canvas)
    }
    fn transition_gpu(&self, c: &Rc<Ctx>, kind: TransitionKind, a: GImg, b: GImg, t: f32) -> Option<GImg> {
        let kind = self.quick(kind);
        if matches!(kind, TransitionKind::CrossDissolve | TransitionKind::AudioCrossfade) {
            return Some(c.dissolve(&a, &b, t));
        }
        c.upload(&transition(kind, &c.download(&a)?, &c.download(&b)?, t))
    }
    fn layer_gpu(&self, c: &Rc<Ctx>, tl: &Timeline, clip: &Clip, frame: i64, src: &mut dyn Sources, below: &GImg) -> Option<GImg> {
        let mut base = self.source_gpu(c, tl, clip, frame, src, below)?;
        let bscale = base.size().0 as f32 / self.project.settings.width.max(1) as f32;
        if !self.opts.bypass_fx && clip.fx.iter().any(|f| f.enabled) {
            let mut i = base.cpu()?;
            self.effects(tl, clip, frame, &mut i, bscale, src, clip.fx.len());
            base = Pic::Cpu(i);
        }
        let mut base = base.gpu(c)?;
        if !self.opts.bypass_grades && self.opts.ungraded_clip != Some(clip.id) {
            for (g, hi) in self.grades(clip, frame) {
                c.grade(&mut base, &g, bscale, hi);
            }
        }
        let layer = c.filled(self.w, self.h, [0.0; 4]);
        let mut t = clip.transform_at(frame);
        t.composite = CompositeMode::Normal;
        c.composite(&layer, &base, &t, 1.0, self.scale);
        if !clip.comp.is_trivial() && !self.opts.bypass_fx {
            let i = c.download(&layer)?;
            return c.upload(&self.eval_comp(clip, i, frame, src));
        }
        Some(layer)
    }
    fn source_gpu(&self, c: &Rc<Ctx>, tl: &Timeline, clip: &Clip, frame: i64, src: &mut dyn Sources, below: &GImg) -> Option<Pic> {
        let Some(m) = self.project.media(clip.media) else {
            return Some(Pic::Cpu(self.source_picture_only(tl, clip, frame, src)));
        };
        let mut pic = match m.kind {
            MediaKind::Generator if m.generator == Some(GeneratorKind::Adjustment) => Pic::Gpu(c.copy(below)),
            MediaKind::Compound => {
                let fps = self.project.fps();
                match self.nested(tl, clip, m, frame, fps) {
                    Some((r, sub, sf, angle)) => Pic::Gpu(r.render_gpu(c, sub, sf, src, angle)?),
                    None => Pic::Cpu(offline(320, 180)),
                }
            }
            MediaKind::Video if !between_pictures(clip, m, frame, self.project.fps()) => {
                self.announce_zoom(clip, src);
                match src.video(clip.id, m, clip_time(clip, m, frame, self.project.fps())) {
                    Some(f) => Pic::Gpu(c.upload_frame(&f)?),
                    None => Pic::Cpu(Img::filled(16, 9, [0.0, 0.0, 0.0, 1.0])),
                }
            }
            MediaKind::Image => {
                self.announce_zoom(clip, src);
                match src.image(m) {
                    Some(f) => Pic::Gpu(c.upload_frame(&f)?),
                    None => Pic::Cpu(offline(self.w.min(640), self.h.min(360))),
                }
            }
            _ => Pic::Cpu(self.source_picture_only(tl, clip, frame, src)),
        };
        if let Some(t) = input_transform(self.project, m) {
            let mut g = pic.gpu(c)?;
            c.input_cs(&mut g, &t);
            pic = Pic::Gpu(g);
        }
        Some(pic)
    }
    /// source picture without input colour space, for clips that do not need the picture below
    fn source_picture_only(&self, tl: &Timeline, clip: &Clip, frame: i64, src: &mut dyn Sources) -> Img {
        let Some(m) = self.project.media(clip.media) else { return offline(self.w.min(640), self.h.min(360)) };
        self.announce_zoom(clip, src);
        self.source_picture(tl, clip, m, frame, self.project.fps(), src, &Img::new(1, 1))
    }

    /// clip of this track to show at `frame`
    fn visible(&self, tix: usize, track: &Track, frame: i64, only_track: Option<usize>) -> Option<usize> {
        if only_track.is_some_and(|o| o != tix) || (!track.enabled && only_track.is_none()) {
            return None;
        }
        let ci = track.clips.iter().position(|c| frame >= c.start && frame < c.end())?;
        let clip = &track.clips[ci];
        (clip.enabled && self.opts.only_clip.is_none_or(|o| o == clip.id)).then_some(ci)
    }
    fn quick(&self, kind: TransitionKind) -> TransitionKind {
        if self.opts.fast && kind == TransitionKind::SmoothCut {
            TransitionKind::CrossDissolve
        } else {
            kind
        }
    }

    fn render_cpu(&self, tl: &Timeline, frame: i64, src: &mut dyn Sources, only_track: Option<usize>) -> Img {
        let mut canvas = if self.opts.alpha || self.depth > 0 { Img::new(self.w, self.h) } else { Img::filled(self.w, self.h, [0.0, 0.0, 0.0, 1.0]) };
        for (tix, track) in tl.video.iter().enumerate() {
            let Some(ci) = self.visible(tix, track, frame, only_track) else { continue };
            let clip = &track.clips[ci];
            let mut layer = self.clip_layer(tl, clip, frame, src, &canvas);
            if let (Some((t, prev)), Some(tr)) = (trans_in(track, ci, frame), &clip.transition_in) {
                let a = match prev {
                    Some(p) => self.clip_layer(tl, p, frame, src, &canvas),
                    None => Img::new(self.w, self.h),
                };
                layer = transition(self.quick(tr.kind), &a, &layer, t);
            }
            if let (Some(t), Some(tr)) = (trans_out(track, ci, frame), &clip.transition_out) {
                layer = transition(self.quick(tr.kind), &layer, &Img::new(self.w, self.h), t);
            }
            let mut t = Transform::default();
            t.composite = clip.transform.composite;
            place(&mut canvas, layer, &t, clip_opacity(clip, frame), 1.0);
        }
        if only_track.is_none() && !self.opts.bypass_grades && self.opts.only_clip.is_none() {
            apply_grade(&mut canvas, &tl.ext.grade, self.scale, None);
        }
        if self.depth == 0 && only_track.is_none() {
            self.overlays(tl, frame, &mut canvas);
        }
        canvas
    }

    fn has_overlays(&self, tl: &Timeline, frame: i64) -> bool {
        tl.blanking > 0.0 || self.opts.burn_timecode || self.opts.burn_clipname || (self.opts.subtitles && tl.subtitles.iter().any(|s| frame >= s.start && frame < s.end))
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
        let hdr = self.project.settings.hdr();
        if hdr > 0 {
            // writing in the white of ordinary pictures, not in that of the sun
            let mut l = Img::new(canvas.w, canvas.h);
            self.writing(tl, frame, &mut l);
            if let Some(t) = crate::colorspace::Transform::to_hdr(0, hdr, self.project.settings.hdr_nits as f32) {
                transform_img(&mut l, &t);
            }
            place(canvas, l, &Transform::default(), 1.0, 1.0);
        } else {
            self.writing(tl, frame, canvas);
        }
    }
    fn writing(&self, tl: &Timeline, frame: i64, canvas: &mut Img) {
        let (w, h) = (canvas.w as f32, canvas.h as f32);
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
    /// (`below` = picture of the tracks under it, for adjustment clips)
    pub fn clip_layer(&self, tl: &Timeline, clip: &Clip, frame: i64, src: &mut dyn Sources, below: &Img) -> Img {
        let mut base = self.clip_source(tl, clip, frame, src, below);
        // grade + fx on source
        let bscale = base.w as f32 / self.project.settings.width.max(1) as f32;
        if !self.opts.bypass_fx {
            self.effects(tl, clip, frame, &mut base, bscale, src, clip.fx.len());
        }
        if !self.opts.bypass_grades && self.opts.ungraded_clip != Some(clip.id) {
            for (g, hi) in self.grades(clip, frame) {
                apply_grade(&mut base, &g, bscale, hi);
            }
        }
        let mut layer = Img::new(self.w, self.h);
        let mut t = clip.transform_at(frame);
        t.composite = CompositeMode::Normal;
        place(&mut layer, base, &t, 1.0, self.scale);
        if !clip.comp.is_trivial() && !self.opts.bypass_fx {
            layer = self.eval_comp(clip, layer, frame, src);
        }
        layer
    }

    /// the first `upto` effects of a clip
    #[allow(clippy::too_many_arguments)]
    fn effects(&self, tl: &Timeline, clip: &Clip, frame: i64, base: &mut Img, bscale: f32, src: &mut dyn Sources, upto: usize) {
        for (i, fx) in clip.fx.iter().enumerate().take(upto) {
            let amount = clip.value_at(KeyParam::Fx(i as u8), frame);
            if fx.ofx.is_some() {
                if fx.enabled && amount > 0.0 {
                    let shot = crate::ofx::Shot { key: crate::ofx::place_key(clip.id, i, fx.ofx.as_ref().unwrap()), time: frame - clip.start, len: clip.duration, fps: self.project.fps(), scale: bscale };
                    let below = Img::new(1, 1);
                    let flat = self.project.media(clip.media).is_some_and(|m| m.generator == Some(GeneratorKind::Adjustment));
                    let now = flat.then(|| base.clone());
                    self.plugin(fx, amount, base, shot, src, &mut |t, src| match &now {
                        // an adjustment clip only knows the picture below it at this moment
                        Some(b) => b.clone(),
                        None => {
                            let f = clip.start + t;
                            src.neighbours((f - frame).unsigned_abs() as usize);
                            let mut b = self.clip_source(tl, clip, f, src, &below);
                            self.effects(tl, clip, f, &mut b, bscale, src, i);
                            b
                        }
                    });
                }
            } else if amount != fx.amount {
                let mut f = fx.clone();
                f.amount = amount;
                apply_fx(base, &f, frame, bscale);
            } else {
                apply_fx(base, fx, frame, bscale);
            }
        }
    }

    /// an OpenFX plugin; `other` delivers the picture before the effect at another time
    fn plugin(&self, fx: &Fx, amount: f32, base: &mut Img, shot: crate::ofx::Shot, src: &mut dyn Sources, other: &mut dyn FnMut(i64, &mut dyn Sources) -> Img) {
        let Some(o) = &fx.ofx else { return };
        let mix = |base: &mut Img, new: &Img| {
            let w = base.w;
            let k = amount.clamp(0.0, 1.0);
            par_rows(base, |y, row| {
                for (p, q) in row.iter_mut().zip(&new.px[y * w..]) {
                    for c in 0..4 {
                        p[c] += (q[c] - p[c]) * k;
                    }
                }
            });
        };
        if self.opts.live {
            if !src.ready() {
                return;
            }
            let (r, done) = crate::ofx::apply_live(o, &shot, base, self.opts.fast, &mut |t| other(t, src));
            if !done {
                src.not_ready();
            }
            if let Some(i) = r {
                mix(base, &i);
            }
        } else if let Some(i) = crate::ofx::apply(o, &shot, base, &mut |t| other(t, src)) {
            mix(base, &i);
        }
    }

    /// all grades of a clip in order: group before, clip, group after; with the node whose matte is shown
    fn grades(&self, clip: &Clip, frame: i64) -> Vec<(Grade, Option<usize>)> {
        let highlight = self.opts.matte.filter(|(c, _)| *c == clip.id).map(|(_, n)| n);
        let group = clip.ext.group.and_then(|g| self.project.ext.groups.iter().find(|x| x.id == g));
        let mut out = vec![];
        if let Some(g) = group {
            out.push((g.pre.clone(), None));
        }
        let mut g = clip.grade_at(frame);
        let rel = (frame - clip.start) as f32;
        for n in g.nodes.iter_mut() {
            // tracked windows follow the object
            if let Some((dx, dy)) = crate::cmd_view::track_offset(&n.window.track, rel) {
                n.window.cx += dx;
                n.window.cy += dy;
            }
            if n.x.ai.enabled {
                n.x.ai.live = crate::ai_mask::live(&n.x.ai, clip.media, mask_index(self.project, clip, frame));
            }
        }
        out.push((g, highlight));
        if let Some(g) = group.filter(|_| highlight.is_none()) {
            out.push((g.post.clone(), None));
        }
        out
    }

    /// tells the source how large the picture will be shown
    fn announce_zoom(&self, clip: &Clip, src: &mut dyn Sources) {
        let z = [KeyParam::ZoomX, KeyParam::ZoomY].iter().flat_map(|p| clip.keys_of(*p).into_iter().map(|k| k.value)).fold(clip.transform.zoom_x.max(clip.transform.zoom_y), f32::max);
        src.zoom(z);
    }

    /// renderer for a compound or multicam clip: timeline, picture number and angle
    fn nested(&self, tl: &Timeline, clip: &Clip, m: &MediaItem, frame: i64, fps: f64) -> Option<(Renderer<'a>, &'a Timeline, i64, Option<usize>)> {
        let tid = m.compound_timeline?;
        let sub = self.project.timelines.iter().find(|t| t.id == tid)?;
        if self.depth > 3 || sub.id == tl.id {
            return None;
        }
        let sf = (clip.source_time(frame, fps) * fps).round() as i64;
        let mut opts = self.opts.clone();
        opts.only_clip = None;
        let r = Renderer { project: self.project, w: self.w, h: self.h, scale: self.scale, opts, depth: self.depth + 1 };
        Some((r, sub, sf, m.multicam.then(|| clip.angle.min(sub.video.len().saturating_sub(1)))))
    }

    /// the ungraded picture of a clip
    pub fn source_of(&self, tl: &Timeline, clip: &Clip, frame: i64, src: &mut dyn Sources) -> Img {
        let mut i = self.clip_source(tl, clip, frame, src, &Img::new(16, 9));
        let hdr = self.project.settings.hdr();
        if hdr > 0 && self.opts.sdr {
            transform_img(&mut i, &crate::colorspace::Transform::hdr_to_sdr(hdr));
        }
        i
    }
    fn clip_source(&self, tl: &Timeline, clip: &Clip, frame: i64, src: &mut dyn Sources, below: &Img) -> Img {
        let fps = self.project.fps();
        let Some(m) = self.project.media(clip.media) else {
            return offline(self.w.min(640), self.h.min(360));
        };
        if matches!(m.kind, MediaKind::Video | MediaKind::Image) {
            self.announce_zoom(clip, src);
        }
        let mut img = self.source_picture(tl, clip, m, frame, fps, src, below);
        if let Some(t) = input_transform(self.project, m) {
            transform_img(&mut img, &t);
        }
        img
    }

    #[allow(clippy::too_many_arguments)]
    fn source_picture(&self, tl: &Timeline, clip: &Clip, m: &MediaItem, frame: i64, fps: f64, src: &mut dyn Sources, below: &Img) -> Img {
        match m.kind {
            MediaKind::Video => {
                let t = clip_time(clip, m, frame, fps);
                let mf = m.fps.max(1.0);
                let pos = t * mf + 1e-3;
                let part = (pos - pos.floor()) as f32;
                if between_pictures(clip, m, frame, fps) {
                    let a = src.video(clip.id, m, pos.floor() / mf);
                    let b = src.video(clip.id, m, ((pos.floor() + 1.0) / mf).min((m.duration - 0.5 / mf).max(0.0)));
                    if let (Some(a), Some(b)) = (a, b) {
                        let (a, b) = (Img::from_frame(&a), Img::from_frame(&b));
                        if a.w == b.w && a.h == b.h {
                            if clip.ext.retime >= 2 && !self.opts.fast {
                                return crate::flow::between(&a, &b, &crate::flow::estimate(&a, &b), part);
                            }
                            return mix(&a, &b, part);
                        }
                    }
                }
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
                if m.generator == Some(GeneratorKind::Adjustment) {
                    return below.clone();
                }
                let gs = clip.generator.clone().unwrap_or_default();
                render_generator(m.generator.unwrap_or(GeneratorKind::SolidColor), &gs, self.w, self.h, frame)
            }
            MediaKind::Title => {
                let ts = clip.title.clone().unwrap_or_default();
                crate::titles::render_title(m.title.unwrap_or(TitleKind::Text), &ts, self.w, self.h, frame - clip.start, clip.duration)
            }
            MediaKind::Compound => {
                match self.nested(tl, clip, m, frame, fps) {
                    Some((r, sub, sf, angle)) => r.render_cpu(sub, sf, src, angle),
                    None => offline(320, 180),
                }
            }
            MediaKind::Audio => Img::new(4, 4),
        }
    }

    fn eval_comp(&self, clip: &Clip, media_in: Img, frame: i64, src: &mut dyn Sources) -> Img {
        let g = &clip.comp;
        let mut memo: HashMap<Id, Img> = HashMap::new();
        let src = std::cell::RefCell::new(src);
        let out = g.nodes.iter().find(|n| n.kind == CompNodeKind::MediaOut);
        match out {
            Some(o) => self.eval_node(clip, o.id, &media_in, &mut memo, frame, 0, &src),
            None => media_in,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_node(&self, clip: &Clip, id: Id, media_in: &Img, memo: &mut HashMap<Id, Img>, frame: i64, depth: u32, srcs: &std::cell::RefCell<&mut dyn Sources>) -> Img {
        if let Some(i) = memo.get(&id) {
            return i.clone();
        }
        let g = &clip.comp;
        let rel = frame - clip.start;
        let (w, h) = (self.w, self.h);
        let empty = || Img::new(w, h);
        let Some(n) = g.node(id).map(|n| n.at(rel as f64)) else { return empty() };
        let n = &n;
        if depth > 64 {
            return empty();
        }
        let input = |k: usize, memo: &mut HashMap<Id, Img>| -> Option<Img> {
            n.inputs.get(k).copied().flatten().map(|i| self.eval_node(clip, i, media_in, memo, frame, depth + 1, srcs))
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
                        poly: vec![],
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
                CompNodeKind::Media => {
                    let mut o = empty();
                    if let Some(m) = n.media.and_then(|i| self.project.media(i)) {
                        let fps = self.project.fps();
                        let t = rel.max(0) as f64 / fps;
                        let mut s = srcs.borrow_mut();
                        s.zoom(n.p_size);
                        let f = match m.kind {
                            MediaKind::Video => {
                                // loops when the clip is longer
                                let t = t % m.duration.max(0.04);
                                s.video(clip.id ^ (n.id << 42), m, t.min((m.duration - 0.5 / m.fps.max(1.0)).max(0.0)))
                            }
                            MediaKind::Image => s.image(m),
                            _ => None,
                        };
                        if let Some(f) = f {
                            let mut t = Transform::default();
                            t.zoom_x = n.p_size;
                            t.zoom_y = n.p_size;
                            t.pos_x = n.p_x * self.project.settings.width as f32;
                            t.pos_y = n.p_y * self.project.settings.height as f32;
                            t.rotation = n.p_angle;
                            let mut i = Img::from_frame(&f);
                            if let Some(t) = input_transform(self.project, m) {
                                transform_img(&mut i, &t);
                            }
                            composite(&mut o, &i, &t, 1.0, self.scale);
                        }
                    }
                    o
                }
                CompNodeKind::Noise => clouds(w, h, n.p_size.max(0.2), n.p_amount, rel as f32 / self.project.fps() as f32 * n.p_blend, n.p_color),
                CompNodeKind::Particles => particles(w, h, rel as f32, self.project.fps() as f32, n.p_amount, n.p_size, n.p_angle, n.p_blend, n.p_x, n.p_y, n.p_color),
                CompNodeKind::Scene3D => {
                    let mut bg = img0.unwrap_or_else(empty);
                    if let Some(s) = &n.scene {
                        let s = s.at(rel as f64);
                        let hdr = self.project.settings.hdr();
                        // without a picture of its own a body shows the background
                        let mut pic = s.bodies.iter().any(|b| b.on && b.picture).then(|| input(1, memo).unwrap_or_else(|| bg.clone()));
                        if let (Some(p), true) = (&mut pic, hdr > 0) {
                            transform_img(p, &crate::colorspace::Transform::hdr_to_sdr(hdr));
                        }
                        let (mut i, _) = crate::scene3d::render(&s, w, h, pic.as_ref(), if self.opts.live { 2 } else { 3 });
                        to_timeline(self.project, &mut i);
                        composite(&mut bg, &i, &Transform::default(), 1.0, 1.0);
                    }
                    bg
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
                        CompNodeKind::Plane3D => plane3d(&src, n.p_x * 90.0, n.p_y * 90.0, n.p_angle, n.p_size, 1.5),
                        CompNodeKind::Effect => {
                            let mut o = src.clone();
                            if let Some(fx) = &n.fx {
                                if let Some(p) = &fx.ofx {
                                    if fx.enabled && fx.amount > 0.0 {
                                        let shot = crate::ofx::Shot { key: crate::ofx::place_key(clip.id, 1000 + n.id as usize, p), time: rel, len: clip.duration, fps: self.project.fps(), scale: self.scale };
                                        let now = o.clone();
                                        let mut s = srcs.borrow_mut();
                                        self.plugin(fx, fx.amount, &mut o, shot, &mut **s, &mut |_, _| now.clone());
                                    }
                                } else {
                                    apply_fx(&mut o, fx, frame, self.scale);
                                }
                            }
                            o
                        }
                        CompNodeKind::Blur => blur(&src, n.p_amount * self.scale),
                        CompNodeKind::Glow => {
                            let mut o = src.clone();
                            apply_fx(&mut o, &Fx { amount: n.p_amount, ..Fx::new(FxKind::Glow) }, frame, self.scale);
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
        let mut res = res;
        if n.enabled && matches!(n.kind, CompNodeKind::Text | CompNodeKind::Background | CompNodeKind::Noise | CompNodeKind::Particles) {
            to_timeline(self.project, &mut res);
        }
        memo.insert(id, res.clone());
        res
    }
}

/// running transition at the head of a clip: progress and the clip before it
fn trans_in(track: &Track, ci: usize, frame: i64) -> Option<(f32, Option<&Clip>)> {
    let clip = &track.clips[ci];
    let n = clip.transition_in.as_ref()?.frames.max(1);
    if frame >= clip.start + n {
        return None;
    }
    let prev = ci.checked_sub(1).map(|i| &track.clips[i]).filter(|p| p.end() == clip.start && p.enabled);
    Some(((frame - clip.start) as f32 / n as f32, prev))
}
/// running transition at the tail (unless the next clip brings its own)
fn trans_out(track: &Track, ci: usize, frame: i64) -> Option<f32> {
    let clip = &track.clips[ci];
    let n = clip.transition_out.as_ref()?.frames.max(1);
    let next_has_in = track.clips.get(ci + 1).is_some_and(|c| c.start == clip.end() && c.transition_in.is_some());
    (frame >= clip.end() - n && !next_has_in).then(|| (frame - (clip.end() - n)) as f32 / n as f32)
}
/// opacity with the fades of the clip
fn clip_opacity(clip: &Clip, frame: i64) -> f32 {
    let mut op = clip.value_at(KeyParam::Opacity, frame);
    if clip.fade_in > 0 && frame < clip.start + clip.fade_in {
        op *= (frame - clip.start) as f32 / clip.fade_in as f32;
    }
    if clip.fade_out > 0 && frame >= clip.end() - clip.fade_out {
        op *= (clip.end() - frame) as f32 / clip.fade_out as f32;
    }
    op
}
/// number of the source picture a clip shows; masks belong to it, so cutting the clip keeps them
pub fn mask_index(p: &Project, clip: &Clip, frame: i64) -> i64 {
    let fps = p.fps();
    match p.media(clip.media) {
        Some(m) if m.kind == MediaKind::Video => (clip_time(clip, m, frame, fps) * m.fps.max(1.0) + 1e-3).floor() as i64,
        Some(m) if m.kind == MediaKind::Compound => (clip.source_time(frame, fps) * fps).round() as i64,
        Some(m) if m.kind == MediaKind::Image => 0,
        _ => frame - clip.start,
    }
}
fn clip_time(clip: &Clip, m: &MediaItem, frame: i64, fps: f64) -> f64 {
    clip.source_time(frame, fps).clamp(0.0, (m.duration - 0.5 / m.fps.max(1.0)).max(0.0))
}
/// the picture lies between two pictures of the source and has to be computed from both
fn between_pictures(clip: &Clip, m: &MediaItem, frame: i64, fps: f64) -> bool {
    let mf = m.fps.max(1.0);
    let pos = clip_time(clip, m, frame, fps) * mf + 1e-3;
    let part = pos - pos.floor();
    clip.ext.retime > 0 && !clip.freeze && part > 0.02 && part < 0.98 && ((clip.speed - 1.0).abs() > 1e-6 || clip.is_animated(KeyParam::Speed) || (mf - fps).abs() > 0.01)
}
/// from the colours of the file to those of the timeline
fn input_transform(p: &Project, m: &MediaItem) -> Option<crate::colorspace::Transform> {
    let raw = m.ext.raw.as_ref();
    if raw.is_some_and(|r| r.log) || matches!(m.kind, MediaKind::Compound) || m.generator == Some(GeneratorKind::Adjustment) {
        return None;
    }
    let file = matches!(m.kind, MediaKind::Video | MediaKind::Image);
    let cs = if raw.is_some() { 9 } else if file { m.ext.input_cs } else { 0 };
    match p.settings.hdr() {
        0 => crate::colorspace::Transform::input(cs),
        h => crate::colorspace::Transform::to_hdr(cs, h, p.settings.hdr_nits as f32),
    }
}
/// drawn things are made for ordinary screens; in an HDR timeline they keep their brightness
fn to_timeline(p: &Project, i: &mut Img) {
    if let Some(t) = crate::colorspace::Transform::to_hdr(0, p.settings.hdr(), p.settings.hdr_nits as f32).filter(|_| p.settings.hdr() > 0) {
        transform_img(i, &t);
    }
}
pub fn transform_img(i: &mut Img, t: &crate::colorspace::Transform) {
    par_rows(i, |_, row| {
        for p in row.iter_mut() {
            let c = t.apply([p[0], p[1], p[2]]);
            p[..3].copy_from_slice(&c);
        }
    });
}

fn apply_mask(out: &mut Img, before: &Img, mask: &Img) {
    for ((o, b), m) in out.px.iter_mut().zip(before.px.iter()).zip(mask.px.iter()) {
        *o = mix_px(*b, *o, m[3]);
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
    pub zoom: f32,
    recent: HashMap<Id, std::collections::VecDeque<(i64, Arc<Frame>)>>,
    keep: usize,
}

impl ExportSources {
    pub fn new(w: usize, h: usize) -> Self {
        ExportSources { decoders: Default::default(), images: Default::default(), w, h, zoom: 1.0, recent: Default::default(), keep: 1 }
    }
}

impl Sources for ExportSources {
    fn zoom(&mut self, z: f32) {
        self.zoom = z.clamp(1.0, 8.0);
    }
    fn video(&mut self, clip: Id, m: &MediaItem, t: f64) -> Option<Arc<Frame>> {
        let z = self.zoom;
        let (w, h) = crate::media::fit_size(m.width, m.height, (self.w as f32 * z) as usize + 1, (self.h as f32 * z) as usize + 1);
        if self.decoders.len() > 12 && !self.decoders.contains_key(&clip) {
            // clips that are over: do not keep their processes
            self.decoders.clear();
            self.recent.clear();
        }
        let d = self.decoders.entry(clip).or_insert_with(|| {
            let mut s = crate::media::DecodeSpec::new(m, w, h);
            s.deep = true;
            crate::media::StreamDecoder::new(s)
        });
        // plugins look at neighbouring pictures: those just read are still there
        let tick = (t * 1000.0).round() as i64;
        let mem = self.recent.entry(clip).or_default();
        if let Some(f) = mem.iter().find(|f| f.0 == tick) {
            return Some(f.1.clone());
        }
        let f = d.frame_at(t)?;
        mem.push_back((tick, f.clone()));
        while mem.len() > self.keep {
            mem.pop_front();
        }
        Some(f)
    }
    fn neighbours(&mut self, n: usize) {
        self.keep = self.keep.max((2 * n + 2).min(40));
    }
    fn image(&mut self, m: &MediaItem) -> Option<Arc<Frame>> {
        self.images.entry(m.id).or_insert_with(|| crate::media::load_image_of(m, 3840).map(Arc::new)).clone()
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
    fn ready(&self) -> bool {
        self.all_ready
    }
    fn not_ready(&mut self) {
        self.all_ready = false;
    }
    fn video(&mut self, clip: Id, m: &MediaItem, t: f64) -> Option<Arc<Frame>> {
        let proxy = if self.use_proxy { m.proxy.as_ref().filter(|p| std::path::Path::new(p).exists()) } else { None };
        let pm;
        let (m, media_key) = match proxy {
            Some(p) => {
                let mut x = m.clone();
                x.path = p.clone();
                // already developed
                x.ext.raw = None;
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
