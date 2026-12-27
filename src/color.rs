//! Color grading: primaries, curves, LUTs, windows, qualifiers; scopes.
use crate::imgops::{blur, luma, par_rows, sharpen, smoothstep, Img};
use crate::model::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

pub struct Lut3d {
    pub size: usize,
    pub data: Vec<[f32; 3]>,
    pub dmin: [f32; 3],
    pub dmax: [f32; 3],
}

impl Lut3d {
    pub fn parse(text: &str) -> Result<Lut3d, String> {
        let mut size = 0;
        let mut data = Vec::new();
        let mut dmin = [0.0; 3];
        let mut dmax = [1.0; 3];
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let up = l.to_uppercase();
            if up.starts_with("LUT_3D_SIZE") {
                size = l.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                continue;
            }
            if up.starts_with("DOMAIN_MIN") {
                let v: Vec<f32> = l.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
                if v.len() == 3 {
                    dmin = [v[0], v[1], v[2]];
                }
                continue;
            }
            if up.starts_with("DOMAIN_MAX") {
                let v: Vec<f32> = l.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
                if v.len() == 3 {
                    dmax = [v[0], v[1], v[2]];
                }
                continue;
            }
            if up.starts_with("TITLE") || up.starts_with("LUT_1D") || up.chars().next().is_some_and(|c| c.is_alphabetic()) {
                if up.starts_with("LUT_1D_SIZE") {
                    return Err("1D-LUTs werden nicht unterstützt".into());
                }
                continue;
            }
            let v: Vec<f32> = l.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            if v.len() >= 3 {
                data.push([v[0], v[1], v[2]]);
            }
        }
        if size < 2 || data.len() < size * size * size {
            return Err("Ungültige .cube-Datei".into());
        }
        Ok(Lut3d { size, data, dmin, dmax })
    }
    #[inline]
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let n = self.size;
        let nf = (n - 1) as f32;
        let mut idx = [0usize; 3];
        let mut fr = [0f32; 3];
        for i in 0..3 {
            let v = ((c[i] - self.dmin[i]) / (self.dmax[i] - self.dmin[i])).clamp(0.0, 1.0) * nf;
            let f = v.floor().min(nf - 1.0);
            idx[i] = f as usize;
            fr[i] = v - f;
        }
        let at = |r: usize, g: usize, b: usize| self.data[r + g * n + b * n * n];
        let mut o = [0f32; 3];
        for ch in 0..3 {
            let c000 = at(idx[0], idx[1], idx[2])[ch];
            let c100 = at(idx[0] + 1, idx[1], idx[2])[ch];
            let c010 = at(idx[0], idx[1] + 1, idx[2])[ch];
            let c110 = at(idx[0] + 1, idx[1] + 1, idx[2])[ch];
            let c001 = at(idx[0], idx[1], idx[2] + 1)[ch];
            let c101 = at(idx[0] + 1, idx[1], idx[2] + 1)[ch];
            let c011 = at(idx[0], idx[1] + 1, idx[2] + 1)[ch];
            let c111 = at(idx[0] + 1, idx[1] + 1, idx[2] + 1)[ch];
            let c00 = c000 + (c100 - c000) * fr[0];
            let c10 = c010 + (c110 - c010) * fr[0];
            let c01 = c001 + (c101 - c001) * fr[0];
            let c11 = c011 + (c111 - c011) * fr[0];
            let c0 = c00 + (c10 - c00) * fr[1];
            let c1 = c01 + (c11 - c01) * fr[1];
            o[ch] = c0 + (c1 - c0) * fr[2];
        }
        o
    }
}

pub fn lut_cache() -> &'static Mutex<HashMap<String, Option<Arc<Lut3d>>>> {
    static C: OnceLock<Mutex<HashMap<String, Option<Arc<Lut3d>>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn get_lut(path: &str) -> Option<Arc<Lut3d>> {
    let mut c = lut_cache().lock().unwrap();
    if let Some(l) = c.get(path) {
        return l.clone();
    }
    let l = std::fs::read_to_string(path).ok().and_then(|t| Lut3d::parse(&t).ok()).map(Arc::new);
    c.insert(path.into(), l.clone());
    l
}

/// Built-in LUTs (procedural) offered in the LUT browser
pub const BUILTIN_LUTS: &[&str] = &[
    "builtin:S-Log3 zu Rec.709",
    "builtin:Log-C zu Rec.709",
    "builtin:Film-Look warm",
    "builtin:Teal & Orange",
    "builtin:Bleach Bypass",
    "builtin:Kalt/Blau",
];

fn slog3_to_lin(x: f32) -> f32 {
    if x >= 171.2102946929 / 1023.0 {
        10f32.powf((x * 1023.0 - 420.0) / 261.5) * (0.18 + 0.01) - 0.01
    } else {
        (x * 1023.0 - 95.0) * 0.01125 / (171.2102946929 - 95.0)
    }
}
fn logc_to_lin(x: f32) -> f32 {
    let (cut, a, b, c, d, e, f) = (0.010591, 5.555556, 0.052272, 0.247190, 0.385537, 5.367655, 0.092809);
    if x > e * cut + f {
        (10f32.powf((x - d) / c) - b) / a
    } else {
        (x - f) / e
    }
}
fn lin_to_709(l: f32) -> f32 {
    // simple filmic tone map then 709 OETF-ish display gamma
    let l = l.max(0.0) * 1.6;
    let t = l / (1.0 + l) * 1.15;
    t.clamp(0.0, 1.0).powf(1.0 / 2.2)
}

pub fn apply_builtin_lut(name: &str, c: [f32; 3]) -> [f32; 3] {
    match name {
        "builtin:S-Log3 zu Rec.709" => {
            // S-Gamut3.Cine -> 709 (approx matrix)
            let l = [slog3_to_lin(c[0]), slog3_to_lin(c[1]), slog3_to_lin(c[2])];
            let m = [[1.6269, -0.5401, -0.0868], [-0.1785, 1.4179, -0.2394], [-0.0444, -0.1960, 1.2404]];
            let r = m[0][0] * l[0] + m[0][1] * l[1] + m[0][2] * l[2];
            let g = m[1][0] * l[0] + m[1][1] * l[1] + m[1][2] * l[2];
            let b = m[2][0] * l[0] + m[2][1] * l[1] + m[2][2] * l[2];
            [lin_to_709(r), lin_to_709(g), lin_to_709(b)]
        }
        "builtin:Log-C zu Rec.709" => [lin_to_709(logc_to_lin(c[0])), lin_to_709(logc_to_lin(c[1])), lin_to_709(logc_to_lin(c[2]))],
        "builtin:Film-Look warm" => {
            let s = |x: f32| smoothstep(-0.05, 1.05, x);
            [s(c[0] * 1.04 + 0.01), s(c[1] * 1.0), s(c[2] * 0.92 + 0.02)]
        }
        "builtin:Teal & Orange" => {
            let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            let sh = 1.0 - y;
            [c[0] + 0.06 * y - 0.05 * sh, c[1] + 0.01 * y + 0.02 * sh, c[2] - 0.07 * y + 0.06 * sh]
        }
        "builtin:Bleach Bypass" => {
            let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            let s = |x: f32| smoothstep(0.0, 1.0, x);
            [s(c[0] * 0.5 + y * 0.5), s(c[1] * 0.5 + y * 0.5), s(c[2] * 0.5 + y * 0.5)]
        }
        "builtin:Kalt/Blau" => [c[0] * 0.92, c[1] * 0.98, (c[2] * 1.08 + 0.02).min(1.0)],
        _ => c,
    }
}

/// Build a 1024-entry table from curve control points (monotone cubic)
pub fn curve_table(pts: &[[f32; 2]]) -> Option<Vec<f32>> {
    if pts.len() <= 2 && pts.first() == Some(&[0.0, 0.0]) && pts.last() == Some(&[1.0, 1.0]) {
        return None;
    }
    let mut p: Vec<[f32; 2]> = pts.to_vec();
    p.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
    let n = p.len();
    let mut tbl = vec![0.0; 1024];
    if n < 2 {
        return None;
    }
    // tangents (Fritsch–Carlson)
    let mut d = vec![0.0f32; n - 1];
    for i in 0..n - 1 {
        let dx = (p[i + 1][0] - p[i][0]).max(1e-5);
        d[i] = (p[i + 1][1] - p[i][1]) / dx;
    }
    let mut m = vec![0.0f32; n];
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for i in 1..n - 1 {
        m[i] = if d[i - 1] * d[i] <= 0.0 { 0.0 } else { (d[i - 1] + d[i]) / 2.0 };
    }
    for (i, t) in tbl.iter_mut().enumerate() {
        let x = i as f32 / 1023.0;
        let k = p.iter().rposition(|q| q[0] <= x).unwrap_or(0).min(n - 2);
        let (x0, x1) = (p[k][0], p[k + 1][0]);
        let h = (x1 - x0).max(1e-5);
        let s = ((x - x0) / h).clamp(0.0, 1.0);
        let (y0, y1) = (p[k][1], p[k + 1][1]);
        let h00 = 2.0 * s * s * s - 3.0 * s * s + 1.0;
        let h10 = s * s * s - 2.0 * s * s + s;
        let h01 = -2.0 * s * s * s + 3.0 * s * s;
        let h11 = s * s * s - s * s;
        let v = if x < p[0][0] {
            p[0][1]
        } else if x > p[n - 1][0] {
            p[n - 1][1]
        } else {
            h00 * y0 + h10 * h * m[k] + h01 * y1 + h11 * h * m[k + 1]
        };
        *t = v.clamp(0.0, 1.0);
    }
    Some(tbl)
}

#[inline]
fn tbl(t: &[f32], v: f32) -> f32 {
    let x = v.clamp(0.0, 1.0) * 1023.0;
    let i = x.floor() as usize;
    let f = x - i as f32;
    if i >= 1023 {
        return t[1023] + (v - 1.0).max(0.0);
    }
    t[i] * (1.0 - f) + t[i + 1] * f
}

pub fn rgb_to_hsl(c: [f32; 3]) -> (f32, f32, f32) {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-5 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-5);
    let h = if max == c[0] {
        60.0 * (((c[1] - c[2]) / d).rem_euclid(6.0))
    } else if max == c[1] {
        60.0 * ((c[2] - c[0]) / d + 2.0)
    } else {
        60.0 * ((c[0] - c[1]) / d + 4.0)
    };
    (h, s.clamp(0.0, 1.0), l)
}

struct Prepared<'a> {
    n: &'a GradeNode,
    cy: Option<Vec<f32>>,
    cr: Option<Vec<f32>>,
    cg: Option<Vec<f32>>,
    cb: Option<Vec<f32>>,
    lut: Option<Arc<Lut3d>>,
    builtin: Option<String>,
    lift: [f32; 3],
    gamma: [f32; 3],
    gain: [f32; 3],
    offset: [f32; 3],
}

fn prepare(n: &GradeNode) -> Prepared<'_> {
    let lm = n.lum_mix;
    let lift = [n.lift.r + n.lift.y * lm, n.lift.g + n.lift.y * lm, n.lift.b + n.lift.y * lm];
    let gamma = [n.gamma.r + n.gamma.y * lm, n.gamma.g + n.gamma.y * lm, n.gamma.b + n.gamma.y * lm];
    let gy = 1.0 + (n.gain.y - 1.0) * lm;
    let gain = [n.gain.r * gy, n.gain.g * gy, n.gain.b * gy];
    let offset = [n.offset.r + n.offset.y, n.offset.g + n.offset.y, n.offset.b + n.offset.y];
    let (lut, builtin) = match &n.lut {
        Some(p) if p.starts_with("builtin:") => (None, Some(p.clone())),
        Some(p) => (get_lut(p), None),
        None => (None, None),
    };
    Prepared {
        n,
        cy: curve_table(&n.curve_y),
        cr: curve_table(&n.curve_r),
        cg: curve_table(&n.curve_g),
        cb: curve_table(&n.curve_b),
        lut,
        builtin,
        lift,
        gamma,
        gain,
        offset,
    }
}

#[inline]
fn grade_px(p: &Prepared, c: [f32; 3]) -> [f32; 3] {
    let n = p.n;
    let mut c = c;
    if let Some(b) = &p.builtin {
        c = apply_builtin_lut(b, c);
    }
    for i in 0..3 {
        let mut v = c[i] + p.offset[i];
        v = p.gain[i] * (v + p.lift[i] * (1.0 - v));
        if p.gamma[i] != 0.0 {
            let e = 2f32.powf(-p.gamma[i] * 2.5);
            v = if v > 0.0 { v.powf(e) } else { v };
        }
        v = (v - n.pivot) * n.contrast + n.pivot;
        c[i] = v;
    }
    if n.shadows != 0.0 || n.highlights != 0.0 {
        let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let sh = (1.0 - y / 0.4).clamp(0.0, 1.0);
        let hi = ((y - 0.6) / 0.4).clamp(0.0, 1.0);
        let d = n.shadows * 0.25 * sh + n.highlights * 0.25 * hi;
        for v in c.iter_mut() {
            *v += d;
        }
    }
    if n.temperature != 0.0 || n.tint != 0.0 {
        let t = n.temperature / 100.0;
        let ti = n.tint / 100.0;
        c[0] *= 1.0 + t * 0.25;
        c[2] *= 1.0 - t * 0.25;
        c[1] *= 1.0 - ti * 0.2;
        c[0] *= 1.0 + ti * 0.08;
        c[2] *= 1.0 + ti * 0.08;
    }
    if n.mixer_enabled {
        let m = n.mixer;
        c = [
            m[0][0] * c[0] + m[0][1] * c[1] + m[0][2] * c[2],
            m[1][0] * c[0] + m[1][1] * c[1] + m[1][2] * c[2],
            m[2][0] * c[0] + m[2][1] * c[1] + m[2][2] * c[2],
        ];
    }
    let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let mut sat = n.saturation;
    if n.color_boost != 0.0 {
        let (_, s, _) = rgb_to_hsl([c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0)]);
        sat *= 1.0 + n.color_boost / 100.0 * (1.0 - s);
    }
    if sat != 1.0 {
        for v in c.iter_mut() {
            *v = y + (*v - y) * sat;
        }
    }
    if n.hue != 0.0 {
        // rotate chroma in YIQ space
        let i = 0.596 * c[0] - 0.274 * c[1] - 0.322 * c[2];
        let q = 0.211 * c[0] - 0.523 * c[1] + 0.312 * c[2];
        let yy = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        let (s, co) = n.hue.to_radians().sin_cos();
        let i2 = i * co - q * s;
        let q2 = i * s + q * co;
        c = [yy + 0.956 * i2 + 0.621 * q2, yy - 0.272 * i2 - 0.647 * q2, yy - 1.106 * i2 + 1.703 * q2];
    }
    if let Some(t) = &p.cy {
        for v in c.iter_mut() {
            *v = tbl(t, *v);
        }
    }
    if let Some(t) = &p.cr {
        c[0] = tbl(t, c[0]);
    }
    if let Some(t) = &p.cg {
        c[1] = tbl(t, c[1]);
    }
    if let Some(t) = &p.cb {
        c[2] = tbl(t, c[2]);
    }
    if let Some(l) = &p.lut {
        c = l.apply(c);
    }
    c
}

pub fn window_mask(win: &PowerWindow, x: f32, y: f32, aspect: f32) -> f32 {
    if !win.enabled {
        return 1.0;
    }
    let (s, c) = (-win.angle.to_radians()).sin_cos();
    let dx = (x - win.cx) * aspect;
    let dy = y - win.cy;
    let rx = dx * c - dy * s;
    let ry = dx * s + dy * c;
    let soft = win.softness.max(0.001);
    let m = match win.shape {
        WindowShape::Circle => {
            let d = ((rx / (win.w * aspect * 0.5)).powi(2) + (ry / (win.h * 0.5)).powi(2)).sqrt();
            1.0 - smoothstep(1.0 - soft, 1.0 + soft, d)
        }
        WindowShape::Rectangle => {
            let ex = (rx.abs() - win.w * aspect * 0.5) / (win.w * aspect * 0.5).max(0.001);
            let ey = (ry.abs() - win.h * 0.5) / (win.h * 0.5).max(0.001);
            let e = ex.max(ey);
            1.0 - smoothstep(-soft, soft, e)
        }
        WindowShape::Linear => {
            // gradient across rotated y
            1.0 - smoothstep(-soft, soft, ry)
        }
    };
    if win.invert {
        1.0 - m
    } else {
        m
    }
}

pub fn qualifier_mask(q: &Qualifier, c: [f32; 3]) -> f32 {
    if !q.enabled {
        return 1.0;
    }
    let (h, s, l) = rgb_to_hsl([c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0)]);
    let soft = q.softness.max(0.001);
    let dh = ((h - q.hue_center + 540.0).rem_euclid(360.0) - 180.0).abs();
    let mh = 1.0 - smoothstep(q.hue_width * 0.5, q.hue_width * 0.5 + soft * 180.0, dh);
    let ms = smoothstep(q.sat_low - soft, q.sat_low, s) * (1.0 - smoothstep(q.sat_high, q.sat_high + soft, s));
    let ml = smoothstep(q.lum_low - soft, q.lum_low, l) * (1.0 - smoothstep(q.lum_high, q.lum_high + soft, l));
    let m = mh * ms * ml;
    if q.invert {
        1.0 - m
    } else {
        m
    }
}

/// Apply a full grade (serial nodes) to an image in place.
/// `highlight` shows the qualifier matte of the node with that index.
pub fn apply_grade(img: &mut Img, g: &Grade, scale: f32, highlight: Option<usize>) {
    if g.bypass {
        return;
    }
    for (ni, n) in g.nodes.iter().enumerate() {
        if !n.enabled || n.is_identity() {
            continue;
        }
        let input = if n.window.enabled || n.qualifier.enabled { Some(img.clone()) } else { None };
        // spatial ops first
        if n.noise_reduction > 0.0 {
            let b = blur(img, n.noise_reduction * 2.0 * scale);
            for (p, q) in img.px.iter_mut().zip(b.px.iter()) {
                for c in 0..3 {
                    let d = p[c] - q[c];
                    // keep edges: only smooth small differences
                    let k = (1.0 - (d.abs() / 0.08)).clamp(0.0, 1.0);
                    p[c] -= d * k;
                }
            }
        }
        if n.blur > 0.0 {
            *img = blur(img, n.blur * scale);
        }
        if n.sharpen > 0.0 {
            *img = sharpen(img, n.sharpen, 1.2 * scale);
        }
        if n.midtone_detail != 0.0 {
            let b = blur(img, 8.0 * scale);
            for (p, q) in img.px.iter_mut().zip(b.px.iter()) {
                let y = luma(p);
                let w = 1.0 - ((y - 0.5) * 2.0).abs();
                for c in 0..3 {
                    p[c] += (p[c] - q[c]) * n.midtone_detail / 50.0 * w;
                }
            }
        }
        let prep = prepare(n);
        let w = img.w;
        let h = img.h;
        let aspect = w as f32 / h as f32;
        let show_matte = highlight == Some(ni) && n.qualifier.show_matte;
        let inp = input.as_ref();
        par_rows(img, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let src = [p[0], p[1], p[2]];
                let o = grade_px(&prep, src);
                let mut m = 1.0;
                if let Some(inp) = inp {
                    let orig = inp.px[y * w + x];
                    m = window_mask(&n.window, (x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32, aspect)
                        * qualifier_mask(&n.qualifier, [orig[0], orig[1], orig[2]]);
                    m *= n.key_output_gain;
                    if show_matte {
                        p[0] = m;
                        p[1] = m;
                        p[2] = m;
                        continue;
                    }
                }
                for c in 0..3 {
                    p[c] = src[c] + (o[c] - src[c]) * m;
                }
            }
        });
    }
}

// ------------------------------------------------------------------ scopes

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScopeKind {
    Waveform,
    Parade,
    Vectorscope,
    Histogram,
}
impl ScopeKind {
    pub const ALL: [ScopeKind; 4] = [ScopeKind::Waveform, ScopeKind::Parade, ScopeKind::Vectorscope, ScopeKind::Histogram];
    pub fn name(self) -> &'static str {
        match self {
            ScopeKind::Waveform => "Waveform",
            ScopeKind::Parade => "Parade",
            ScopeKind::Vectorscope => "Vektorskop",
            ScopeKind::Histogram => "Histogramm",
        }
    }
}

/// Render a scope into an RGBA8 buffer (sw x sh)
pub fn scope(img: &Img, kind: ScopeKind, sw: usize, sh: usize) -> Vec<u8> {
    let mut acc = vec![[0u32; 3]; sw * sh];
    let step = ((img.w * img.h) / 120_000).max(1);
    match kind {
        ScopeKind::Waveform | ScopeKind::Parade => {
            for (i, p) in img.px.iter().enumerate().step_by(step) {
                let x = i % img.w;
                if kind == ScopeKind::Waveform {
                    let sx = x * sw / img.w;
                    let y = luma(p).clamp(0.0, 1.0);
                    let sy = ((1.0 - y) * (sh - 1) as f32) as usize;
                    for c in 0..3 {
                        acc[sy * sw + sx][c] += 1;
                    }
                } else {
                    let third = sw / 3;
                    for c in 0..3 {
                        let sx = c * third + x * third / img.w;
                        let y = p[c].clamp(0.0, 1.0);
                        let sy = ((1.0 - y) * (sh - 1) as f32) as usize;
                        acc[sy * sw + sx.min(sw - 1)][c] += 1;
                    }
                }
            }
        }
        ScopeKind::Vectorscope => {
            let r = sw.min(sh) as f32 / 2.0 - 2.0;
            for p in img.px.iter().step_by(step) {
                let cb = -0.1146 * p[0] - 0.3854 * p[1] + 0.5 * p[2];
                let cr = 0.5 * p[0] - 0.4542 * p[1] - 0.0458 * p[2];
                let sx = (sw as f32 / 2.0 + cb * 2.0 * r) as i64;
                let sy = (sh as f32 / 2.0 - cr * 2.0 * r) as i64;
                if sx >= 0 && sy >= 0 && (sx as usize) < sw && (sy as usize) < sh {
                    let a = &mut acc[sy as usize * sw + sx as usize];
                    a[0] += 1;
                    a[1] += 1;
                    a[2] += 1;
                }
            }
        }
        ScopeKind::Histogram => {
            let mut bins = vec![[0u32; 3]; sw];
            for p in img.px.iter().step_by(step) {
                for c in 0..3 {
                    let b = (p[c].clamp(0.0, 1.0) * (sw - 1) as f32) as usize;
                    bins[b][c] += 1;
                }
            }
            let maxv = bins.iter().flat_map(|b| b.iter()).cloned().max().unwrap_or(1).max(1) as f32;
            let mut out = vec![0u8; sw * sh * 4];
            for x in 0..sw {
                for c in 0..3 {
                    let hgt = ((bins[x][c] as f32 / maxv).sqrt() * (sh - 1) as f32) as usize;
                    for y in sh - hgt..sh {
                        let o = (y * sw + x) * 4;
                        out[o + c] = out[o + c].saturating_add(150);
                        out[o + 3] = 255;
                    }
                }
            }
            add_graticule(&mut out, sw, sh, kind);
            return out;
        }
    }
    let mut out = vec![0u8; sw * sh * 4];
    let gain = 60.0 / step as f32 * (sw * sh) as f32 / 120_000.0;
    for (i, a) in acc.iter().enumerate() {
        let o = i * 4;
        let col = match kind {
            ScopeKind::Parade => [a[0], a[1], a[2]],
            _ => [a[0] / 2, a[1], a[2] / 2],
        };
        for c in 0..3 {
            let v = ((col[c] as f32 * gain).sqrt() * 40.0).min(255.0) as u8;
            out[o + c] = v;
        }
        out[o + 3] = 255;
    }
    add_graticule(&mut out, sw, sh, kind);
    out
}

fn add_graticule(out: &mut [u8], sw: usize, sh: usize, kind: ScopeKind) {
    let mut put = |x: usize, y: usize, v: u8| {
        if x < sw && y < sh {
            let o = (y * sw + x) * 4;
            out[o] = out[o].max(v);
            out[o + 1] = out[o + 1].max(v / 2 + 20);
            out[o + 2] = out[o + 2].max(v / 4);
        }
    };
    match kind {
        ScopeKind::Vectorscope => {
            let r = sw.min(sh) as f32 / 2.0 - 2.0;
            for k in 0..720 {
                let a = k as f32 / 720.0 * std::f32::consts::TAU;
                put((sw as f32 / 2.0 + a.cos() * r) as usize, (sh as f32 / 2.0 + a.sin() * r) as usize, 90);
            }
            for i in 0..sw {
                put(i, sh / 2, 50);
            }
            for i in 0..sh {
                put(sw / 2, i, 50);
            }
            // skin tone line (~123 degrees)
            for k in 0..(r as usize) {
                let a = (-123.0f32).to_radians();
                put((sw as f32 / 2.0 + a.cos() * k as f32) as usize, (sh as f32 / 2.0 + a.sin() * k as f32) as usize, 110);
            }
        }
        _ => {
            for l in 0..=10 {
                let y = ((1.0 - l as f32 / 10.0) * (sh - 1) as f32) as usize;
                for x in (0..sw).step_by(3) {
                    put(x, y, if l % 5 == 0 { 90 } else { 45 });
                }
            }
        }
    }
}
