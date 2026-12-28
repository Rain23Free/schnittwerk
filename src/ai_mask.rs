//! Masks that find their subject by themselves: people with a small neural network
//! (MediaPipe "Selfie Segmentation", Apache-2.0, runs on the processor, nothing leaves the
//! computer) and any other thing by clicking on it, followed through the film.
use crate::imgops::{luma, Img};
use crate::model::*;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// longest side of a stored mask
const SIZE: usize = 512;

// ---------------------------------------------------------------- neural network (TFLite file)

struct Fb<'a>(&'a [u8]);
impl Fb<'_> {
    fn n(&self, o: usize, k: usize) -> usize {
        self.0.get(o..o + k).map_or(0, |b| b.iter().rev().fold(0, |a, v| a << 8 | *v as usize))
    }
    fn i32(&self, o: usize) -> i32 {
        self.n(o, 4) as u32 as i32
    }
    /// address of a field of a table, 0 = not there
    fn field(&self, t: usize, i: usize) -> usize {
        let vt = (t as i64 - self.i32(t) as i64) as usize;
        if 4 + 2 * i >= self.n(vt, 2) {
            return 0;
        }
        match self.n(vt + 4 + 2 * i, 2) {
            0 => 0,
            o => t + o,
        }
    }
    fn go(&self, o: usize) -> usize {
        o + self.n(o, 4)
    }
    /// start and length of a list
    fn list(&self, t: usize, i: usize) -> (usize, usize) {
        match self.field(t, i) {
            0 => (0, 0),
            o => {
                let v = self.go(o);
                (v + 4, self.n(v, 4))
            }
        }
    }
    fn ints(&self, t: usize, i: usize) -> Vec<i32> {
        let (o, n) = self.list(t, i);
        (0..n).map(|k| self.i32(o + 4 * k)).collect()
    }
    fn tables(&self, t: usize, i: usize) -> Vec<usize> {
        let (o, n) = self.list(t, i);
        (0..n).map(|k| self.go(o + 4 * k)).collect()
    }
    fn byte(&self, t: usize, i: usize) -> usize {
        match self.field(t, i) {
            0 => 0,
            o => self.n(o, 1),
        }
    }
    fn int(&self, t: usize, i: usize) -> usize {
        match self.field(t, i) {
            0 => 0,
            o => self.n(o, 4),
        }
    }
}
fn half(h: u16) -> f32 {
    let (s, e, m) = ((h >> 15) as u32, (h >> 10 & 31) as i32, (h & 1023) as f32);
    let v = match e {
        0 => m * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    };
    if s == 1 {
        -v
    } else {
        v
    }
}
#[derive(Clone, Default)]
struct Tensor {
    s: [usize; 4],
    v: Vec<f32>,
}
struct Op {
    code: usize,
    ins: Vec<i32>,
    out: usize,
    /// options: padding valid, strides, activation, filter size
    valid: bool,
    sw: usize,
    sh: usize,
    act: usize,
    fw: usize,
    fh: usize,
    half_px: bool,
}
pub struct Net {
    t: Vec<Tensor>,
    ops: Vec<Op>,
    last: Vec<usize>,
    input: usize,
    output: usize,
}
fn activate(v: &mut [f32], act: usize) {
    match act {
        1 => v.iter_mut().for_each(|x| *x = x.max(0.0)),
        3 => v.iter_mut().for_each(|x| *x = x.clamp(0.0, 6.0)),
        _ => {}
    }
}
/// padding in front and size of the result
fn pad(n: usize, f: usize, s: usize, valid: bool) -> (isize, usize) {
    if valid {
        return (0, (n + s - f) / s);
    }
    let o = n.div_ceil(s);
    ((((o - 1) * s + f).saturating_sub(n) / 2) as isize, o)
}
impl Net {
    pub fn load(b: &[u8]) -> Option<Net> {
        let f = Fb(b);
        if b.get(4..8) != Some(b"TFL3") {
            return None;
        }
        let m = f.go(0);
        let codes: Vec<usize> = f.tables(m, 1).iter().map(|c| f.byte(*c, 0).max(f.int(*c, 3))).collect();
        let bufs = f.tables(m, 4);
        let g = *f.tables(m, 2).first()?;
        let mut t: Vec<Tensor> = vec![];
        for x in f.tables(g, 0) {
            let sh = f.ints(x, 0);
            let mut s = [1usize; 4];
            let k = 4usize.checked_sub(sh.len())?;
            for (i, v) in sh.iter().enumerate() {
                s[k + i] = *v as usize;
            }
            let (o, n) = f.list(*bufs.get(f.int(x, 2))?, 0);
            let v = match f.byte(x, 1) {
                0 => (0..n / 4).map(|i| f32::from_bits(f.n(o + 4 * i, 4) as u32)).collect(),
                1 => (0..n / 2).map(|i| half(f.n(o + 2 * i, 2) as u16)).collect(),
                _ => vec![],
            };
            t.push(Tensor { s, v });
        }
        let mut ops = vec![];
        for x in f.tables(g, 3) {
            let code = *codes.get(f.int(x, 0))?;
            let (ins, out) = (f.ints(x, 1), *f.ints(x, 2).first()? as usize);
            let p = f.field(x, 4);
            let p = if p > 0 { f.go(p) } else { 0 };
            let get = |i: usize| if p > 0 { f.int(p, i).max(1) } else { 1 };
            let byte = |i: usize| if p > 0 { f.byte(p, i) } else { 0 };
            if code == 6 {
                // half floats were widened above
                t[out].v = t[ins[0] as usize].v.clone();
                continue;
            }
            let act = match code {
                0 | 18 => byte(0),
                3 => byte(3),
                4 => byte(4),
                1 => byte(5),
                _ => 0,
            };
            if !matches!(code, 0 | 1 | 3 | 4 | 14 | 18 | 19 | 23 | 32 | 40 | 117) {
                return None;
            }
            ops.push(Op { code, ins, out, valid: byte(0) == 1, sw: get(1), sh: get(2), act, fw: get(3), fh: get(4), half_px: byte(3) == 1 });
        }
        let mut last = vec![0; t.len()];
        for (i, o) in ops.iter().enumerate() {
            for k in o.ins.iter().filter(|k| **k >= 0) {
                last[*k as usize] = i;
            }
        }
        Some(Net { input: *f.ints(g, 1).first()? as usize, output: *f.ints(g, 2).first()? as usize, t, ops, last })
    }
    /// height and width of the picture it wants
    pub fn size(&self) -> (usize, usize) {
        (self.t[self.input].s[1], self.t[self.input].s[2])
    }
    pub fn run(&self, input: Vec<f32>) -> Vec<f32> {
        let mut r: Vec<Option<Vec<f32>>> = vec![None; self.t.len()];
        r[self.input] = Some(input);
        for (n, o) in self.ops.iter().enumerate() {
            let get = |k: usize| -> (&[f32], [usize; 4]) {
                let i = o.ins[k] as usize;
                (r[i].as_deref().unwrap_or(&self.t[i].v), self.t[i].s)
            };
            let (a, sa) = get(0);
            let so = self.t[o.out].s;
            let c = so[3];
            let mut out = vec![0f32; so.iter().product()];
            let lines = |out: &mut Vec<f32>, f: &(dyn Fn(usize, &mut [f32]) + Sync)| {
                let row = so[2] * c;
                let th = if row * so[1] > 40_000 { 4 } else { 1 };
                let per = so[1].div_ceil(th).max(1);
                std::thread::scope(|s| {
                    for (k, part) in out.chunks_mut(row * per).enumerate() {
                        let mut work = move || part.chunks_mut(row).enumerate().for_each(|(j, l)| f(k * per + j, l));
                        if th == 1 {
                            work();
                        } else {
                            s.spawn(work);
                        }
                    }
                });
            };
            match o.code {
                0 | 18 => {
                    let (b, sb) = get(1);
                    let (a, b, sb) = if a.len() >= b.len() { (a, b, sb) } else { (b, a, sa) };
                    let one = sb[1] * sb[2] == 1 && b.len() == c;
                    for (i, v) in out.iter_mut().enumerate() {
                        let y = b[if b.len() == 1 { 0 } else if one { i % c } else { i }];
                        *v = if o.code == 0 { a[i] + y } else { a[i] * y };
                    }
                }
                40 => {
                    // average of the whole picture
                    for p in a.chunks_exact(c) {
                        out.iter_mut().zip(p).for_each(|(o, v)| *o += v);
                    }
                    let k = c as f32 / a.len() as f32;
                    out.iter_mut().for_each(|o| *o *= k);
                }
                1 => {
                    let (py, _) = pad(sa[1], o.fh, o.sh, o.valid);
                    let (px, _) = pad(sa[2], o.fw, o.sw, o.valid);
                    for y in 0..so[1] {
                        for x in 0..so[2] {
                            let (y0, x0) = ((y * o.sh) as isize - py, (x * o.sw) as isize - px);
                            let (ya, yb) = (y0.max(0) as usize, ((y0 + o.fh as isize) as usize).min(sa[1]));
                            let (xa, xb) = (x0.max(0) as usize, ((x0 + o.fw as isize) as usize).min(sa[2]));
                            let q = &mut out[(y * so[2] + x) * c..][..c];
                            for j in ya..yb {
                                for i in xa..xb {
                                    q.iter_mut().zip(&a[(j * sa[2] + i) * c..]).for_each(|(q, v)| *q += v);
                                }
                            }
                            let k = 1.0 / ((yb - ya) * (xb - xa)).max(1) as f32;
                            q.iter_mut().for_each(|q| *q *= k);
                        }
                    }
                }
                3 => {
                    let ((w, sw), (b, _)) = (get(1), get(2));
                    let (py, _) = pad(sa[1], sw[1], o.sh, o.valid);
                    let (px, _) = pad(sa[2], sw[2], o.sw, o.valid);
                    let ci = sa[3];
                    lines(&mut out, &|y, l| {
                        for (x, q) in l.chunks_mut(c).enumerate() {
                            q.copy_from_slice(&b[..c]);
                            for j in 0..sw[1] {
                                let sy = (y * o.sh + j) as isize - py;
                                if sy < 0 || sy >= sa[1] as isize {
                                    continue;
                                }
                                for i in 0..sw[2] {
                                    let sx = (x * o.sw + i) as isize - px;
                                    if sx < 0 || sx >= sa[2] as isize {
                                        continue;
                                    }
                                    let p = &a[(sy as usize * sa[2] + sx as usize) * ci..][..ci];
                                    for (k, q) in q.iter_mut().enumerate() {
                                        let w = &w[((k * sw[1] + j) * sw[2] + i) * ci..][..ci];
                                        let mut s = 0.0;
                                        for (a, b) in p.iter().zip(w) {
                                            s += a * b;
                                        }
                                        *q += s;
                                    }
                                }
                            }
                        }
                    });
                }
                4 => {
                    let ((w, sw), (b, _)) = (get(1), get(2));
                    let (py, _) = pad(sa[1], sw[1], o.sh, o.valid);
                    let (px, _) = pad(sa[2], sw[2], o.sw, o.valid);
                    lines(&mut out, &|y, l| {
                        for (x, q) in l.chunks_mut(c).enumerate() {
                            q.copy_from_slice(&b[..c]);
                            for j in 0..sw[1] {
                                let sy = (y * o.sh + j) as isize - py;
                                if sy < 0 || sy >= sa[1] as isize {
                                    continue;
                                }
                                for i in 0..sw[2] {
                                    let sx = (x * o.sw + i) as isize - px;
                                    if sx < 0 || sx >= sa[2] as isize {
                                        continue;
                                    }
                                    let p = &a[(sy as usize * sa[2] + sx as usize) * c..][..c];
                                    let w = &w[(j * sw[2] + i) * c..][..c];
                                    for k in 0..c {
                                        q[k] += p[k] * w[k];
                                    }
                                }
                            }
                        }
                    });
                }
                14 => out.iter_mut().zip(a).for_each(|(o, v)| *o = 1.0 / (1.0 + (-v).exp())),
                19 => out.iter_mut().zip(a).for_each(|(o, v)| *o = v.max(0.0)),
                117 => out.iter_mut().zip(a).for_each(|(o, v)| *o = v * (v + 3.0).clamp(0.0, 6.0) / 6.0),
                23 => {
                    let (ky, kx) = (sa[1] as f32 / so[1] as f32, sa[2] as f32 / so[2] as f32);
                    let h = if o.half_px { 0.5 } else { 0.0 };
                    let at = |i: usize, k: f32, n: usize| {
                        let v = ((i as f32 + h) * k - h).max(0.0);
                        let a = (v as usize).min(n - 1);
                        (a, (a + 1).min(n - 1), v - a as f32)
                    };
                    lines(&mut out, &|y, l| {
                        let (y0, y1, fy) = at(y, ky, sa[1]);
                        for (x, q) in l.chunks_mut(c).enumerate() {
                            let (x0, x1, fx) = at(x, kx, sa[2]);
                            let g = |y: usize, x: usize| &a[(y * sa[2] + x) * c..][..c];
                            let (p0, p1, p2, p3) = (g(y0, x0), g(y0, x1), g(y1, x0), g(y1, x1));
                            for k in 0..c {
                                q[k] = (p0[k] * (1.0 - fx) + p1[k] * fx) * (1.0 - fy) + (p2[k] * (1.0 - fx) + p3[k] * fx) * fy;
                            }
                        }
                    });
                }
                _ => {
                    // enlarging by 2, each value spreads over a square of 2 x 2
                    let ((w, sw), (b, _)) = (get(1), get(2));
                    let ci = sa[3];
                    for y in 0..so[1] {
                        for x in 0..so[2] {
                            let p = &a[((y / 2) * sa[2] + x / 2) * ci..][..ci];
                            for k in 0..c {
                                let w = &w[((k * sw[1] + y % 2) * sw[2] + x % 2) * ci..][..ci];
                                out[(y * so[2] + x) * c + k] = b[k.min(b.len() - 1)] + p.iter().zip(w).map(|(a, b)| a * b).sum::<f32>();
                            }
                        }
                    }
                }
            }
            activate(&mut out, o.act);
            for k in o.ins.iter().filter(|k| **k >= 0) {
                if self.last[*k as usize] == n {
                    r[*k as usize] = None;
                }
            }
            r[o.out] = Some(out);
        }
        r[self.output].take().unwrap_or_default()
    }
}
/// 0 = square pictures, 1 = wide pictures
fn net(wide: bool) -> &'static Net {
    static N: OnceLock<[Net; 2]> = OnceLock::new();
    &N.get_or_init(|| [Net::load(include_bytes!("../assets/ki/selfie_segmentation.tflite")).unwrap(), Net::load(include_bytes!("../assets/ki/selfie_segmentation_landscape.tflite")).unwrap()])[wide as usize]
}

// ---------------------------------------------------------------- people

#[derive(Clone, Default)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}
impl Mask {
    fn new(w: usize, h: usize) -> Self {
        Mask { w, h, v: vec![0.0; w * h] }
    }
    fn at(&self, u: f32, v: f32) -> f32 {
        let (x, y) = ((u * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.0), (v * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let g = |x: usize, y: usize| self.v[y * self.w + x];
        (g(x0, y0) * (1.0 - fx) + g(x1, y0) * fx) * (1.0 - fy) + (g(x0, y1) * (1.0 - fx) + g(x1, y1) * fx) * fy
    }
    fn boxed(&self, r: usize) -> Mask {
        if r == 0 {
            return self.clone();
        }
        let pass = |s: &[f32], w: usize, h: usize| -> Vec<f32> {
            // result turned by 90 degrees
            let mut o = vec![0f32; w * h];
            for y in 0..h {
                let l = &s[y * w..][..w];
                let g = |i: isize| l[i.clamp(0, w as isize - 1) as usize];
                let mut a: f32 = (-(r as isize)..=r as isize).map(g).sum();
                for x in 0..w {
                    o[x * h + y] = a / (2 * r + 1) as f32;
                    a += g((x + r + 1) as isize) - g(x as isize - r as isize);
                }
            }
            o
        };
        Mask { w: self.w, h: self.h, v: pass(&pass(&self.v, self.w, self.h), self.h, self.w) }
    }
    fn zip(&self, o: &Mask, f: impl Fn(f32, f32) -> f32) -> Mask {
        Mask { w: self.w, h: self.h, v: self.v.iter().zip(&o.v).map(|(a, b)| f(*a, *b)).collect() }
    }
    /// edges move to those of the picture
    fn guided(&self, g: &Mask, r: usize, eps: f32) -> Mask {
        let (mg, mp) = (g.boxed(r), self.boxed(r));
        let (gg, gp) = (g.zip(g, |a, b| a * b).boxed(r), g.zip(self, |a, b| a * b).boxed(r));
        let var = gg.zip(&mg, |a, m| a - m * m);
        let cov = gp.zip(&mg.zip(&mp, |a, b| a * b), |a, b| a - b);
        let a = cov.zip(&var, |c, v| c / (v + eps));
        let b = mp.zip(&a.zip(&mg, |a, m| a * m), |p, x| p - x);
        a.boxed(r).zip(g, |a, g| a * g).zip(&b.boxed(r), |x, b| (x + b).clamp(0.0, 1.0))
    }
    /// largest or smallest value nearby
    fn spread(&self, r: usize, max: bool) -> Mask {
        let pass = |s: &[f32], w: usize, h: usize| -> Vec<f32> {
            let mut o = vec![0f32; w * h];
            for y in 0..h {
                let l = &s[y * w..][..w];
                let mut q: VecDeque<usize> = VecDeque::new();
                let better = |a: f32, b: f32| if max { a >= b } else { a <= b };
                for i in 0..w + r {
                    if i < w {
                        while q.back().is_some_and(|b| better(l[i], l[*b])) {
                            q.pop_back();
                        }
                        q.push_back(i);
                    }
                    if i >= r {
                        while q[0] + r < i - r {
                            q.pop_front();
                        }
                        o[(i - r) * h + y] = l[q[0]];
                    }
                }
            }
            o
        };
        Mask { w: self.w, h: self.h, v: pass(&pass(&self.v, self.w, self.h), self.h, self.w) }
    }
}
fn grey(i: &Img) -> Mask {
    Mask { w: i.w, h: i.h, v: i.px.iter().map(luma).collect() }
}
/// flat pictures (log) get their full contrast, otherwise nobody is recognised
fn stretch(i: &Img) -> Img {
    let mut l: Vec<f32> = i.px.iter().step_by(7).map(luma).collect();
    l.sort_by(f32::total_cmp);
    let (lo, hi) = (l[l.len() / 100], l[l.len() * 99 / 100]);
    let mut o = i.clone();
    if hi - lo < 0.6 && hi - lo > 0.02 {
        let (lo, k) = (lo - 0.02, 0.92 / (hi - lo));
        o.px.iter_mut().for_each(|p| (0..3).for_each(|c| p[c] = (p[c] - lo) * k));
    }
    o
}
/// asks the network about a part of the picture (x, y, width, height in 0..1)
fn ask(i: &Img, b: [f32; 4]) -> Mask {
    let n = net(b[2] * i.w as f32 > 1.35 * b[3] * i.h as f32);
    let (h, w) = n.size();
    let mut v = Vec::with_capacity(w * h * 3);
    let (kx, ky) = (b[2] * i.w as f32 / w as f32, b[3] * i.h as f32 / h as f32);
    let steps = (kx.max(ky).ceil() as usize).clamp(1, 4);
    for y in 0..h {
        for x in 0..w {
            let mut s = [0f32; 3];
            for j in 0..steps {
                for k in 0..steps {
                    let u = b[0] * i.w as f32 + (x as f32 + (k as f32 + 0.5) / steps as f32) * kx - 0.5;
                    let t = b[1] * i.h as f32 + (y as f32 + (j as f32 + 0.5) / steps as f32) * ky - 0.5;
                    let p = i.sample(u.clamp(0.0, i.w as f32 - 1.001), t.clamp(0.0, i.h as f32 - 1.001));
                    (0..3).for_each(|c| s[c] += p[c]);
                }
            }
            v.extend(s.map(|s| (s / (steps * steps) as f32).clamp(0.0, 1.0)));
        }
    }
    Mask { w, h, v: n.run(v) }
}
pub fn person(i: &Img) -> Mask {
    let s = stretch(i);
    let a = ask(&s, [0.0, 0.0, 1.0, 1.0]);
    let mut o = Mask::new(i.w, i.h);
    for y in 0..o.h {
        for x in 0..o.w {
            o.v[y * o.w + x] = a.at((x as f32 + 0.5) / o.w as f32, (y as f32 + 0.5) / o.h as f32);
        }
    }
    // someone beside the most striking person is easily overlooked in the whole picture: also look at overlapping parts
    let part = |o: &mut Mask, b: [f32; 4], most: bool| {
        let c = ask(&s, b);
        for y in 0..o.h {
            for x in 0..o.w {
                let (u, v) = (((x as f32 + 0.5) / o.w as f32 - b[0]) / b[2], ((y as f32 + 0.5) / o.h as f32 - b[1]) / b[3]);
                if u < 0.0 || v < 0.0 || u > 1.0 || v > 1.0 {
                    continue;
                }
                // near the rim of the part (not of the picture) the first look counts
                let far = |u: f32, lo: bool, hi: bool| (if lo { 1.0 } else { u * 12.0 }).min(if hi { 1.0 } else { (1.0 - u) * 12.0 }).clamp(0.0, 1.0);
                let k = far(u, b[0] <= 0.0, b[0] + b[2] >= 0.999) * far(v, b[1] <= 0.0, b[1] + b[3] >= 0.999);
                let q = &mut o.v[y * o.w + x];
                let d = (c.at(u, v) - *q) * k;
                *q += if most { d.max(0.0) } else { d };
            }
        }
    };
    let side = i.h as f32 / i.w as f32;
    if side < 0.8 {
        (0..3).for_each(|k| part(&mut o, [(1.0 - side) * k as f32 / 2.0, 0.0, side, 1.0], true));
    }
    // small people: look again from close up
    let (mut x0, mut y0, mut x1, mut y1) = (1f32, 1f32, 0f32, 0f32);
    for (k, v) in o.v.iter().enumerate() {
        if *v > 0.5 {
            let (x, y) = ((k % o.w) as f32 / o.w as f32, (k / o.w) as f32 / o.h as f32);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    let (bw, bh) = (x1 - x0, y1 - y0);
    if bw > 0.03 && bh > 0.05 && bw * bh < 0.55 {
        let (mx, my) = (bw * 0.2 + 0.02, bh * 0.15 + 0.02);
        let (l, t) = ((x0 - mx).max(0.0), (y0 - my).max(0.0));
        let b = [l, t, (x1 + mx).min(1.0) - l, (y1 + my).min(1.0) - t];
        part(&mut o, b, false);
    }
    let o = o.guided(&grey(&s), (i.w / 90).max(2), 2e-3);
    Mask { v: o.v.iter().map(|v| crate::imgops::smoothstep(0.15, 0.85, *v)).collect(), ..o }
}

// ---------------------------------------------------------------- things: colours + borders (graph cut)

struct Colors(Vec<([f32; 3], [f32; 3], f32)>);
impl Colors {
    /// five groups of similar colours
    fn of(px: &[[f32; 3]]) -> Colors {
        let k = 5.min(px.len());
        if k == 0 {
            return Colors(vec![([0.5; 3], [1.0; 3], 1.0)]);
        }
        let step = (px.len() / 4000).max(1);
        let px: Vec<[f32; 3]> = px.iter().step_by(step).copied().collect();
        let d = |a: &[f32; 3], b: &[f32; 3]| (0..3).map(|c| (a[c] - b[c]) * (a[c] - b[c])).sum::<f32>();
        // first the middle, then always the colour that is farthest from all others
        let mut c: Vec<[f32; 3]> = vec![px[px.len() / 2]];
        while c.len() < k {
            let f = px.iter().max_by(|a, b| c.iter().map(|x| d(a, x)).fold(9e9, f32::min).total_cmp(&c.iter().map(|x| d(b, x)).fold(9e9, f32::min))).unwrap();
            c.push(*f);
        }
        let near = |c: &[[f32; 3]], p: &[f32; 3]| (0..c.len()).min_by(|a, b| d(p, &c[*a]).total_cmp(&d(p, &c[*b]))).unwrap();
        for _ in 0..6 {
            let mut s = vec![([0f32; 3], 0f32); c.len()];
            for p in &px {
                let g = &mut s[near(&c, p)];
                (0..3).for_each(|k| g.0[k] += p[k]);
                g.1 += 1.0;
            }
            for (c, s) in c.iter_mut().zip(&s) {
                if s.1 > 0.0 {
                    *c = s.0.map(|v| v / s.1);
                }
            }
        }
        let mut s = vec![([0f32; 3], 0f32); c.len()];
        for p in &px {
            let i = near(&c, p);
            (0..3).for_each(|k| s[i].0[k] += (p[k] - c[i][k]).powi(2));
            s[i].1 += 1.0;
        }
        Colors(c.iter().zip(&s).filter(|x| x.1 .1 > 0.0).map(|(c, s)| (*c, s.0.map(|v| v / s.1 + 4e-4), s.1 / px.len() as f32)).collect())
    }
    /// how badly a colour fits
    fn cost(&self, p: &[f32; 3]) -> f32 {
        let s: f32 = self.0.iter().map(|(m, v, w)| w * (-0.5 * (0..3).map(|k| (p[k] - m[k]).powi(2) / v[k]).sum::<f32>()).exp() / (v[0] * v[1] * v[2]).sqrt()).sum();
        -(s + 1e-4).ln()
    }
}
/// smallest cut between "belongs to it" and "does not": Dinic on the grid of the picture
fn cut(n: usize, edges: &[(u32, u32, f32)], src: &[f32], dst: &[f32]) -> Vec<bool> {
    let (s, t) = (n, n + 1);
    let mut head = vec![0u32; n + 3];
    let list = |f: &mut dyn FnMut(usize, usize, f32, f32)| {
        for (a, b, c) in edges {
            f(*a as usize, *b as usize, *c, *c);
        }
        for i in 0..n {
            if src[i] > 0.0 {
                f(s, i, src[i], 0.0);
            }
            if dst[i] > 0.0 {
                f(i, t, dst[i], 0.0);
            }
        }
    };
    list(&mut |a, b, _, _| {
        head[a + 1] += 1;
        head[b + 1] += 1;
    });
    for i in 0..n + 2 {
        head[i + 1] += head[i];
    }
    let m = head[n + 2] as usize;
    let (mut to, mut cap, mut back) = (vec![0u32; m], vec![0f32; m], vec![0u32; m]);
    let mut at = head.clone();
    list(&mut |a, b, c, r| {
        let (i, j) = (at[a] as usize, at[b] as usize);
        (to[i], cap[i], back[i]) = (b as u32, c, j as u32);
        (to[j], cap[j], back[j]) = (a as u32, r, i as u32);
        at[a] += 1;
        at[b] += 1;
    });
    let mut level = vec![0i32; n + 2];
    for _ in 0..400 {
        level.fill(-1);
        level[s] = 0;
        let mut q = VecDeque::from([s]);
        while let Some(a) = q.pop_front() {
            for e in head[a] as usize..head[a + 1] as usize {
                let b = to[e] as usize;
                if cap[e] > 1e-4 && level[b] < 0 {
                    level[b] = level[a] + 1;
                    q.push_back(b);
                }
            }
        }
        if level[t] < 0 {
            break;
        }
        let mut it: Vec<u32> = head[..n + 2].to_vec();
        let mut path: Vec<usize> = vec![];
        let mut a = s;
        loop {
            if a == t {
                let f = path.iter().map(|e| cap[*e]).fold(f32::MAX, f32::min);
                let mut cutat = 0;
                for (k, e) in path.iter().enumerate().rev() {
                    cap[*e] -= f;
                    cap[back[*e] as usize] += f;
                    if cap[*e] <= 1e-4 {
                        cutat = k;
                    }
                }
                a = to[back[path[cutat]] as usize] as usize;
                path.truncate(cutat);
                continue;
            }
            let mut found = false;
            while (it[a] as usize) < head[a + 1] as usize {
                let e = it[a] as usize;
                if cap[e] > 1e-4 && level[to[e] as usize] == level[a] + 1 {
                    path.push(e);
                    a = to[e] as usize;
                    found = true;
                    break;
                }
                it[a] += 1;
            }
            if !found {
                let Some(e) = path.pop() else { break };
                level[a] = -2;
                a = to[back[e] as usize] as usize;
                it[a] += 1;
            }
        }
    }
    level[..n].iter().map(|l| *l != -1).collect()
}
/// what is certain: 1 belongs to it, -1 does not, 0 open
type Known = Vec<i8>;
struct Small {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}
fn small(i: &Img) -> Small {
    let w = i.w.min(224);
    let h = (i.h * w / i.w.max(1)).max(4);
    let k = (i.w as f32 / w as f32, i.h as f32 / h as f32);
    let px = (0..w * h)
        .map(|n| {
            let (x, y) = ((n % w) as f32, (n / w) as f32);
            let mut s = [0f32; 3];
            for (a, b) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let p = i.sample((x + a) * k.0 - 0.5, (y + b) * k.1 - 0.5);
                (0..3).for_each(|c| s[c] += p[c] * 0.25);
            }
            // brightness counts less than colour: shadows belong to the thing
            let l = s[0] * 0.3 + s[1] * 0.6 + s[2] * 0.1;
            [l, (s[0] - l) * 1.6, (s[2] - l) * 1.6]
        })
        .collect();
    Small { w, h, px }
}
fn segment(s: &Small, known: &Known, start: Option<&[bool]>, rounds: usize) -> Vec<bool> {
    let n = s.w * s.h;
    let dist = |a: usize, b: usize| (0..3).map(|k| (s.px[a][k] - s.px[b][k]).powi(2)).sum::<f32>();
    let mut e: Vec<(u32, u32, f32)> = Vec::with_capacity(n * 4);
    for y in 0..s.h {
        for x in 0..s.w {
            let a = y * s.w + x;
            for (dx, dy) in [(1i32, 0i32), (0, 1), (1, 1), (-1, 1)] {
                let (u, v) = (x as i32 + dx, y as i32 + dy);
                if u >= 0 && u < s.w as i32 && v < s.h as i32 {
                    let b = v as usize * s.w + u as usize;
                    // two certain points need no connection
                    if known[a] == 0 || known[b] == 0 {
                        e.push((a as u32, b as u32, dist(a, b)));
                    }
                }
            }
        }
    }
    let beta = 0.5 / (e.iter().map(|x| x.2).sum::<f32>() / e.len().max(1) as f32).max(1e-6);
    for (a, b, c) in e.iter_mut() {
        let diag = (*b - *a) as usize != 1 && (*b - *a) as usize != s.w;
        *c = 12.0 * (-beta * *c).exp() * if diag { 0.7 } else { 1.0 } + 0.2;
    }
    let mut cur: Vec<bool> = start.map(|s| s.to_vec()).unwrap_or_else(|| known.iter().map(|k| *k > 0).collect());
    for r in 0..rounds {
        let first = r == 0 && start.is_none();
        let pick = |on: bool| -> Vec<[f32; 3]> { (0..n).filter(|i| if first { known[*i] == if on { 1 } else { -1 } } else { cur[*i] == on }).map(|i| s.px[i]).collect() };
        let (f, b) = (Colors::of(&pick(true)), Colors::of(&pick(false)));
        let (mut src, mut dst) = (vec![0f32; n], vec![0f32; n]);
        for i in 0..n {
            match known[i] {
                1 => src[i] = 1e4,
                -1 => dst[i] = 1e4,
                _ => {
                    let d = b.cost(&s.px[i]) - f.cost(&s.px[i]);
                    if d > 0.0 {
                        src[i] = d.min(14.0);
                    } else {
                        dst[i] = (-d).min(14.0);
                    }
                }
            }
        }
        let new = connected(s.w, s.h, &cut(n, &e, &src, &dst), known);
        let same = new == cur;
        cur = new;
        if same {
            break;
        }
    }
    cur
}
/// only what hangs together with a certain point stays; small holes are closed
fn connected(w: usize, h: usize, m: &[bool], known: &Known) -> Vec<bool> {
    let fill = |ok: &dyn Fn(usize) -> bool, seeds: Vec<usize>| {
        let mut o = vec![false; w * h];
        let mut q = seeds;
        q.iter().for_each(|i| o[*i] = true);
        while let Some(i) = q.pop() {
            let (x, y) = (i % w, i / w);
            for (c, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)] {
                if c && !o[j] && ok(j) {
                    o[j] = true;
                    q.push(j);
                }
            }
        }
        o
    };
    let a = fill(&|i| m[i], (0..w * h).filter(|i| known[*i] > 0 && m[*i]).collect());
    let rim = |i: usize| i % w == 0 || i % w == w - 1 || i < w || i >= w * (h - 1);
    let out = fill(&|i| !a[i], (0..w * h).filter(|i| !a[*i] && (rim(*i) || known[*i] < 0)).collect());
    // a hole that is large belongs to the picture
    let holes = (0..w * h).filter(|i| !a[*i] && !out[*i]).count();
    let all = a.iter().filter(|v| **v).count();
    if holes * 12 < all {
        out.iter().map(|v| !v).collect()
    } else {
        a
    }
}
fn seeds(s: &Small, pts: &[AiPoint], k: &mut Known) {
    let r = (s.w as f32 * 0.012).max(1.5);
    for p in pts {
        let (cx, cy) = (p.x * s.w as f32, p.y * s.h as f32);
        for (i, k) in k.iter_mut().enumerate() {
            let (x, y) = ((i % s.w) as f32 + 0.5 - cx, (i / s.w) as f32 + 0.5 - cy);
            if x * x + y * y <= r * r {
                *k = if p.add { 1 } else { -1 };
            }
        }
    }
}
/// a clicked thing in one picture
fn thing(s: &Small, pts: &[AiPoint]) -> Vec<bool> {
    let mut known = vec![0i8; s.w * s.h];
    // the rim is background, except near a click
    for (i, k) in known.iter_mut().enumerate() {
        let (x, y) = (i % s.w, i / s.w);
        let near = pts.iter().any(|p| p.add && (p.x * s.w as f32 - x as f32).hypot(p.y * s.h as f32 - y as f32) < s.w as f32 * 0.12);
        if (x < 2 || y < 2 || x + 2 >= s.w || y + 2 >= s.h) && !near {
            *k = -1;
        }
    }
    seeds(s, pts, &mut known);
    segment(s, &known, None, 6)
}
/// the same thing in the next picture
fn follow(s: &Small, now: &Img, before: &Img, m: &[bool], pts: &[AiPoint]) -> Vec<bool> {
    let f = crate::flow::estimate(now, before);
    let old = Mask { w: s.w, h: s.h, v: m.iter().map(|v| *v as u8 as f32).collect() };
    let mut p = Mask::new(s.w, s.h);
    for y in 0..s.h {
        for x in 0..s.w {
            let (u, v) = ((x as f32 + 0.5) / s.w as f32, (y as f32 + 0.5) / s.h as f32);
            let (du, dv) = f.at(u, v);
            let (a, b) = (u + du, v + dv);
            p.v[y * s.w + x] = if (0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b) { old.at(a, b) } else { 0.0 };
        }
    }
    let area = p.v.iter().sum::<f32>();
    if area < 6.0 && !pts.iter().any(|p| p.add) {
        // it left the picture
        return vec![false; s.w * s.h];
    }
    let band = ((area.sqrt() * 0.09) as usize).clamp(2, 7);
    let (inner, outer) = (p.spread(band.min(4), false), p.spread(band, true));
    let mut known: Known = (0..s.w * s.h).map(|i| if inner.v[i] > 0.5 { 1 } else if outer.v[i] < 0.5 { -1 } else { 0 }).collect();
    let start: Vec<bool> = p.v.iter().map(|v| *v > 0.5).collect();
    if !known.contains(&1) {
        for (k, s) in known.iter_mut().zip(&start) {
            if *s {
                *k = 1;
            }
        }
    }
    if !pts.is_empty() {
        // corrected by hand: look again at a wider area
        let wide = p.spread(band * 3, true);
        for (k, w) in known.iter_mut().zip(&wide.v) {
            if *k <= 0 {
                *k = if *w < 0.5 { -1 } else { 0 };
            }
        }
        seeds(s, pts, &mut known);
        return segment(s, &known, None, 4);
    }
    segment(s, &known, Some(&start), 2)
}
fn finish(i: &Img, s: &Small, m: &[bool]) -> Mask {
    let a = Mask { w: s.w, h: s.h, v: m.iter().map(|v| *v as u8 as f32).collect() };
    let mut o = Mask::new(i.w, i.h);
    for y in 0..o.h {
        for x in 0..o.w {
            o.v[y * o.w + x] = a.at((x as f32 + 0.5) / o.w as f32, (y as f32 + 0.5) / o.h as f32);
        }
    }
    let o = o.guided(&grey(i), (i.w / 130).max(2), 1e-3);
    Mask { v: o.v.iter().map(|v| crate::imgops::smoothstep(0.2, 0.8, *v)).collect(), ..o }
}

// ---------------------------------------------------------------- files

pub fn dir() -> PathBuf {
    crate::app::data_dir().join("Masken")
}
const MAGIC: &[u8; 8] = b"SWMASK1\n";
struct Writer {
    out: std::fs::File,
    path: PathBuf,
    table: Vec<(u64, u32)>,
    at: u64,
}
impl Writer {
    fn new(path: PathBuf, first: i64, count: usize) -> std::io::Result<Writer> {
        std::fs::create_dir_all(path.parent().unwrap())?;
        let mut out = std::fs::File::create(&path)?;
        out.write_all(MAGIC)?;
        out.write_all(&first.to_le_bytes())?;
        out.write_all(&(count as u64).to_le_bytes())?;
        out.write_all(&vec![0; count * 12])?;
        Ok(Writer { out, path, table: vec![(0, 0); count], at: 24 + count as u64 * 12 })
    }
    fn put(&mut self, i: usize, m: &Mask) -> std::io::Result<()> {
        let mut z = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::fast());
        z.write_all(&(m.w as u16).to_le_bytes())?;
        z.write_all(&(m.h as u16).to_le_bytes())?;
        z.write_all(&m.v.iter().map(|v| (v * 255.0 + 0.5) as u8).collect::<Vec<u8>>())?;
        let b = z.finish()?;
        self.out.write_all(&b)?;
        self.table[i] = (self.at, b.len() as u32);
        self.at += b.len() as u64;
        Ok(())
    }
    fn end(mut self) -> std::io::Result<PathBuf> {
        // pictures the clip never shows get the mask before them
        let mut last = (0, 0);
        for t in self.table.iter_mut() {
            if t.1 == 0 {
                *t = last;
            }
            last = *t;
        }
        self.out.seek(SeekFrom::Start(24))?;
        for (a, n) in &self.table {
            self.out.write_all(&a.to_le_bytes())?;
            self.out.write_all(&n.to_le_bytes())?;
        }
        self.out.sync_all()?;
        Ok(self.path)
    }
}
struct Open {
    file: Mutex<std::fs::File>,
    first: i64,
    table: Vec<(u64, u32)>,
}
fn open(name: &str) -> Option<Arc<Open>> {
    static C: OnceLock<Mutex<HashMap<String, Arc<Open>>>> = OnceLock::new();
    let mut c = C.get_or_init(Default::default).lock().unwrap();
    if let Some(o) = c.get(name) {
        return Some(o.clone());
    }
    // the name comes from a project file: never leave the folder
    if name.is_empty() || name.contains(['/', '\\', ':']) {
        return None;
    }
    let mut f = std::fs::File::open(dir().join(name)).ok()?;
    let mut h = [0u8; 24];
    f.read_exact(&mut h).ok()?;
    let n = u64::from_le_bytes(h[16..24].try_into().unwrap()) as usize;
    if &h[..8] != MAGIC || n > 10_000_000 {
        return None;
    }
    let mut t = vec![0u8; n * 12];
    f.read_exact(&mut t).ok()?;
    let table = t.chunks_exact(12).map(|c| (u64::from_le_bytes(c[..8].try_into().unwrap()), u32::from_le_bytes(c[8..].try_into().unwrap()))).collect();
    let o = Arc::new(Open { file: Mutex::new(f), first: i64::from_le_bytes(h[8..16].try_into().unwrap()), table });
    if c.len() > 40 {
        c.clear();
    }
    c.insert(name.into(), o.clone());
    Some(o)
}
fn read(o: &Open, i: i64) -> Option<Mask> {
    let (a, n) = *o.table.get(usize::try_from(i - o.first).ok()?)?;
    let mut b = vec![0; n as usize];
    {
        let mut f = o.file.lock().unwrap();
        f.seek(SeekFrom::Start(a)).ok()?;
        f.read_exact(&mut b).ok()?;
    }
    let mut d = vec![];
    flate2::read::DeflateDecoder::new(&b[..]).read_to_end(&mut d).ok()?;
    let (w, h) = (u16::from_le_bytes([*d.first()?, *d.get(1)?]) as usize, u16::from_le_bytes([*d.get(2)?, *d.get(3)?]) as usize);
    (w > 0 && h > 0 && d.len() == 4 + w * h).then(|| Mask { w, h, v: d[4..].iter().map(|v| *v as f32 / 255.0).collect() })
}
/// mask of a source picture with the settings of the node. Without one nothing is changed by the node.
pub fn live(a: &AiMask, media: Id, i: i64) -> LiveMask {
    type Key = (String, i64, u32, u32, bool);
    static C: OnceLock<Mutex<VecDeque<(Key, Arc<MaskPic>)>>> = OnceLock::new();
    let key: Key = (a.file.clone(), i, a.grow.to_bits(), a.soft.to_bits(), a.invert);
    let c = C.get_or_init(Default::default);
    if a.of == media {
        if let Some(m) = c.lock().unwrap().iter().find(|x| x.0 == key) {
            return LiveMask(Some(m.1.clone()));
        }
    }
    let Some(mut m) = (a.of == media).then(|| open(&a.file)).flatten().and_then(|o| read(&o, i)) else {
        return LiveMask(Some(Arc::new(MaskPic { w: 1, h: 1, v: vec![0.0] })));
    };
    let r = (a.grow.abs() * m.w as f32 * 0.04).round() as usize;
    if r > 0 {
        m = m.spread(r, a.grow > 0.0).boxed((r / 3).max(1));
    }
    let s = (a.soft * m.w as f32 * 0.03).round() as usize;
    if s > 0 {
        m = m.boxed(s).boxed(s);
    }
    if a.invert {
        m.v.iter_mut().for_each(|v| *v = 1.0 - *v);
    }
    let p = Arc::new(MaskPic { w: m.w, h: m.h, v: m.v });
    let mut c = c.lock().unwrap();
    if c.len() > 24 {
        c.pop_front();
    }
    c.push_back((key, p.clone()));
    LiveMask(Some(p))
}
/// how many of the wanted pictures have a mask
pub fn covered(a: &AiMask, media: Id, want: (i64, i64)) -> bool {
    a.of == media && open(&a.file).is_some_and(|o| want.0 >= o.first && want.1 < o.first + o.table.len() as i64)
}

// ---------------------------------------------------------------- work

/// what the clicks on the picture at the playhead would give
pub fn preview(p: &Project, cid: Id, pts: &[AiPoint]) -> Option<Mask> {
    let tl = p.timeline()?;
    let c = tl.clip(cid)?;
    let (pw, ph) = (p.settings.width.max(1) as usize, p.settings.height.max(1) as usize);
    let (w, h) = (SIZE, (SIZE * ph / pw).max(16));
    let i = crate::render::Renderer::new(p, w, h, crate::render::RenderOpts { sdr: true, ..Default::default() }).source_of(tl, c, tl.playhead.clamp(c.start, c.end() - 1), &mut crate::render::ExportSources::new(w, h));
    let s = small(&i);
    Some(finish(&i, &s, &thing(&s, pts)))
}

/// Where the picture stands still the mask must not tremble or flash: the usual value of the
/// neighbouring pictures counts, then the edge follows slowly. Movement and cuts stay as they are.
fn calm(near: &VecDeque<(i64, Img, Mask)>, k: usize, old: &mut Option<(Img, Mask)>, put: &mut dyn FnMut(i64, &Mask) -> Result<(), String>) -> Result<(), String> {
    let (i, im, m0) = &near[k];
    let same = |a: &[f32; 4], b: &[f32; 4]| (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f32::max) < 0.05;
    let mut m = m0.clone();
    let from = k.saturating_sub(3);
    let around: Vec<_> = near.range(from..(k + 4).min(near.len())).filter(|n| n.1.px.len() == im.px.len()).collect();
    for (p, v) in m.v.iter_mut().enumerate() {
        let (mut l, mut n) = ([0f32; 7], 0);
        for o in &around {
            if same(&im.px[p], &o.1.px[p]) {
                l[n] = o.2.v[p];
                n += 1;
            }
        }
        if n > 2 {
            l[..n].sort_by(f32::total_cmp);
            *v = if n % 2 == 1 { l[n / 2] } else { (l[n / 2 - 1] + l[n / 2]) * 0.5 };
        }
    }
    // no speckles where only some of the points had calm neighbours
    let d = m.zip(m0, |a, b| a - b).boxed(3);
    m = m0.zip(&d, |a, d| (a + d).clamp(0.0, 1.0));
    if let Some((q, o)) = old.as_ref().filter(|o| o.0.px.len() == im.px.len()) {
        for (p, v) in m.v.iter_mut().enumerate() {
            let d = (0..3).map(|c| (im.px[p][c] - q.px[p][c]).abs()).fold(0.0, f32::max);
            *v += (o.v[p] - *v) * 0.6 * (1.0 - d / 0.06).max(0.0);
        }
    }
    put(*i, &m)?;
    *old = Some((im.clone(), m));
    Ok(())
}

/// computes the mask for all pictures of a clip; returns the name of its file
pub fn compute(p: &Project, cid: Id, a: &AiMask, set: &dyn Fn(f32, &str), cancelled: &dyn Fn() -> bool) -> Result<String, String> {
    let tl = p.timeline().ok_or("keine Timeline")?;
    let clip = tl.clip(cid).ok_or("Der Clip ist nicht mehr da")?;
    let m = p.media(clip.media).ok_or("Die Datei des Clips fehlt")?;
    if m.has_video && matches!(m.kind, MediaKind::Video | MediaKind::Image) && !std::path::Path::new(&m.path).exists() {
        return Err("Die Datei des Clips fehlt".into());
    }
    let mut at: std::collections::BTreeMap<i64, i64> = Default::default();
    for f in clip.start..clip.end() {
        at.entry(crate::render::mask_index(p, clip, f)).or_insert(f);
    }
    let list: Vec<(i64, i64)> = at.into_iter().collect();
    let (first, last) = (list[0].0, list[list.len() - 1].0);
    let (pw, ph) = (p.settings.width.max(1) as usize, p.settings.height.max(1) as usize);
    let (w, h) = if pw >= ph { (SIZE, (SIZE * ph / pw).max(16)) } else { ((SIZE * pw / ph).max(16), SIZE) };
    let r = crate::render::Renderer::new(p, w, h, crate::render::RenderOpts { sdr: true, ..Default::default() });
    let mut src = crate::render::ExportSources::new(w, h);
    let mut pic = |f: i64| -> Img {
        let mut i = r.source_of(tl, clip, f, &mut src);
        while i.w.max(i.h) > SIZE * 3 / 2 {
            i = i.half();
        }
        i
    };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let name = format!("{:x}-{:x}.swmask", stamp, cid);
    let io = |e: std::io::Error| format!("Die Maske lässt sich nicht speichern: {e}");
    let mut out = Writer::new(dir().join(&name), first, (last - first + 1) as usize).map_err(io)?;
    let path = out.path.clone();
    let n = list.len();
    let begin = std::time::Instant::now();
    let tell = |k: usize| {
        let left = begin.elapsed().as_secs_f32() / k.max(1) as f32 * (n - k) as f32;
        set(k as f32 / n as f32, &format!("Bild {k} von {n}{}", if k > 20 { format!(" · noch {}", if left > 90.0 { format!("{:.0} Minuten", left / 60.0) } else { format!("{left:.0} Sekunden") }) } else { String::new() }));
    };
    let work = (|| -> Result<(), String> {
        if a.kind == 0 {
            let threads = (std::thread::available_parallelism().map_or(4, |n| n.get()) / 4).clamp(1, 6);
            let mut done = 0;
            let mut old: Option<(Img, Mask)> = None;
            let mut near: VecDeque<(i64, Img, Mask)> = VecDeque::new();
            for part in list.chunks(threads * 2) {
                if cancelled() {
                    return Err(String::new());
                }
                let pics: Vec<Img> = part.iter().map(|x| pic(x.1)).collect();
                let next = std::sync::atomic::AtomicUsize::new(0);
                let mut ms: Vec<(usize, Mask)> = std::thread::scope(|s| {
                    let hs: Vec<_> = (0..threads)
                        .map(|_| {
                            s.spawn(|| {
                                let mut o = vec![];
                                loop {
                                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    if i >= pics.len() {
                                        return o;
                                    }
                                    o.push((i, person(&pics[i])));
                                }
                            })
                        })
                        .collect();
                    hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
                });
                ms.sort_by_key(|m| m.0);
                for ((i, m), im) in ms.into_iter().zip(pics) {
                    near.push_back((part[i].0, im, m));
                    if near.len() > 7 {
                        near.pop_front();
                    }
                    if near.len() > 3 {
                        let k = near.len() - 4;
                        calm(&near, k, &mut old, &mut |i, m| out.put((i - first) as usize, m).map_err(io))?;
                    }
                }
                done += part.len();
                tell(done);
            }
            for k in near.len().saturating_sub(3)..near.len() {
                calm(&near, k, &mut old, &mut |i, m| out.put((i - first) as usize, m).map_err(io))?;
            }
            return Ok(());
        }
        let mut pts = a.points.clone();
        // clicks on pictures that are not in the clip any more count for the nearest one
        for q in pts.iter_mut() {
            q.frame = list.iter().min_by_key(|x| (x.0 - q.frame).abs()).map_or(first, |x| x.0);
        }
        let first_click = pts.iter().filter(|p| p.add).map(|p| p.frame).min().ok_or("Bitte zuerst den Gegenstand im Viewer anklicken")?;
        let here = |f: i64| -> Vec<AiPoint> { pts.iter().filter(|p| p.frame == f).cloned().collect() };
        let mid = list.iter().position(|x| x.0 == first_click).unwrap_or(0);
        let i0 = pic(list[mid].1);
        let s0 = small(&i0);
        let m0 = thing(&s0, &here(list[mid].0));
        out.put((list[mid].0 - first) as usize, &finish(&i0, &s0, &m0)).map_err(io)?;
        let mut done = 1;
        tell(done);
        let (mut im, mut m) = (i0.clone(), m0.clone());
        for (k, f) in &list[mid + 1..] {
            if cancelled() {
                return Err(String::new());
            }
            let i = pic(*f);
            let s = small(&i);
            m = follow(&s, &i, &im, &m, &here(*k));
            out.put((k - first) as usize, &finish(&i, &s, &m)).map_err(io)?;
            im = i;
            done += 1;
            tell(done);
        }
        // backwards: the film can only be read forwards, so in parts
        (im, m) = (i0, m0);
        for part in list[..mid].rchunks(40) {
            let mut pics = vec![];
            for x in part {
                if cancelled() {
                    return Err(String::new());
                }
                pics.push(pic(x.1));
            }
            for ((k, _), i) in part.iter().zip(pics).rev() {
                if cancelled() {
                    return Err(String::new());
                }
                let s = small(&i);
                m = follow(&s, &i, &im, &m, &here(*k));
                out.put((k - first) as usize, &finish(&i, &s, &m)).map_err(io)?;
                im = i;
                done += 1;
                tell(done);
            }
        }
        Ok(())
    })();
    match work.and_then(|_| out.end().map(|_| ()).map_err(io)) {
        Ok(()) => Ok(name),
        Err(e) => {
            let _ = std::fs::remove_file(path);
            Err(e)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helpers_are_right() {
        assert_eq!((half(0x3C00), half(0xC000), half(0x3555)), (1.0, -2.0, 0.33325195));
        let mut m = Mask::new(9, 7);
        m.v[3 * 9 + 4] = 1.0;
        let s = m.spread(2, true);
        assert_eq!(s.v.iter().filter(|v| **v == 1.0).count(), 25);
        assert_eq!(s.spread(2, false).v, m.v);
        assert!((m.boxed(1).v.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        // cut: a chain with its weakest place in the middle
        let c = cut(4, &[(0, 1, 5.0), (1, 2, 1.0), (2, 3, 5.0)], &[9.0, 0.0, 0.0, 0.0], &[0.0, 0.0, 0.0, 9.0]);
        assert_eq!(c, [true, true, false, false]);
    }
    /// numbers of another program for the same picture (only where they are available)
    #[test]
    fn network_gives_the_same_as_the_original() {
        let Ok(d) = std::env::var("SW_KI_REF") else { return };
        let i: Vec<f32> = std::fs::read(format!("{d}/ai_in.rgb")).unwrap().iter().map(|v| *v as f32 / 255.0).collect();
        let want: Vec<f32> = std::fs::read(format!("{d}/ai_ref.f32")).unwrap().chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        let t = std::time::Instant::now();
        let o = net(false).run(i);
        println!("Netz: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
        let (mut max, mut sum) = (0f32, 0f32);
        for (a, b) in o.iter().zip(&want) {
            max = max.max((a - b).abs());
            sum += (a - b).abs();
        }
        println!("größter Unterschied {max:.4}, im Mittel {:.5}", sum / o.len() as f32);
        assert!(o.len() == want.len() && sum / (o.len() as f32) < 0.004, "{max}");
    }
    /// a red ball with a dark spot moves over a coloured background
    fn scene(k: i64) -> Img {
        let mut i = Img::new(320, 180);
        let (cx, cy) = (60.0 + k as f32 * 6.0, 90.0 + (k as f32 * 0.3).sin() * 20.0);
        for y in 0..180 {
            for x in 0..320 {
                let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                let bg = 0.35 + 0.15 * ((x as f32 * 0.11).sin() * (y as f32 * 0.13).cos());
                i.px[y * 320 + x] = if dx * dx + dy * dy < 26.0 * 26.0 {
                    if dx * dx + dy * dy < 60.0 { [0.25, 0.05, 0.05, 1.0] } else { [0.8 - dy * 0.006, 0.15, 0.12, 1.0] }
                } else {
                    [bg * 0.7, bg, bg * 0.9, 1.0]
                };
            }
        }
        i
    }
    fn hit(m: &[bool], s: &Small, k: i64) -> f32 {
        let i = scene(k);
        let (mut both, mut any) = (0, 0);
        for (n, v) in m.iter().enumerate() {
            let p = i.px[(n / s.w * 180 / s.h) * 320 + n % s.w * 320 / s.w];
            let real = p[1] < p[0] * 0.5;
            both += (*v && real) as u32;
            any += (*v || real) as u32;
        }
        both as f32 / any as f32
    }
    #[test]
    fn a_clicked_thing_is_followed() {
        let i = scene(0);
        let s = small(&i);
        let p = AiPoint { frame: 0, x: 75.0 / 320.0, y: 80.0 / 180.0, add: true };
        let mut m = thing(&s, &[p]);
        assert!(hit(&m, &s, 0) > 0.9, "{}", hit(&m, &s, 0));
        let mut old = i;
        for k in 1..=30 {
            let i = scene(k);
            let s = small(&i);
            m = follow(&s, &i, &old, &m, &[]);
            assert!(hit(&m, &s, k) > 0.85, "Bild {k}: {}", hit(&m, &s, k));
            old = i;
        }
    }
    #[test]
    fn mask_file_and_settings() {
        let n = format!("test-{}.swmask", std::process::id());
        let mut w = Writer::new(dir().join(&n), 100, 4).unwrap();
        let mut m = Mask::new(40, 20);
        for y in 5..15 {
            m.v[y * 40 + 10..y * 40 + 30].fill(1.0);
        }
        w.put(0, &Mask::new(40, 20)).unwrap();
        w.put(1, &m).unwrap();
        w.put(3, &Mask::new(40, 20)).unwrap();
        w.end().unwrap();
        let mut a = AiMask { enabled: true, file: n.clone(), of: 7, ..Default::default() };
        let sum = |a: &AiMask, i: i64| live(a, 7, i).0.unwrap().v.iter().sum::<f32>();
        assert_eq!((sum(&a, 100), sum(&a, 101), sum(&a, 102), sum(&a, 103), sum(&a, 104)), (0.0, 200.0, 200.0, 0.0, 0.0));
        assert!(covered(&a, 7, (100, 103)) && !covered(&a, 7, (99, 103)) && !covered(&a, 8, (100, 103)));
        assert_eq!(live(&a, 8, 101).0.unwrap().v, [0.0]);
        a.invert = true;
        assert_eq!(sum(&a, 101), 600.0);
        a.invert = false;
        a.grow = 1.0;
        assert!(sum(&a, 101) > 260.0);
        a.grow = -1.0;
        assert!(sum(&a, 101) < 150.0);
        a.file = "../x".into();
        assert_eq!(sum(&a, 101), 0.0);
        let _ = std::fs::remove_file(dir().join(n));
    }
}
