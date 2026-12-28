//! Float image buffer and image operations: compositing with transforms, blend
//! modes, effects, text rendering and generators.
use crate::media::Frame;
use crate::model::*;
use std::sync::OnceLock;

#[derive(Clone)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[f32; 4]>,
}

/// Buffers of finished pictures. Fetching fresh memory from Windows for every picture
/// (33 MB in Full HD) takes longer than computing it.
static POOL: std::sync::Mutex<Vec<Vec<[f32; 4]>>> = std::sync::Mutex::new(Vec::new());
const POOL_PIXELS: usize = 20_000_000;

impl Drop for Img {
    fn drop(&mut self) {
        if self.px.len() < 200_000 {
            return;
        }
        if let Ok(mut p) = POOL.lock() {
            let have: usize = p.iter().map(|b| b.len()).sum();
            if have + self.px.len() > POOL_PIXELS && !p.is_empty() {
                // the oldest goes first, so sizes no longer in use disappear
                p.remove(0);
            }
            if have <= POOL_PIXELS {
                p.push(std::mem::take(&mut self.px));
            }
        }
    }
}

impl Img {
    pub fn new(w: usize, h: usize) -> Self {
        Self::filled(w, h, [0.0; 4])
    }
    pub fn filled(w: usize, h: usize, c: [f32; 4]) -> Self {
        match Self::reuse(w, h) {
            Some(mut i) => {
                par_rows(&mut i, |_, row| row.fill(c));
                i
            }
            None => Img { w, h, px: vec![c; w * h] },
        }
    }
    /// a used buffer with old content
    fn reuse(w: usize, h: usize) -> Option<Self> {
        if w * h < 200_000 {
            return None;
        }
        let mut p = POOL.lock().ok()?;
        let i = p.iter().position(|b| b.len() == w * h)?;
        Some(Img { w, h, px: p.swap_remove(i) })
    }
    fn is_opaque(&self) -> bool {
        self.px.iter().all(|p| p[3] >= 0.9999)
    }
    pub fn from_frame(f: &Frame) -> Self {
        let w = f.w;
        // every pixel is written below
        let mut o = Self::reuse(f.w, f.h).unwrap_or_else(|| Img::new(f.w, f.h));
        if f.deep.len() == f.w * f.h * 4 {
            const K: f32 = 1.0 / 65535.0;
            par_rows(&mut o, |y, row| {
                for (p, c) in row.iter_mut().zip(f.deep[y * w * 4..].chunks_exact(4)) {
                    *p = [c[0] as f32 * K, c[1] as f32 * K, c[2] as f32 * K, c[3] as f32 * K];
                }
            });
        } else {
            const K: f32 = 1.0 / 255.0;
            par_rows(&mut o, |y, row| {
                for (p, c) in row.iter_mut().zip(f.rgba[y * w * 4..].chunks_exact(4)) {
                    *p = [c[0] as f32 * K, c[1] as f32 * K, c[2] as f32 * K, c[3] as f32 * K];
                }
            });
        }
        o
    }
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut out = vec![255u8; self.w * self.h * 4];
        par_bytes(&mut out, self.w * 4, |y, row| {
            for (o, p) in row.chunks_exact_mut(4).zip(&self.px[y * self.w..]) {
                o[0] = (p[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                o[1] = (p[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                o[2] = (p[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        });
        out
    }
    /// 16 bit little endian, optionally with alpha
    pub fn to_rgba16(&self, alpha: bool) -> Vec<u8> {
        let mut out = vec![255u8; self.w * self.h * 8];
        par_bytes(&mut out, self.w * 8, |y, row| {
            for (o, p) in row.chunks_exact_mut(8).zip(&self.px[y * self.w..]) {
                for c in 0..if alpha { 4 } else { 3 } {
                    let v = (p[c].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
                    o[c * 2..c * 2 + 2].copy_from_slice(&v.to_le_bytes());
                }
            }
        });
        out
    }
    /// half size (box average), for clean downscaling
    pub fn half(&self) -> Img {
        let mut o = Img::new((self.w / 2).max(1), (self.h / 2).max(1));
        par_rows(&mut o, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let (a, b) = (x as i64 * 2, y as i64 * 2);
                let (q, r, s, t) = (self.get(a, b), self.get(a + 1, b), self.get(a, b + 1), self.get(a + 1, b + 1));
                for c in 0..4 {
                    p[c] = (q[c] + r[c] + s[c] + t[c]) * 0.25;
                }
            }
        });
        o
    }
    #[inline]
    pub fn get(&self, x: i64, y: i64) -> [f32; 4] {
        let x = x.clamp(0, self.w as i64 - 1) as usize;
        let y = y.clamp(0, self.h as i64 - 1) as usize;
        self.px[y * self.w + x]
    }
    pub fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let (xi, yi) = (x0 as i64, y0 as i64);
        let a = self.get(xi, yi);
        let b = self.get(xi + 1, yi);
        let c = self.get(xi, yi + 1);
        let d = self.get(xi + 1, yi + 1);
        let mut o = [0.0; 4];
        for i in 0..4 {
            o[i] = (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy;
        }
        o
    }
    pub fn resized(&self, w: usize, h: usize) -> Img {
        if w == self.w && h == self.h {
            return self.clone();
        }
        let mut o = Img::new(w, h);
        let sx = self.w as f32 / w as f32;
        let sy = self.h as f32 / h as f32;
        for y in 0..h {
            for x in 0..w {
                o.px[y * w + x] = self.sample((x as f32 + 0.5) * sx - 0.5, (y as f32 + 0.5) * sy - 0.5);
            }
        }
        o
    }
}

/// Run f over rows in parallel
pub fn par_rows<F>(img: &mut Img, f: F)
where
    F: Fn(usize, &mut [[f32; 4]]) + Sync,
{
    let w = img.w;
    let h = img.h;
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(16);
    let rows_per = h.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (ci, chunk) in img.px.chunks_mut(rows_per * w).enumerate() {
            let f = &f;
            s.spawn(move || {
                for (ri, row) in chunk.chunks_mut(w).enumerate() {
                    f(ci * rows_per + ri, row);
                }
            });
        }
    });
}

/// Run f over rows of a byte buffer in parallel
pub fn par_bytes<F>(buf: &mut [u8], stride: usize, f: F)
where
    F: Fn(usize, &mut [u8]) + Sync,
{
    let h = buf.len() / stride.max(1);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(16);
    let rows_per = h.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (ci, chunk) in buf.chunks_mut(rows_per * stride).enumerate() {
            let f = &f;
            s.spawn(move || {
                for (ri, row) in chunk.chunks_mut(stride).enumerate() {
                    f(ci * rows_per + ri, row);
                }
            });
        }
    });
}

#[inline]
pub fn luma(p: &[f32; 4]) -> f32 {
    0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
}

#[inline]
fn blend_ch(mode: CompositeMode, b: f32, s: f32) -> f32 {
    match mode {
        CompositeMode::Normal => s,
        CompositeMode::Add => b + s,
        CompositeMode::Multiply => b * s,
        CompositeMode::Screen => 1.0 - (1.0 - b) * (1.0 - s),
        CompositeMode::Overlay => {
            if b < 0.5 {
                2.0 * b * s
            } else {
                1.0 - 2.0 * (1.0 - b) * (1.0 - s)
            }
        }
        CompositeMode::Darken => b.min(s),
        CompositeMode::Lighten => b.max(s),
        CompositeMode::Difference => (b - s).abs(),
        CompositeMode::Subtract => (b - s).max(0.0),
        CompositeMode::Divide => {
            if s <= 0.001 {
                if b <= 0.0 {
                    0.0
                } else {
                    1.0
                }
            } else {
                (b / s).min(1.0)
            }
        }
        CompositeMode::ColorDodge => {
            if b <= 0.0 {
                0.0
            } else if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }
        CompositeMode::ColorBurn => {
            if b >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - b) / s).min(1.0)
            }
        }
        CompositeMode::LinearBurn => (b + s - 1.0).max(0.0),
        CompositeMode::HardLight => blend_ch(CompositeMode::Overlay, s, b),
        CompositeMode::SoftLight => {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.max(0.0).sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        CompositeMode::Exclusion => b + s - 2.0 * b * s,
        // handled per pixel in blend_px
        CompositeMode::Hue | CompositeMode::Saturation | CompositeMode::Color | CompositeMode::Luminosity => s,
    }
}

fn lum3(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}
fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum3(c);
    let c = c.map(|v| v + d);
    let l = lum3(c);
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if n < 0.0 && l > n {
        return c.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1.0 && x > l {
        return c.map(|v| l + (v - l) * (1.0 - l) / (x - l));
    }
    c
}
fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if x - n < 1e-6 {
        return [0.0; 3];
    }
    c.map(|v| (v - n) * s / (x - n))
}

#[inline]
fn blend_px(mode: CompositeMode, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    let sat = |c: [f32; 3]| c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
    match mode {
        CompositeMode::Normal => s,
        CompositeMode::Hue => set_lum(set_sat(s, sat(b)), lum3(b)),
        CompositeMode::Saturation => set_lum(set_sat(b, sat(s)), lum3(b)),
        CompositeMode::Color => set_lum(s, lum3(b)),
        CompositeMode::Luminosity => set_lum(b, lum3(s)),
        _ => [0, 1, 2].map(|i| blend_ch(mode, b[i], s[i])),
    }
}

/// Composite `src` over `dst` with the clip transform. The source is fitted into
/// the destination (keeping aspect ratio), then zoomed/moved/rotated.
/// pos is in destination pixels at project resolution scaled by `scale`.
/// Same as `composite`, but takes the picture over as it is when nothing has to be computed.
pub fn place(dst: &mut Img, src: Img, t: &Transform, opacity: f32, scale: f32) {
    if t.is_identity() && t.composite == CompositeMode::Normal && opacity >= 1.0 && src.w == dst.w && src.h == dst.h && src.is_opaque() {
        *dst = src;
    } else {
        composite(dst, &src, t, opacity, scale);
    }
}
pub fn composite(dst: &mut Img, src: &Img, t: &Transform, opacity: f32, scale: f32) {
    let (dw, dh) = (dst.w as f32, dst.h as f32);
    let fit = (dw / src.w as f32).min(dh / src.h as f32);
    if fit * t.zoom_x.max(t.zoom_y) <= 0.5 && src.w > 8 && src.h > 8 {
        // strong reduction: average first, otherwise fine detail flickers
        return composite(dst, &src.half(), t, opacity, scale);
    }
    let sx = fit * t.zoom_x.max(0.001) * if t.flip_h { -1.0 } else { 1.0 };
    let sy = fit * t.zoom_y.max(0.001) * if t.flip_v { -1.0 } else { 1.0 };
    let cx = dw / 2.0 + t.pos_x * scale;
    let cy = dh / 2.0 - t.pos_y * scale;
    let (sin, cos) = (-t.rotation.to_radians()).sin_cos();
    let crop_l = t.crop_left * scale / fit;
    let crop_r = src.w as f32 - t.crop_right * scale / fit;
    let crop_t = t.crop_top * scale / fit;
    let crop_b = src.h as f32 - t.crop_bottom * scale / fit;
    let identity = t.is_identity() && src.w == dst.w && src.h == dst.h;
    let mode = t.composite;
    let sw = src.w as f32;
    let shh = src.h as f32;
    par_rows(dst, |y, row| {
        for (x, d) in row.iter_mut().enumerate() {
            let p = if identity {
                src.px[y * src.w + x]
            } else {
                let px = x as f32 + 0.5 - cx;
                let py = y as f32 + 0.5 - cy;
                let rx = px * cos - py * sin;
                let ry = px * sin + py * cos;
                let u = rx / sx + sw / 2.0;
                let v = ry / sy + shh / 2.0;
                if u < crop_l || v < crop_t || u >= crop_r || v >= crop_b {
                    continue;
                }
                let mut p = src.sample(u - 0.5, v - 0.5);
                // soft edge
                let edge = (u.min(sw - u)).min(v.min(shh - v)).clamp(0.0, 1.0);
                p[3] *= edge;
                p
            };
            let a = (p[3] * opacity).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            let q = [p[0], p[1], p[2]];
            if d[3] >= 0.9999 {
                let s = blend_px(mode, [d[0], d[1], d[2]], q);
                for i in 0..3 {
                    d[i] = d[i] * (1.0 - a) + s[i] * a;
                }
            } else {
                // straight alpha over a transparent layer
                let o = a + d[3] * (1.0 - a);
                let s = if d[3] <= 0.0 { q } else { blend_px(mode, [d[0], d[1], d[2]], q) };
                for i in 0..3 {
                    d[i] = (s[i] * a + d[i] * d[3] * (1.0 - a)) / o;
                }
                d[3] = o;
            }
        }
    });
}

/// Blend two images: out = a*(1-t) + b*t (weighted by their alpha)
pub fn mix(a: &Img, b: &Img, t: f32) -> Img {
    let w = a.w;
    let mut o = a.clone();
    par_rows(&mut o, |y, row| {
        for (p, q) in row.iter_mut().zip(&b.px[y * w..]) {
            *p = mix_px(*p, *q, t);
        }
    });
    o
}

#[inline]
pub fn mix_px(p: [f32; 4], q: [f32; 4], t: f32) -> [f32; 4] {
    let (wa, wb) = (p[3] * (1.0 - t), q[3] * t);
    let s = wa + wb;
    if s <= 0.0 {
        return [0.0; 4];
    }
    let (ka, kb) = (wa / s, wb / s);
    [p[0] * ka + q[0] * kb, p[1] * ka + q[1] * kb, p[2] * ka + q[2] * kb, s]
}

/// Apply transition between outgoing `a` and incoming `b` at progress t (0..1)
pub fn transition(kind: TransitionKind, a: &Img, b: &Img, t: f32) -> Img {
    use TransitionKind as K;
    let t = t.clamp(0.0, 1.0);
    let w = a.w;
    let h = a.h;
    let (wf, hf) = (w as f32, h as f32);
    let per_px = |f: &(dyn Fn(f32, f32, usize) -> [f32; 4] + Sync)| {
        let mut o = Img::new(w, h);
        par_rows(&mut o, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                *p = f(x as f32, y as f32, y * w + x);
            }
        });
        o
    };
    // inside the frame or transparent
    let at = |i: &Img, x: f32, y: f32| if x < -0.5 || y < -0.5 || x > wf - 0.5 || y > hf - 0.5 { [0.0; 4] } else { i.sample(x, y) };
    match kind {
        K::CrossDissolve | K::AudioCrossfade => mix(a, b, t),
        K::SmoothCut => {
            let f = crate::flow::estimate(a, b);
            crate::flow::between(a, b, &f, t)
        }
        K::AdditiveDissolve => {
            let (ka, kb) = (((1.0 - t) * 2.0).min(1.0), (t * 2.0).min(1.0));
            per_px(&|_, _, i| {
                let (p, q) = (a.px[i], b.px[i]);
                [p[0] * p[3] * ka + q[0] * q[3] * kb, p[1] * p[3] * ka + q[1] * q[3] * kb, p[2] * p[3] * ka + q[2] * q[3] * kb, (p[3] * ka + q[3] * kb).min(1.0)]
            })
        }
        K::BlurDissolve => {
            let r = (1.0 - (2.0 * t - 1.0).abs()) * wf * 0.03;
            mix(&blur(a, r), &blur(b, r), smoothstep(0.25, 0.75, t))
        }
        K::DipToBlack | K::DipToWhite => {
            let c = if kind == K::DipToBlack { 0.0 } else { 1.0 };
            let col = Img::filled(w, h, [c, c, c, 1.0]);
            if t < 0.5 {
                mix(a, &col, t * 2.0)
            } else {
                mix(&col, b, (t - 0.5) * 2.0)
            }
        }
        K::WipeLeft | K::WipeRight | K::WipeUp | K::WipeDown | K::WipeDiagonal | K::WipeClock | K::BarnDoor | K::Blinds | K::Checker | K::IrisCircle | K::IrisDiamond | K::IrisRect => {
            let soft = 0.02;
            let maxr = (wf * wf + hf * hf).sqrt() / 2.0;
            per_px(&|x, y, i| {
                let (dx, dy) = (x - wf / 2.0, y - hf / 2.0);
                let v = match kind {
                    K::WipeLeft => 1.0 - x / wf,
                    K::WipeRight => x / wf,
                    K::WipeUp => 1.0 - y / hf,
                    K::WipeDown => y / hf,
                    K::WipeDiagonal => (x / wf + y / hf) / 2.0,
                    K::WipeClock => (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0),
                    K::BarnDoor => dx.abs() / (wf / 2.0),
                    K::Blinds => (y / hf * 10.0).fract(),
                    K::Checker => {
                        let (cx, cy) = (x / wf * 12.0, y / hf * 7.0);
                        let odd = (cx as i32 + cy as i32) % 2;
                        (cx.fract() + odd as f32) / 2.0
                    }
                    K::IrisDiamond => (dx.abs() / wf + dy.abs() / hf).min(1.0),
                    K::IrisRect => (dx.abs() / (wf / 2.0)).max(dy.abs() / (hf / 2.0)),
                    _ => (dx * dx + dy * dy).sqrt() / maxr,
                };
                let m = ((t * (1.0 + soft) - v) / soft).clamp(0.0, 1.0);
                mix_px(a.px[i], b.px[i], m)
            })
        }
        K::PushLeft | K::PushRight | K::PushUp | K::PushDown | K::SlideLeft | K::SlideRight => {
            let e = smoothstep(0.0, 1.0, t);
            let (ux, uy) = match kind {
                K::PushLeft | K::SlideLeft => (-1.0, 0.0),
                K::PushRight | K::SlideRight => (1.0, 0.0),
                K::PushUp => (0.0, -1.0),
                _ => (0.0, 1.0),
            };
            let push = !matches!(kind, K::SlideLeft | K::SlideRight);
            let (ox, oy) = ((ux * wf * (e - 1.0)).round(), (uy * hf * (e - 1.0)).round());
            let (ax, ay) = if push { ((ux * wf * e).round(), (uy * hf * e).round()) } else { (0.0, 0.0) };
            per_px(&|x, y, _| {
                let (bx, by) = (x - ox, y - oy);
                if bx >= 0.0 && by >= 0.0 && bx < wf && by < hf {
                    let q = b.get(bx as i64, by as i64);
                    if push {
                        return q;
                    }
                    return mix_px(at(a, x, y), [q[0], q[1], q[2], 1.0], q[3]);
                }
                at(a, x - ax, y - ay)
            })
        }
        K::ZoomCross => {
            let e = smoothstep(0.0, 1.0, t);
            let (za, zb) = (1.0 + e * 1.5, 0.4 + 0.6 * e);
            per_px(&|x, y, _| {
                let (dx, dy) = (x - wf / 2.0, y - hf / 2.0);
                let p = at(a, dx / za + wf / 2.0, dy / za + hf / 2.0);
                let q = at(b, dx / zb + wf / 2.0, dy / zb + hf / 2.0);
                mix_px(p, q, e)
            })
        }
        K::Spin => {
            let e = smoothstep(0.0, 1.0, t);
            let turn = |i: &Img, x: f32, y: f32, ang: f32, z: f32| {
                let (s, c) = ang.sin_cos();
                let (dx, dy) = ((x - wf / 2.0) / z, (y - hf / 2.0) / z);
                at(i, dx * c + dy * s + wf / 2.0, -dx * s + dy * c + hf / 2.0)
            };
            per_px(&|x, y, _| {
                let p = turn(a, x, y, e * 3.0, 1.0 - e * 0.7);
                let q = turn(b, x, y, (e - 1.0) * 3.0, 0.3 + e * 0.7);
                mix_px(p, q, smoothstep(0.3, 0.7, t))
            })
        }
    }
}

// ------------------------------------------------------------------ blur / spatial ops

fn box_blur_h(src: &Img, r: usize) -> Img {
    let mut o = src.clone();
    let w = src.w;
    let rf = (2 * r + 1) as f32;
    par_rows(&mut o, |y, row| {
        let line = &src.px[y * w..(y + 1) * w];
        let mut acc = [0.0f32; 4];
        for k in 0..=2 * r {
            let xi = (k as i64 - r as i64).clamp(0, w as i64 - 1) as usize;
            for c in 0..4 {
                acc[c] += line[xi][c];
            }
        }
        for x in 0..w {
            for c in 0..4 {
                row[x][c] = acc[c] / rf;
            }
            let add = (x + r + 1).min(w - 1);
            let sub = (x as i64 - r as i64).max(0) as usize;
            for c in 0..4 {
                acc[c] += line[add][c] - line[sub][c];
            }
        }
    });
    o
}

fn transpose(src: &Img) -> Img {
    let mut o = Img::new(src.h, src.w);
    let sw = src.w;
    par_rows(&mut o, |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            *p = src.px[x * sw + y];
        }
    });
    o
}

pub fn blur(src: &Img, radius: f32) -> Img {
    if radius < 0.5 {
        return src.clone();
    }
    let r = (radius / 1.7).round().max(1.0) as usize;
    let mut a = src.clone();
    for _ in 0..3 {
        a = box_blur_h(&a, r);
    }
    let mut t = transpose(&a);
    for _ in 0..3 {
        t = box_blur_h(&t, r);
    }
    transpose(&t)
}

pub fn sharpen(src: &Img, amount: f32, radius: f32) -> Img {
    let b = blur(src, radius.max(1.0));
    let mut o = src.clone();
    let w = src.w;
    par_rows(&mut o, |y, row| {
        for (p, q) in row.iter_mut().zip(&b.px[y * w..]) {
            for c in 0..3 {
                p[c] += (p[c] - q[c]) * amount * 2.0;
            }
        }
    });
    o
}

fn hash(x: u32, y: u32, s: u32) -> f32 {
    let mut h = x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263) ^ s.wrapping_mul(2246822519);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65535.0
}

pub fn apply_fx(img: &mut Img, fx: &Fx, frame: i64, scale: f32) {
    if !fx.enabled {
        return;
    }
    let a = fx.amount;
    let (w, h) = (img.w, img.h);
    let (wf, hf) = (w as f32, h as f32);
    let (p0, p1, p2, p3) = (fx.get(0), fx.get(1), fx.get(2), fx.get(3));
    // smooth random value over time
    let wobble = |tempo: f32, k: u32| {
        let t = frame as f32 * tempo * 0.3;
        let i = t.floor();
        let (a, b) = (hash(i as i32 as u32, k, 77), hash(i as i32 as u32 + 1, k, 77));
        a + (b - a) * smoothstep(0.0, 1.0, t - i) - 0.5
    };
    match fx.kind {
        // runs in its own process, see ofx.rs
        FxKind::Plugin => {}
        FxKind::GaussianBlur => *img = blur(img, a * scale),
        FxKind::Sharpen => *img = sharpen(img, a, 1.5 * scale),
        FxKind::Vignette => {
            par_rows(img, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let dx = (x as f32 / w as f32 - 0.5) * 2.0;
                    let dy = (y as f32 / h as f32 - 0.5) * 2.0;
                    let d = (dx * dx + dy * dy).sqrt() / 1.414;
                    let f = 1.0 - a * smoothstep(p0, p0 + p1.max(0.01), d);
                    for c in 0..3 {
                        p[c] *= f;
                    }
                }
            });
        }
        FxKind::BlackWhite => {
            for p in img.px.iter_mut() {
                let l = luma(p);
                for c in 0..3 {
                    p[c] = p[c] * (1.0 - a) + l * a;
                }
            }
        }
        FxKind::Sepia => {
            for p in img.px.iter_mut() {
                let l = luma(p);
                let s = [l * 1.07 + 0.05, l * 0.9 + 0.02, l * 0.68];
                for c in 0..3 {
                    p[c] = p[c] * (1.0 - a) + s[c] * a;
                }
            }
        }
        FxKind::Invert => {
            for p in img.px.iter_mut() {
                for c in 0..3 {
                    p[c] = p[c] * (1.0 - a) + (1.0 - p[c]) * a;
                }
            }
        }
        FxKind::Mosaic => {
            let b = (a * scale).max(2.0) as usize;
            let src = img.clone();
            par_rows(img, |y, row| {
                let by = (y / b) * b + b / 2;
                for (x, p) in row.iter_mut().enumerate() {
                    let bx = (x / b) * b + b / 2;
                    *p = src.get(bx as i64, by as i64);
                }
            });
        }
        FxKind::FilmGrain => {
            let s = frame as u32;
            par_rows(img, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let g = (p0 * scale).max(1.0);
                    let (gx, gy) = ((x as f32 / g) as u32, (y as f32 / g) as u32);
                    let n = hash(gx, gy, s) - 0.5;
                    for c in 0..3 {
                        let nc = if p1 > 0.0 { n + (hash(gx, gy, s ^ (0x5000 + c as u32)) - 0.5 - n) * p1 } else { n };
                        p[c] += nc * a;
                    }
                }
            });
        }
        FxKind::MirrorH => {
            for y in 0..h {
                for x in w / 2..w {
                    img.px[y * w + x] = img.px[y * w + (w - 1 - x)];
                }
            }
        }
        FxKind::Glow => {
            let mut bright = img.clone();
            for p in bright.px.iter_mut() {
                let l = luma(p);
                let k = ((l - p0) / (1.0 - p0).max(0.05)).clamp(0.0, 1.0);
                for c in 0..3 {
                    p[c] *= k;
                }
            }
            let g = blur(&bright, p1 * scale);
            for (p, q) in img.px.iter_mut().zip(g.px.iter()) {
                for c in 0..3 {
                    p[c] = 1.0 - (1.0 - p[c]) * (1.0 - q[c] * a * 1.5);
                }
            }
        }
        FxKind::Posterize => {
            let n = a.max(2.0);
            for p in img.px.iter_mut() {
                for c in 0..3 {
                    p[c] = (p[c] * n).floor() / (n - 1.0);
                }
            }
        }
        FxKind::EdgeDetect => {
            let src = img.clone();
            par_rows(img, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let (xi, yi) = (x as i64, y as i64);
                    let gx = luma(&src.get(xi + 1, yi)) - luma(&src.get(xi - 1, yi));
                    let gy = luma(&src.get(xi, yi + 1)) - luma(&src.get(xi, yi - 1));
                    let e = ((gx * gx + gy * gy).sqrt() * 3.0).min(1.0);
                    for c in 0..3 {
                        p[c] = p[c] * (1.0 - a) + e * a;
                    }
                }
            });
        }
        FxKind::ChromaKey => {
            // chroma plane (BT.709), rotated so that the key colour lies on the first axis
            let cbcr = |c: [f32; 3]| {
                let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                [(c[2] - y) / 1.8556, (c[0] - y) / 1.5748, y]
            };
            let k = cbcr(crate::color::hsl_to_rgb(p0, 1.0, 0.5));
            let l = (k[0] * k[0] + k[1] * k[1]).sqrt().max(1e-6);
            let dir = [k[0] / l, k[1] / l];
            let thr = 0.015 + (1.0 - a) * 0.13;
            let soft = (p1 * 0.5).max(0.005);
            par_rows(img, |_, row| {
                for p in row.iter_mut() {
                    let c = cbcr([p[0], p[1], p[2]]);
                    let on = c[0] * dir[0] + c[1] * dir[1];
                    let off = (c[1] * dir[0] - c[0] * dir[1]).abs();
                    let m = on - off * 0.8;
                    let keep = 1.0 - smoothstep(thr, thr + soft, m);
                    if p3 >= 0.5 {
                        *p = [keep, keep, keep, 1.0];
                        continue;
                    }
                    let spill = (on - off * 0.5).max(0.0) * p2;
                    if spill > 0.0 {
                        let (cb, cr) = (c[0] - dir[0] * spill, c[1] - dir[1] * spill);
                        let (r, b) = (c[2] + 1.5748 * cr, c[2] + 1.8556 * cb);
                        p[0] = r;
                        p[2] = b;
                        p[1] = (c[2] - 0.2126 * r - 0.0722 * b) / 0.7152;
                    }
                    p[3] *= keep;
                }
            });
        }
        FxKind::LumaKey => par_rows(img, |_, row| {
            for p in row.iter_mut() {
                let mut k = smoothstep(a - p0 * 0.5, a + p0 * 0.5, luma(p));
                if p1 >= 0.5 {
                    k = 1.0 - k;
                }
                p[3] *= k;
            }
        }),
        FxKind::DirectionalBlur => {
            let len = a * scale;
            if len >= 1.0 {
                let (s, c) = p0.to_radians().sin_cos();
                let n = (len.ceil() as i32).clamp(2, 48);
                let src = img.clone();
                par_rows(img, |y, row| {
                    for (x, p) in row.iter_mut().enumerate() {
                        *p = average((0..n).map(|i| {
                            let d = (i as f32 / (n - 1) as f32 - 0.5) * len;
                            src.sample(x as f32 + c * d, y as f32 - s * d)
                        }));
                    }
                });
            }
        }
        FxKind::RadialBlur => {
            let (cx, cy) = (p0 * wf, p1 * hf);
            let src = img.clone();
            par_rows(img, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                    *p = average((0..24).map(|i| {
                        let k = 1.0 - a * 0.5 * i as f32 / 23.0;
                        src.sample(cx + dx * k, cy + dy * k)
                    }));
                }
            });
        }
        FxKind::LensDistortion => {
            let k = a * 0.5;
            warp(img, |x, y| {
                let (dx, dy) = ((x - wf / 2.0) / (wf / 2.0), (y - hf / 2.0) / (wf / 2.0));
                let r2 = dx * dx + dy * dy;
                // scaled so that the corners stay filled
                let f = (1.0 + k * r2) / (1.0 + k.max(0.0) * 1.32);
                (dx * f * wf / 2.0 + wf / 2.0, dy * f * wf / 2.0 + hf / 2.0)
            });
        }
        FxKind::ChromaticAberration => {
            let src = img.clone();
            par_rows(img, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let (dx, dy) = (x as f32 - wf / 2.0, y as f32 - hf / 2.0);
                    let k = a * 0.02;
                    p[0] = src.sample(wf / 2.0 + dx * (1.0 - k), hf / 2.0 + dy * (1.0 - k))[0];
                    p[2] = src.sample(wf / 2.0 + dx * (1.0 + k), hf / 2.0 + dy * (1.0 + k))[2];
                }
            });
        }
        FxKind::Halation => {
            let mut b = img.clone();
            par_rows(&mut b, |_, row| {
                for p in row.iter_mut() {
                    let k = smoothstep(p0, 1.0, luma(p)) * p[3];
                    *p = [k, k * 0.35, k * 0.12, 1.0];
                }
            });
            let g = blur(&b, p1 * scale);
            add_screen(img, &g, a);
        }
        FxKind::SkinSmooth => {
            let b = blur(img, p0 * scale);
            par_rows(img, |y, row| {
                for (p, q) in row.iter_mut().zip(&b.px[y * w..]) {
                    let (hu, sa, li) = crate::color::rgb_to_hsl([p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0), p[2].clamp(0.0, 1.0)]);
                    let dh = ((hu - p1 + 540.0).rem_euclid(360.0) - 180.0).abs();
                    let skin = (1.0 - smoothstep(18.0, 40.0, dh)) * smoothstep(0.08, 0.2, sa) * smoothstep(0.1, 0.25, li);
                    for c in 0..3 {
                        let d = q[c] - p[c];
                        // only fine, weak detail: eyes, lips and hair stay sharp
                        p[c] += d * a * skin * (1.0 - smoothstep(0.04, 0.12, d.abs()));
                    }
                }
            });
        }
        FxKind::Dehaze => {
            let mut d = img.clone();
            par_rows(&mut d, |_, row| {
                for p in row.iter_mut() {
                    let m = p[0].min(p[1]).min(p[2]);
                    *p = [m, m, m, 1.0];
                }
            });
            let d = blur(&d, 30.0 * scale);
            par_rows(img, |y, row| {
                for (p, q) in row.iter_mut().zip(&d.px[y * w..]) {
                    let t = (1.0 - a * 0.9 * q[0].clamp(0.0, 1.0)).max(0.15);
                    for c in 0..3 {
                        p[c] = (p[c] - 0.97) / t + 0.97;
                    }
                }
            });
        }
        FxKind::TiltShift => {
            let b1 = blur(img, a * scale * 0.4);
            let b2 = blur(img, a * scale);
            par_rows(img, |y, row| {
                let d = ((y as f32 / hf - p0).abs() - p1 * 0.5).max(0.0) / 0.3;
                let d = d.min(1.0) * 2.0;
                for (x, p) in row.iter_mut().enumerate() {
                    let (m, f) = (b1.px[y * w + x], b2.px[y * w + x]);
                    *p = if d < 1.0 { mix_px(*p, m, d) } else { mix_px(m, f, d - 1.0) };
                }
            });
        }
        FxKind::Emboss => {
            let src = img.clone();
            let o = scale.max(1.0);
            par_rows(img, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let (xf, yf) = (x as f32, y as f32);
                    let e = 0.5 + (luma(&src.sample(xf - o, yf - o)) - luma(&src.sample(xf + o, yf + o))) * 1.5;
                    for c in 0..3 {
                        p[c] += (e - p[c]) * a;
                    }
                }
            });
        }
        FxKind::Kaleidoscope => {
            let n = a.round().max(2.0);
            let seg = std::f32::consts::TAU / n;
            let rot = p0.to_radians();
            warp(img, |x, y| {
                let (dx, dy) = (x - wf / 2.0, y - hf / 2.0);
                let r = (dx * dx + dy * dy).sqrt();
                let t = (dy.atan2(dx) + rot).rem_euclid(seg);
                let t = if t > seg / 2.0 { seg - t } else { t };
                let m = |v: f32, n: f32| {
                    let v = v.rem_euclid(2.0 * n);
                    if v > n {
                        2.0 * n - v
                    } else {
                        v
                    }
                };
                (m(wf / 2.0 + r * t.cos(), wf), m(hf / 2.0 + r * t.sin(), hf))
            });
        }
        FxKind::Waves => {
            let ph = frame as f32 * p1 * 0.15;
            let k = std::f32::consts::TAU / (p0.max(0.01) * wf);
            let amp = a * 0.05 * wf;
            warp(img, |x, y| (x + (y * k + ph).sin() * amp, y + (x * k + ph * 0.8).sin() * amp * 0.6));
        }
        FxKind::Scanlines => {
            let d = (p0 * scale).max(2.0);
            par_rows(img, |y, row| {
                let f = 1.0 - a * (0.5 + 0.5 * (y as f32 / d * std::f32::consts::TAU).cos());
                for p in row.iter_mut() {
                    for c in 0..3 {
                        p[c] *= f;
                    }
                }
            });
        }
        FxKind::Glitch => {
            let src = img.clone();
            let s = (frame / 2) as u32;
            let band = (hf / 24.0).max(2.0);
            par_rows(img, |y, row| {
                let b = (y as f32 / band) as u32;
                let on = hash(b, s, 5) < a * 0.5;
                let sh = if on { ((hash(b, s, 9) - 0.5) * wf * 0.15 * a) as i64 } else { 0 };
                let split = ((hash(s, 3, 1) - 0.3) * wf * 0.01 * a) as i64;
                for (x, p) in row.iter_mut().enumerate() {
                    let (xi, yi) = (x as i64 + sh, y as i64);
                    let m = src.get(xi, yi);
                    *p = [src.get(xi + split, yi)[0], m[1], src.get(xi - split, yi)[2], m[3]];
                }
            });
        }
        FxKind::FilmDamage => {
            let f = frame as u32;
            let flick = 1.0 + (hash(f, 1, 2) - 0.5) * 0.15 * a;
            let scr: Vec<f32> = (0..3).filter(|i| hash(f / 7, *i, 8) < a * 0.7).map(|i| (hash(f / 7, i, 4) + (hash(f, i, 6) - 0.5) * 0.004) * wf).collect();
            let dust: Vec<(f32, f32, f32)> = (0..(12.0 * a) as u32).map(|i| (hash(f, i, 11) * wf, hash(f, i, 12) * hf, (0.5 + hash(f, i, 13) * 3.0) * scale.max(0.4))).collect();
            par_rows(img, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let g = 1.0 + (hash(x as u32, y as u32, f) - 0.5) * 0.2 * a;
                    let l = luma(p);
                    let warm = [l * 1.06 + 0.02, l * 0.95 + 0.01, l * 0.78];
                    for c in 0..3 {
                        p[c] = (p[c] + (warm[c] - p[c]) * a * 0.8) * flick * g;
                    }
                    let xf = x as f32;
                    if scr.iter().any(|s| (xf - s).abs() < 0.8 * scale.max(0.6)) {
                        for c in 0..3 {
                            p[c] += 0.25 * a;
                        }
                    }
                    if dust.iter().any(|d| (xf - d.0).powi(2) + (y as f32 - d.1).powi(2) < d.2 * d.2) {
                        for c in 0..3 {
                            p[c] *= 0.15;
                        }
                    }
                }
            });
        }
        FxKind::CameraShake => {
            let (dx, dy, r) = (wobble(p0, 1) * a * 0.1 * wf, wobble(p0, 2) * a * 0.1 * wf, wobble(p0, 3) * a * 0.08);
            let (s, c) = r.sin_cos();
            // zoomed in just enough to hide the border
            let z = 1.0 / (1.0 + a * 0.16);
            warp(img, |x, y| {
                let (u, v) = ((x - wf / 2.0) * z, (y - hf / 2.0) * z);
                (u * c - v * s + wf / 2.0 + dx * z, u * s + v * c + hf / 2.0 + dy * z)
            });
        }
        FxKind::Outline => {
            let b = a * hf;
            par_rows(img, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let d = (x as f32).min(wf - 1.0 - x as f32).min(y as f32).min(hf - 1.0 - y as f32);
                    let k = (b - d).clamp(0.0, 1.0);
                    if k > 0.0 {
                        *p = mix_px(*p, [p0, p1, p2, 1.0], k);
                    }
                }
            });
        }
        FxKind::RoundCorners => {
            let r = a * hf;
            par_rows(img, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let qx = ((x as f32 + 0.5 - wf / 2.0).abs() - wf / 2.0 + r).max(0.0);
                    let qy = ((y as f32 + 0.5 - hf / 2.0).abs() - hf / 2.0 + r).max(0.0);
                    p[3] *= (r - (qx * qx + qy * qy).sqrt() + 0.5).clamp(0.0, 1.0);
                }
            });
        }
        FxKind::DropShadow => {
            let (s, c) = p1.to_radians().sin_cos();
            let (ox, oy) = (c * p0 * hf, -s * p0 * hf);
            let mut m = Img::new(w, h);
            par_rows(&mut m, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let (sx, sy) = (x as f32 - ox, y as f32 - oy);
                    if sx >= 0.0 && sy >= 0.0 && sx < wf && sy < hf {
                        p[3] = img.get(sx as i64, sy as i64)[3];
                    }
                }
            });
            let m = blur(&m, p2 * scale);
            par_rows(img, |y, row| {
                for (p, q) in row.iter_mut().zip(&m.px[y * w..]) {
                    let sh = q[3] * a;
                    let o = p[3] + sh * (1.0 - p[3]);
                    if o > 0.0 {
                        for c in 0..3 {
                            p[c] = p[c] * p[3] / o;
                        }
                    }
                    p[3] = o;
                }
            });
        }
        FxKind::Flicker => {
            let g = 1.0 + wobble(p0 * 3.0, 4) * a;
            par_rows(img, |_, row| {
                for p in row.iter_mut() {
                    for c in 0..3 {
                        p[c] *= g;
                    }
                }
            });
        }
        FxKind::Thermal => {
            const RAMP: [[f32; 3]; 6] = [[0.0, 0.0, 0.1], [0.25, 0.0, 0.5], [0.8, 0.0, 0.4], [1.0, 0.45, 0.0], [1.0, 0.9, 0.1], [1.0, 1.0, 1.0]];
            par_rows(img, |_, row| {
                for p in row.iter_mut() {
                    let v = luma(p).clamp(0.0, 1.0) * 5.0;
                    let i = (v as usize).min(4);
                    for c in 0..3 {
                        let t = RAMP[i][c] + (RAMP[i + 1][c] - RAMP[i][c]) * (v - i as f32);
                        p[c] += (t - p[c]) * a;
                    }
                }
            });
        }
    }
}

/// alpha weighted average
fn average(it: impl Iterator<Item = [f32; 4]>) -> [f32; 4] {
    let mut s = [0.0f32; 4];
    let mut n = 0.0;
    for p in it {
        for c in 0..3 {
            s[c] += p[c] * p[3];
        }
        s[3] += p[3];
        n += 1.0;
    }
    if s[3] <= 0.0 {
        return [0.0; 4];
    }
    [s[0] / s[3], s[1] / s[3], s[2] / s[3], s[3] / n]
}

/// new picture where every pixel is fetched from f(x, y)
fn warp(img: &mut Img, f: impl Fn(f32, f32) -> (f32, f32) + Sync) {
    let src = img.clone();
    par_rows(img, |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            let (u, v) = f(x as f32, y as f32);
            *p = src.sample(u, v);
        }
    });
}

fn add_screen(img: &mut Img, g: &Img, a: f32) {
    let w = img.w;
    par_rows(img, |y, row| {
        for (p, q) in row.iter_mut().zip(&g.px[y * w..]) {
            for c in 0..3 {
                p[c] = 1.0 - (1.0 - p[c]) * (1.0 - (q[c] * a * 1.5).min(1.0));
            }
        }
    });
}

/// a plane turned in space (degrees), `dist` = camera distance in picture heights
pub fn plane3d(src: &Img, rx: f32, ry: f32, rz: f32, zoom: f32, dist: f32) -> Img {
    let (w, h) = (src.w, src.h);
    let (wf, hf) = (w as f32, h as f32);
    let ((sx, cx), (sy, cy), (sz, cz)) = (rx.to_radians().sin_cos(), ry.to_radians().sin_cos(), rz.to_radians().sin_cos());
    // columns: right and up vector of the plane
    let r = [cy * cz, cy * sz, -sy];
    let u = [sx * sy * cz - cx * sz, sx * sy * sz + cx * cz, sx * cy];
    let n = [r[1] * u[2] - r[2] * u[1], r[2] * u[0] - r[0] * u[2], r[0] * u[1] - r[1] * u[0]];
    let d = dist.max(0.3) * hf;
    let mut o = Img::new(w, h);
    par_rows(&mut o, |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            // ray from the camera (0, 0, -d) through the picture plane z = 0
            let dir = [(x as f32 + 0.5 - wf / 2.0) / zoom.max(0.01), (y as f32 + 0.5 - hf / 2.0) / zoom.max(0.01), d];
            let den = dir[0] * n[0] + dir[1] * n[1] + dir[2] * n[2];
            if den.abs() < 1e-5 {
                continue;
            }
            let t = d * n[2] / den;
            if t <= 0.0 {
                continue;
            }
            let q = [dir[0] * t, dir[1] * t, dir[2] * t - d];
            let a = q[0] * r[0] + q[1] * r[1] + q[2] * r[2] + wf / 2.0;
            let b = q[0] * u[0] + q[1] * u[1] + q[2] * u[2] + hf / 2.0;
            let e = (a + 0.5).min(wf - a + 0.5).min(b + 0.5).min(hf - b + 0.5).clamp(0.0, 1.0);
            if e > 0.0 {
                *p = src.sample(a - 0.5, b - 0.5);
                p[3] *= e;
            }
        }
    });
    o
}

/// soft clouds (fractal noise), `size` = features across the picture
pub fn clouds(w: usize, h: usize, size: f32, contrast: f32, t: f32, color: [u8; 4]) -> Img {
    let mut o = Img::new(w, h);
    let col = color.map(|c| c as f32 / 255.0);
    let vn = |x: f32, y: f32, z: f32| {
        let (xi, yi, zi) = (x.floor(), y.floor(), z.floor());
        let f = |v: f32| v * v * (3.0 - 2.0 * v);
        let (fx, fy, fz) = (f(x - xi), f(y - yi), f(z - zi));
        let g = |a: f32, b: f32, c: f32| hash((xi + a) as i32 as u32, (yi + b) as i32 as u32, (zi + c) as i32 as u32 ^ 0x9e37);
        let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let p = |c: f32| l(l(g(0.0, 0.0, c), g(1.0, 0.0, c), fx), l(g(0.0, 1.0, c), g(1.0, 1.0, c), fx), fy);
        l(p(0.0), p(1.0), fz)
    };
    par_rows(&mut o, |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            let (u, v) = (x as f32 / w as f32 * size, y as f32 / w as f32 * size);
            let (mut s, mut amp, mut k) = (0.0, 0.5, 1.0);
            for i in 0..5 {
                s += vn(u * k + t * 0.3, v * k + i as f32 * 17.0, t + i as f32 * 5.0) * amp;
                amp *= 0.5;
                k *= 2.0;
            }
            let m = ((s - 0.5) * (1.0 + contrast * 4.0) + 0.5).clamp(0.0, 1.0);
            *p = [col[0], col[1], col[2], col[3] * m];
        }
    });
    o
}

/// simple particle emitter, state depends only on the frame number
#[allow(clippy::too_many_arguments)]
pub fn particles(w: usize, h: usize, frame: f32, fps: f32, count: f32, size: f32, angle: f32, speed: f32, x0: f32, y0: f32, color: [u8; 4]) -> Img {
    let mut o = Img::new(w, h);
    let (wf, hf) = (w as f32, h as f32);
    let n = count.clamp(0.0, 4000.0) as u32;
    let life = 3.0f32;
    let now = frame / fps.max(1.0);
    let col = color.map(|c| c as f32 / 255.0);
    for i in 0..n {
        // every particle is born again after its life time
        let phase = hash(i, 1, 1) * life;
        let gen = ((now + phase) / life).floor();
        let age = (now + phase) - gen * life;
        let g = gen as i32 as u32;
        let a = (angle + (hash(i, g, 2) - 0.5) * 50.0).to_radians();
        let v = speed * (0.5 + hash(i, g, 3)) * hf;
        let x = wf * (0.5 + x0) + (hash(i, g, 4) - 0.5) * wf * 0.8 + a.cos() * v * age;
        let y = hf * (0.5 - y0) - a.sin() * v * age;
        let r = (size * hf * (0.4 + hash(i, g, 5))).max(0.7);
        let al = col[3] * smoothstep(0.0, 0.3, age) * (1.0 - smoothstep(life - 1.0, life, age));
        let (ax, bx) = (((x - r - 1.0).max(0.0)) as usize, ((x + r + 2.0).max(0.0) as usize).min(w));
        let (ay, by) = (((y - r - 1.0).max(0.0)) as usize, ((y + r + 2.0).max(0.0) as usize).min(h));
        for py in ay..by {
            for px in ax..bx {
                let d = ((px as f32 + 0.5 - x).powi(2) + (py as f32 + 0.5 - y).powi(2)).sqrt();
                let k = al * (1.0 - smoothstep(r * 0.4, r + 0.5, d));
                if k > 0.0 {
                    let p = &mut o.px[py * w + px];
                    *p = [col[0], col[1], col[2], p[3] + k * (1.0 - p[3])];
                }
            }
        }
    }
    o
}

#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ------------------------------------------------------------------ text

pub struct Fonts {
    pub regular: ab_glyph::FontVec,
    pub bold: ab_glyph::FontVec,
}

pub fn fonts() -> &'static Fonts {
    static F: OnceLock<Fonts> = OnceLock::new();
    F.get_or_init(|| {
        let load = |names: &[&str]| -> ab_glyph::FontVec {
            for n in names {
                let p = format!("C:\\Windows\\Fonts\\{n}");
                if let Ok(b) = std::fs::read(&p) {
                    if let Ok(f) = ab_glyph::FontVec::try_from_vec(b) {
                        return f;
                    }
                }
            }
            ab_glyph::FontVec::try_from_vec(epaint_default_fonts::UBUNTU_LIGHT.to_vec()).unwrap()
        };
        Fonts { regular: load(&["segoeui.ttf", "arial.ttf"]), bold: load(&["segoeuib.ttf", "arialbd.ttf", "segoeui.ttf"]) }
    })
}

#[inline]
fn over_px(p: [f32; 4], c: [f32; 3], a: f32) -> [f32; 4] {
    let o = a + p[3] * (1.0 - a);
    if o <= 0.0 {
        return p;
    }
    let k = p[3] * (1.0 - a);
    [(p[0] * k + c[0] * a) / o, (p[1] * k + c[1] * a) / o, (p[2] * k + c[2] * a) / o, o]
}

/// Draw multi-line text centred at (cx, cy) in pixels. Returns the text box.
pub fn draw_text(
    img: &mut Img,
    text: &str,
    px_size: f32,
    cx: f32,
    cy: f32,
    color: [u8; 4],
    bold: bool,
    tracking: f32,
    bg: Option<[u8; 4]>,
) {
    use ab_glyph::{Font, ScaleFont};
    let f = fonts();
    let font = if bold { &f.bold } else { &f.regular };
    let sf = font.as_scaled(px_size.max(1.0));
    let lines: Vec<&str> = text.split('\n').collect();
    let line_h = sf.height() + sf.line_gap();
    let widths: Vec<f32> = lines
        .iter()
        .map(|l| {
            let mut w = 0.0;
            let mut prev = None;
            for ch in l.chars() {
                let id = sf.glyph_id(ch);
                if let Some(p) = prev {
                    w += sf.kern(p, id);
                }
                w += sf.h_advance(id) + tracking * px_size;
                prev = Some(id);
            }
            w
        })
        .collect();
    let total_h = line_h * lines.len() as f32;
    let maxw = widths.iter().cloned().fold(0.0, f32::max);
    let top = cy - total_h / 2.0;
    if let Some(bgc) = bg {
        let pad = px_size * 0.35;
        let x0 = (cx - maxw / 2.0 - pad).max(0.0) as usize;
        let x1 = ((cx + maxw / 2.0 + pad) as usize).min(img.w);
        let y0 = (top - pad * 0.5).max(0.0) as usize;
        let y1 = ((top + total_h + pad * 0.5) as usize).min(img.h);
        let a = bgc[3] as f32 / 255.0;
        for y in y0..y1 {
            for x in x0..x1 {
                let p = &mut img.px[y * img.w + x];
                *p = over_px(*p, [bgc[0] as f32 / 255.0, bgc[1] as f32 / 255.0, bgc[2] as f32 / 255.0], a);
            }
        }
    }
    let col = [color[0] as f32 / 255.0, color[1] as f32 / 255.0, color[2] as f32 / 255.0];
    let ca = color[3] as f32 / 255.0;
    for (li, l) in lines.iter().enumerate() {
        let mut x = cx - widths[li] / 2.0;
        let baseline = top + li as f32 * line_h + sf.ascent();
        let mut prev = None;
        for ch in l.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            let g = id.with_scale_and_position(px_size, ab_glyph::point(x, baseline));
            if let Some(og) = font.outline_glyph(g) {
                let bb = og.px_bounds();
                let (w, h) = (img.w as i64, img.h as i64);
                og.draw(|gx, gy, cov| {
                    let px = bb.min.x as i64 + gx as i64;
                    let py = bb.min.y as i64 + gy as i64;
                    if px >= 0 && py >= 0 && px < w && py < h {
                        let p = &mut img.px[py as usize * img.w + px as usize];
                        *p = over_px(*p, col, cov * ca);
                    }
                });
            }
            x += sf.h_advance(id) + tracking * px_size;
            prev = Some(id);
        }
    }
}

// ------------------------------------------------------------------ generators

pub fn render_generator(kind: GeneratorKind, s: &GeneratorSettings, w: usize, h: usize, frame: i64) -> Img {
    let mut img = Img::new(w, h);
    let c = |v: [u8; 3]| [v[0] as f32 / 255.0, v[1] as f32 / 255.0, v[2] as f32 / 255.0, 1.0];
    let (a, b, cc, d) = (c(s.color_a), c(s.color_b), c(s.color_c), c(s.color_d));
    let ang = s.angle.to_radians();
    par_rows(&mut img, |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            let u = x as f32 / w as f32;
            let v = y as f32 / h as f32;
            *p = match kind {
                GeneratorKind::SolidColor => a,
                // rendered by the compositor (works on the picture below)
                GeneratorKind::Adjustment => [0.0; 4],
                GeneratorKind::ColorBars => {
                    if v < 0.67 {
                        let bars = [
                            [0.75, 0.75, 0.75],
                            [0.75, 0.75, 0.0],
                            [0.0, 0.75, 0.75],
                            [0.0, 0.75, 0.0],
                            [0.75, 0.0, 0.75],
                            [0.75, 0.0, 0.0],
                            [0.0, 0.0, 0.75],
                        ];
                        let i = ((u * 7.0) as usize).min(6);
                        [bars[i][0], bars[i][1], bars[i][2], 1.0]
                    } else if v < 0.75 {
                        let bars = [
                            [0.0, 0.0, 0.75],
                            [0.075, 0.075, 0.075],
                            [0.75, 0.0, 0.75],
                            [0.075, 0.075, 0.075],
                            [0.0, 0.75, 0.75],
                            [0.075, 0.075, 0.075],
                            [0.75, 0.75, 0.75],
                        ];
                        let i = ((u * 7.0) as usize).min(6);
                        [bars[i][0], bars[i][1], bars[i][2], 1.0]
                    } else {
                        let i = (u * 6.0) as usize;
                        match i {
                            0 => [0.0, 0.13, 0.3, 1.0],
                            1 => [1.0, 1.0, 1.0, 1.0],
                            2 => [0.2, 0.0, 0.42, 1.0],
                            _ => {
                                let g = if i == 4 { 0.035 } else { 0.075 };
                                [g, g, g, 1.0]
                            }
                        }
                    }
                }
                GeneratorKind::Gradient => {
                    let t = ((u - 0.5) * ang.cos() + (v - 0.5) * ang.sin() + 0.5).clamp(0.0, 1.0);
                    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, 1.0]
                }
                GeneratorKind::FourColor => {
                    let top = [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, a[2] + (b[2] - a[2]) * u];
                    let bot = [cc[0] + (d[0] - cc[0]) * u, cc[1] + (d[1] - cc[1]) * u, cc[2] + (d[2] - cc[2]) * u];
                    [top[0] + (bot[0] - top[0]) * v, top[1] + (bot[1] - top[1]) * v, top[2] + (bot[2] - top[2]) * v, 1.0]
                }
                GeneratorKind::Noise => {
                    let n = hash(x as u32, y as u32, frame as u32);
                    [n, n, n, 1.0]
                }
                GeneratorKind::Grid => {
                    let gx = (x % (w / 16).max(1)) == 0;
                    let gy = (y % (h / 9).max(1)) == 0;
                    if gx || gy {
                        b
                    } else {
                        a
                    }
                }
            };
        }
    });
    img
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pic() -> Img {
        let mut i = Img::new(96, 54);
        for y in 0..54 {
            for x in 0..96 {
                i.px[y * 96 + x] = [x as f32 / 95.0, y as f32 / 53.0, ((x / 8 + y / 8) % 2) as f32, 1.0];
            }
        }
        i
    }
    #[test]
    fn transitions_start_with_a_and_end_with_b() {
        let (a, b) = (Img::filled(96, 54, [1.0, 0.0, 0.0, 1.0]), Img::filled(96, 54, [0.0, 0.0, 1.0, 1.0]));
        for k in TransitionKind::VIDEO {
            for (t, want) in [(0.0, &a), (1.0, &b)] {
                let o = transition(k, &a, &b, t);
                let bad = o.px.iter().zip(&want.px).filter(|(p, q)| (0..4).any(|c| (p[c] - q[c]).abs() > 0.02)).count();
                assert!(bad < 96 * 54 / 40, "{} bei {t}: {bad} falsche Pixel", k.name());
            }
            let m = transition(k, &a, &b, 0.5);
            assert!(m.px.iter().all(|p| p.iter().all(|v| v.is_finite())), "{}", k.name());
        }
    }
    #[test]
    fn effects_do_something_and_stay_finite() {
        for k in FxKind::ALL {
            let mut f = Fx::new(k);
            if k == FxKind::GaussianBlur {
                f.amount = 5.0;
            }
            let mut d = 0f32;
            // several frames: random effects may be close to neutral in a single one
            for frame in [1, 7, 12, 20] {
                let mut i = pic();
                apply_fx(&mut i, &f, frame, 1.0);
                assert!(i.px.iter().all(|p| p.iter().all(|v| v.is_finite())), "{}", k.name());
                d = d.max(i.px.iter().zip(&pic().px).map(|(p, q)| (0..4).map(|c| (p[c] - q[c]).abs()).sum::<f32>()).sum());
            }
            if k != FxKind::DropShadow && k != FxKind::SkinSmooth {
                assert!(d > 1.0, "{} aendert nichts", k.name());
            }
        }
    }
    #[test]
    fn green_screen_is_keyed_and_skin_stays() {
        for green in [[0.1, 0.8, 0.15], [0.25, 0.6, 0.25], [0.05, 0.4, 0.1]] {
            let mut i = Img::filled(8, 8, [green[0], green[1], green[2], 1.0]);
            i.px[0] = [0.8, 0.6, 0.5, 1.0];
            i.px[1] = [0.5, 0.5, 0.5, 1.0];
            i.px[2] = [0.1, 0.15, 0.5, 1.0];
            apply_fx(&mut i, &Fx::new(FxKind::ChromaKey), 0, 1.0);
            assert!(i.px[20][3] < 0.05, "Gruen {green:?} bleibt mit {}", i.px[20][3]);
            for k in 0..3 {
                assert!(i.px[k][3] > 0.99, "Pixel {k} verloren: {:?}", i.px[k]);
            }
            assert!((i.px[0][0] - 0.8).abs() < 0.01);
        }
    }
    #[test]
    fn blend_modes_have_the_known_results() {
        let f = |m, b: f32, s: f32| blend_px(m, [b; 3], [s; 3])[0];
        assert!((f(CompositeMode::Subtract, 0.7, 0.2) - 0.5).abs() < 1e-6);
        assert!((f(CompositeMode::ColorDodge, 0.4, 0.5) - 0.8).abs() < 1e-6);
        assert!((f(CompositeMode::ColorBurn, 0.8, 0.5) - 0.6).abs() < 1e-6);
        assert!((f(CompositeMode::HardLight, 0.5, 0.25) - 0.25).abs() < 1e-6);
        let c = blend_px(CompositeMode::Color, [0.5; 3], [0.8, 0.2, 0.2]);
        assert!((lum3(c) - 0.5).abs() < 1e-4 && c[0] > c[1] + 0.3, "{c:?}");
        for m in CompositeMode::ALL {
            for b in [0.0, 0.3, 1.0] {
                for s in [0.0, 0.6, 1.0] {
                    assert!(blend_px(m, [b, 0.2, 0.9], [s, 0.5, 0.1]).iter().all(|v| v.is_finite()), "{}", m.name());
                }
            }
        }
    }
    #[test]
    fn plane_without_rotation_is_the_picture() {
        let p = pic();
        let o = plane3d(&p, 0.0, 0.0, 0.0, 1.0, 1.5);
        assert!((o.px[27 * 96 + 48][0] - p.px[27 * 96 + 48][0]).abs() < 0.02);
        let o = plane3d(&p, 0.0, 60.0, 0.0, 1.0, 1.5);
        assert!(o.px[27 * 96 + 2][3] < 0.1 && o.px[27 * 96 + 48][3] > 0.9);
    }
}
