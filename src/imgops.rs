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

impl Img {
    pub fn new(w: usize, h: usize) -> Self {
        Img { w, h, px: vec![[0.0, 0.0, 0.0, 0.0]; w * h] }
    }
    pub fn filled(w: usize, h: usize, c: [f32; 4]) -> Self {
        Img { w, h, px: vec![c; w * h] }
    }
    pub fn from_frame(f: &Frame) -> Self {
        let px = f
            .rgba
            .chunks_exact(4)
            .map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0])
            .collect();
        Img { w: f.w, h: f.h, px }
    }
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.w * self.h * 4);
        for p in &self.px {
            out.push((p[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            out.push((p[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            out.push((p[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            out.push(255);
        }
        out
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
    }
}

/// Composite `src` over `dst` with the clip transform. The source is fitted into
/// the destination (keeping aspect ratio), then zoomed/moved/rotated.
/// pos is in destination pixels at project resolution scaled by `scale`.
pub fn composite(dst: &mut Img, src: &Img, t: &Transform, opacity: f32, scale: f32) {
    let (dw, dh) = (dst.w as f32, dst.h as f32);
    let fit = (dw / src.w as f32).min(dh / src.h as f32);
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
            for i in 0..3 {
                let s = blend_ch(mode, d[i], p[i]);
                d[i] = d[i] * (1.0 - a) + s * a;
            }
            d[3] = d[3] + a * (1.0 - d[3]);
        }
    });
}

/// Blend two images: out = a*(1-t) + b*t
pub fn mix(a: &Img, b: &Img, t: f32) -> Img {
    let mut o = a.clone();
    for (p, q) in o.px.iter_mut().zip(b.px.iter()) {
        for i in 0..4 {
            p[i] = p[i] * (1.0 - t) + q[i] * t;
        }
    }
    o
}

/// Apply transition between outgoing `a` and incoming `b` at progress t (0..1)
pub fn transition(kind: TransitionKind, a: &Img, b: &Img, t: f32) -> Img {
    let t = t.clamp(0.0, 1.0);
    let w = a.w;
    let h = a.h;
    match kind {
        TransitionKind::CrossDissolve | TransitionKind::SmoothCut | TransitionKind::AudioCrossfade => mix(a, b, t),
        TransitionKind::DipToBlack | TransitionKind::DipToWhite => {
            let c = if kind == TransitionKind::DipToBlack { 0.0 } else { 1.0 };
            let col = Img::filled(w, h, [c, c, c, 1.0]);
            if t < 0.5 {
                mix(a, &col, t * 2.0)
            } else {
                mix(&col, b, (t - 0.5) * 2.0)
            }
        }
        TransitionKind::WipeLeft | TransitionKind::WipeRight | TransitionKind::WipeUp | TransitionKind::IrisCircle => {
            let mut o = a.clone();
            let soft = 0.02;
            let maxr = ((w * w + h * h) as f32).sqrt() / 2.0;
            for y in 0..h {
                for x in 0..w {
                    let v = match kind {
                        TransitionKind::WipeLeft => 1.0 - x as f32 / w as f32,
                        TransitionKind::WipeRight => x as f32 / w as f32,
                        TransitionKind::WipeUp => 1.0 - y as f32 / h as f32,
                        _ => {
                            let dx = x as f32 - w as f32 / 2.0;
                            let dy = y as f32 - h as f32 / 2.0;
                            (dx * dx + dy * dy).sqrt() / maxr
                        }
                    };
                    let m = ((t * (1.0 + soft) - v) / soft).clamp(0.0, 1.0);
                    let i = y * w + x;
                    for c in 0..4 {
                        o.px[i][c] = a.px[i][c] * (1.0 - m) + b.px[i][c] * m;
                    }
                }
            }
            o
        }
        TransitionKind::PushLeft | TransitionKind::SlideLeft => {
            let mut o = Img::new(w, h);
            let off = (t * w as f32) as i64;
            for y in 0..h {
                for x in 0..w {
                    let xi = x as i64;
                    let i = y * w + x;
                    let bx = xi + w as i64 - off;
                    if bx < w as i64 {
                        o.px[i] = b.px[y * w + bx.max(0) as usize];
                    } else if kind == TransitionKind::PushLeft {
                        let ax = xi + off;
                        o.px[i] = a.get(ax, y as i64);
                    } else {
                        o.px[i] = a.px[i];
                    }
                }
            }
            o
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
    for y in 0..src.h {
        for x in 0..src.w {
            o.px[x * src.h + y] = src.px[y * src.w + x];
        }
    }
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
    for (p, q) in o.px.iter_mut().zip(b.px.iter()) {
        for c in 0..3 {
            p[c] += (p[c] - q[c]) * amount * 2.0;
        }
    }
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
    match fx.kind {
        FxKind::GaussianBlur => *img = blur(img, a * scale),
        FxKind::Sharpen => *img = sharpen(img, a, 1.5 * scale),
        FxKind::Vignette => {
            par_rows(img, |y, row| {
                for (x, p) in row.iter_mut().enumerate() {
                    let dx = (x as f32 / w as f32 - 0.5) * 2.0;
                    let dy = (y as f32 / h as f32 - 0.5) * 2.0;
                    let d = (dx * dx + dy * dy).sqrt() / 1.414;
                    let f = 1.0 - a * smoothstep(0.35, 1.0, d);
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
                    let n = (hash(x as u32, y as u32, s) - 0.5) * a;
                    for c in 0..3 {
                        p[c] += n;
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
                let k = ((l - 0.6) / 0.4).clamp(0.0, 1.0);
                for c in 0..3 {
                    p[c] *= k;
                }
            }
            let g = blur(&bright, 12.0 * scale);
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
    }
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
                for c in 0..3 {
                    p[c] = p[c] * (1.0 - a) + bgc[c] as f32 / 255.0 * a;
                }
                p[3] = p[3].max(a);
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
                        let a = cov * ca;
                        for c in 0..3 {
                            p[c] = p[c] * (1.0 - a) + col[c] * a;
                        }
                        p[3] = p[3] + a * (1.0 - p[3]);
                    }
                });
            }
            x += sf.h_advance(id) + tracking * px_size;
            prev = Some(id);
        }
    }
}

/// Render a title clip into a transparent image
pub fn render_title(kind: TitleKind, s: &TitleSettings, w: usize, h: usize, progress: f32) -> Img {
    let mut img = Img::new(w, h);
    let size = s.size * h as f32;
    let bg = if s.background { Some(s.bg_color) } else { None };
    match kind {
        TitleKind::Text | TitleKind::Centered => {
            let cx = w as f32 / 2.0 + s.pos_x * w as f32;
            let cy = h as f32 / 2.0 - s.pos_y * h as f32;
            draw_text(&mut img, &s.text, size, cx, cy, s.color, s.bold || kind == TitleKind::Centered, s.tracking, bg);
        }
        TitleKind::LowerThird => {
            // bar + text at lower left
            let bar_y0 = (h as f32 * (0.74 - s.pos_y)) as usize;
            let bar_y1 = (bar_y0 as f32 + size * 2.6) as usize;
            let bar_x0 = (w as f32 * (0.06 + s.pos_x)) as usize;
            let bar_x1 = (w as f32 * (0.5 + s.pos_x)) as usize;
            let slide = smoothstep(0.0, 0.12, progress);
            let bc = s.bg_color;
            let ba = bc[3] as f32 / 255.0 * slide;
            let xr = bar_x0 + ((bar_x1 - bar_x0) as f32 * slide) as usize;
            for y in bar_y0.min(h)..bar_y1.min(h) {
                for x in bar_x0.min(w)..xr.min(w) {
                    let p = &mut img.px[y * w + x];
                    for c in 0..3 {
                        p[c] = bc[c] as f32 / 255.0;
                    }
                    p[3] = ba;
                }
            }
            let accent_x1 = (bar_x0 + (size * 0.25) as usize).min(w);
            for y in bar_y0.min(h)..bar_y1.min(h) {
                for x in bar_x0.min(w)..accent_x1 {
                    img.px[y * w + x] = [0.9, 0.35, 0.1, slide];
                }
            }
            let mut lines = s.text.splitn(2, '\n');
            let l1 = lines.next().unwrap_or("");
            let l2 = lines.next().unwrap_or("");
            let mut c = s.color;
            c[3] = (c[3] as f32 * slide) as u8;
            let tx = bar_x0 as f32 + size * 0.6;
            // left aligned: approximate by measuring via centred draw at shifted x
            draw_left(&mut img, l1, size, tx, bar_y0 as f32 + size * 0.85, c, true);
            draw_left(&mut img, l2, size * 0.7, tx, bar_y0 as f32 + size * 1.95, c, false);
        }
        TitleKind::Scroll => {
            let lines = s.text.split('\n').count().max(1) as f32;
            let total = lines * size * 1.4;
            let y = h as f32 + total / 2.0 - progress * (h as f32 + total);
            draw_text(&mut img, &s.text, size, w as f32 / 2.0 + s.pos_x * w as f32, y, s.color, s.bold, s.tracking, bg);
        }
    }
    img
}

pub fn text_width(text: &str, px_size: f32, bold: bool) -> f32 {
    use ab_glyph::{Font, ScaleFont};
    let f = fonts();
    let font = if bold { &f.bold } else { &f.regular };
    let sf = font.as_scaled(px_size.max(1.0));
    text.chars().map(|c| sf.h_advance(sf.glyph_id(c))).sum()
}

fn draw_left(img: &mut Img, text: &str, size: f32, x: f32, cy: f32, color: [u8; 4], bold: bool) {
    let w = text_width(text, size, bold);
    draw_text(img, text, size, x + w / 2.0, cy, color, bold, 0.0, None);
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
