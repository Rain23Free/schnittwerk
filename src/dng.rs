//! RAW development of DNG and CinemaDNG: reads the sensor values, reconstructs the colours and
//! hands over DaVinci Intermediate / Wide Gamut, so that nothing of the range is lost.
use crate::colorspace as cs;
use crate::media::Frame;
use crate::model::RawDev;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Dng {
    pub w: usize,
    pub h: usize,
    /// linear 0..1, one value per sensor cell (or three per pixel)
    data: Vec<f32>,
    /// colours of the 2x2 pattern (0 R, 1 G, 2 B); None = already three colours per pixel
    cfa: Option<[u8; 4]>,
    cm: Vec<(f64, [[f64; 3]; 3])>,
    neutral: [f64; 3],
    baseline: f64,
    pub orientation: u16,
}
#[derive(Clone, Debug, Default)]
pub struct Head {
    pub w: u32,
    pub h: u32,
    /// CinemaDNG says how fast the pictures follow each other
    pub fps: Option<f64>,
    pub camera: String,
}

// ---------------------------------------------------------------- TIFF

struct Tiff<'a> {
    b: &'a [u8],
    le: bool,
}
type Ifd = HashMap<u16, (u16, usize, usize)>;
impl Tiff<'_> {
    fn u16(&self, o: usize) -> usize {
        let Some(b) = self.b.get(o..o + 2) else { return 0 };
        (if self.le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) }) as usize
    }
    fn u32(&self, o: usize) -> usize {
        let Some(b) = self.b.get(o..o + 4) else { return 0 };
        let a = [b[0], b[1], b[2], b[3]];
        (if self.le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) }) as usize
    }
    fn ifd(&self, o: usize) -> Ifd {
        let mut m = Ifd::new();
        for i in 0..self.u16(o) {
            let e = o + 2 + i * 12;
            let (tag, ty, n) = (self.u16(e), self.u16(e + 2), self.u32(e + 4));
            let size = match ty {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 | 13 => 4,
                _ => 8,
            };
            let at = if n.saturating_mul(size) <= 4 { e + 8 } else { self.u32(e + 8) };
            m.insert(tag as u16, (ty as u16, n, at));
        }
        m
    }
    fn nums(&self, d: &Ifd, tag: u16) -> Vec<f64> {
        let Some(&(ty, n, at)) = d.get(&tag) else { return vec![] };
        let n = n.min(4_000_000);
        (0..n)
            .map(|i| match ty {
                1 | 7 | 2 => self.b.get(at + i).copied().unwrap_or(0) as f64,
                6 => self.b.get(at + i).copied().unwrap_or(0) as i8 as f64,
                3 => self.u16(at + i * 2) as f64,
                8 => self.u16(at + i * 2) as u16 as i16 as f64,
                4 | 13 => self.u32(at + i * 4) as f64,
                9 => self.u32(at + i * 4) as u32 as i32 as f64,
                11 => f32::from_bits(self.u32(at + i * 4) as u32) as f64,
                5 => self.u32(at + i * 8) as f64 / (self.u32(at + i * 8 + 4) as f64).max(1e-9),
                10 => {
                    let d = self.u32(at + i * 8 + 4) as u32 as i32 as f64;
                    self.u32(at + i * 8) as u32 as i32 as f64 / if d == 0.0 { 1.0 } else { d }
                }
                _ => 0.0,
            })
            .collect()
    }
    fn num(&self, d: &Ifd, tag: u16, def: usize) -> usize {
        self.nums(d, tag).first().map_or(def, |v| *v as usize)
    }
}
fn open(b: &[u8]) -> Result<(Tiff<'_>, Ifd, Ifd), String> {
    let le = match b.get(..4) {
        Some([0x49, 0x49, 42, 0]) => true,
        Some([0x4D, 0x4D, 0, 42]) => false,
        _ => return Err("keine DNG-Datei".into()),
    };
    let t = Tiff { b, le };
    let main = t.ifd(t.u32(4));
    let raw = |d: &Ifd| matches!(t.num(d, 262, 0), 32803 | 34892);
    let best = std::iter::once(main.clone()).chain(t.nums(&main, 330).iter().map(|o| t.ifd(*o as usize))).filter(raw).max_by_key(|d| t.num(d, 256, 0));
    let r = best.ok_or("enthält keine Sensordaten")?;
    Ok((t, main, r))
}
pub fn head(path: &str) -> Result<Head, String> {
    let b = std::fs::read(path).map_err(|e| e.to_string())?;
    let (t, main, d) = open(&b)?;
    let (x, y) = active(&t, &d);
    let camera = main.get(&50708).or(main.get(&272)).map(|(_, n, at)| String::from_utf8_lossy(b.get(*at..at + n).unwrap_or(&[])).trim_end_matches('\0').trim().to_string()).unwrap_or_default();
    let turned = t.num(&main, 274, 1) >= 5;
    let (w, h) = ((x.1 - x.0) as u32, (y.1 - y.0) as u32);
    Ok(Head { w: if turned { h } else { w }, h: if turned { w } else { h }, fps: t.nums(&main, 51044).first().copied().filter(|f| *f > 0.5 && *f < 1000.0), camera })
}
/// used part of the sensor: (left, right), (top, bottom)
fn active(t: &Tiff, d: &Ifd) -> ((usize, usize), (usize, usize)) {
    let (w, h) = (t.num(d, 256, 0), t.num(d, 257, 0));
    let a = t.nums(d, 50829);
    match a[..] {
        [top, left, bottom, right] if right as usize <= w && bottom as usize <= h && right > left && bottom > top => ((left as usize, right as usize), (top as usize, bottom as usize)),
        _ => ((0, w), (0, h)),
    }
}

/// all pictures of a recording: same name, running number
pub fn sequence(path: &str) -> Vec<PathBuf> {
    let p = Path::new(path);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 {
        return vec![p.into()];
    }
    let (base, num) = stem.split_at(stem.len() - digits);
    let Ok(mut n) = num.parse::<u64>() else { return vec![p.into()] };
    let ext = p.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    let have: std::collections::HashSet<String> = std::fs::read_dir(p.parent().unwrap_or(Path::new("."))).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    let mut v = vec![p.to_path_buf()];
    loop {
        n += 1;
        let f = format!("{base}{n:0digits$}.{ext}");
        if !have.contains(&f) {
            return v;
        }
        v.push(p.with_file_name(f));
    }
}
/// the picture before this one exists: it belongs to the same recording
pub fn is_follower(path: &Path, all: &std::collections::HashSet<PathBuf>) -> bool {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (base, num) = stem.split_at(stem.len() - digits);
    match num.parse::<u64>() {
        Ok(n) if n > 0 => {
            let ext = path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
            all.contains(&path.with_file_name(format!("{base}{:0digits$}.{ext}", n - 1)))
        }
        _ => false,
    }
}

// ---------------------------------------------------------------- lossless JPEG (ITU T.81, process 14)

struct Bits<'a> {
    b: &'a [u8],
    at: usize,
    acc: u64,
    n: u32,
}
impl Bits<'_> {
    fn fill(&mut self) {
        while self.n <= 48 {
            let mut v = self.b.get(self.at).copied().unwrap_or(0);
            if v == 0xFF {
                if self.b.get(self.at + 1) == Some(&0) {
                    self.at += 1;
                } else {
                    // a marker: only zeros from here on
                    v = 0;
                    self.at = self.at.wrapping_sub(1);
                }
            }
            self.at = self.at.wrapping_add(1);
            self.acc = self.acc << 8 | v as u64;
            self.n += 8;
        }
    }
    fn peek(&self, k: u32) -> usize {
        (self.acc >> (self.n - k)) as usize & ((1 << k) - 1)
    }
}
struct Huff {
    /// 16 bit prefix: length << 8 | value
    t: Vec<u16>,
}
fn huff(b: &[u8]) -> Option<(Huff, usize)> {
    let counts = b.get(..16)?;
    let total: usize = counts.iter().map(|c| *c as usize).sum();
    let vals = b.get(16..16 + total)?;
    let mut t = vec![0u16; 65536];
    let (mut code, mut k) = (0usize, 0);
    for (l, c) in counts.iter().enumerate() {
        for _ in 0..*c {
            let (a, n) = (code << (15 - l), 1usize << (15 - l));
            t.get_mut(a..a + n)?.fill((l as u16 + 1) << 8 | vals[k] as u16);
            code += 1;
            k += 1;
        }
        code <<= 1;
    }
    Some((Huff { t }, 16 + total))
}
/// values line by line, components side by side: (values per line, lines, values)
pub fn ljpeg(b: &[u8]) -> Result<(usize, usize, Vec<u16>), String> {
    let bad = || "beschädigte JPEG-Daten".to_string();
    let mut at = 2;
    let mut tables: [Option<Huff>; 4] = [None, None, None, None];
    let (mut prec, mut w, mut h, mut comps) = (0u32, 0usize, 0usize, vec![]);
    let mut restart = 0usize;
    if b.get(..2) != Some(&[0xFF, 0xD8]) {
        return Err(bad());
    }
    loop {
        let m = b.get(at..at + 4).ok_or_else(bad)?;
        if m[0] != 0xFF {
            return Err(bad());
        }
        let len = u16::from_be_bytes([m[2], m[3]]) as usize;
        let d = b.get(at + 4..at + 2 + len).ok_or_else(bad)?;
        match m[1] {
            0xC3 => {
                if d.len() < 6 {
                    return Err(bad());
                }
                (prec, h, w) = (d[0] as u32, u16::from_be_bytes([d[1], d[2]]) as usize, u16::from_be_bytes([d[3], d[4]]) as usize);
                comps = d[6..].chunks_exact(3).take(d[5] as usize).map(|c| (c[0], 0usize)).collect();
            }
            0xC0..=0xC2 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Err("verlustbehaftet gepacktes DNG wird nicht unterstützt".into()),
            0xC4 => {
                let mut p = 0;
                while p < d.len() {
                    let (t, n) = huff(&d[p + 1..]).ok_or_else(bad)?;
                    // tables of class 1 belong to ordinary JPEG
                    if d[p] >> 4 == 0 {
                        tables[(d[p] & 3) as usize] = Some(t);
                    }
                    p += 1 + n;
                }
            }
            0xDD => restart = u16::from_be_bytes([d[0], d[1]]) as usize,
            0xDA => {
                let n = *d.first().ok_or_else(bad)? as usize;
                if d.len() < 4 + 2 * n || n != comps.len() || n == 0 || w * h == 0 || w * h * n > 1 << 28 {
                    return Err(bad());
                }
                for k in 0..n {
                    let (id, t) = (d[1 + 2 * k], d[2 + 2 * k] >> 4);
                    if let Some(c) = comps.iter_mut().find(|c| c.0 == id) {
                        c.1 = (t & 3) as usize;
                    }
                }
                let (pred, pt) = (d[1 + 2 * n], (d[3 + 2 * n] & 15) as u32);
                if prec <= pt || prec > 16 {
                    return Err(bad());
                }
                let mut r = Bits { b: &b[at + 2 + len..], at: 0, acc: 0, n: 0 };
                let hs: Vec<&Huff> = comps.iter().map(|c| tables[c.1].as_ref()).collect::<Option<_>>().ok_or_else(bad)?;
                let row = w * n;
                let mut o = vec![0u16; row * h];
                let start = 1i32 << (prec - pt - 1);
                let mut left = restart;
                for y in 0..h {
                    let mut fresh = y == 0;
                    if restart > 0 && y > 0 && left == 0 {
                        // skip to the marker
                        r.at = r.at.saturating_sub(8);
                        while r.b.get(r.at..r.at + 2).is_some_and(|m| !(m[0] == 0xFF && (0xD0..=0xD7).contains(&m[1]))) {
                            r.at += 1;
                        }
                        r = Bits { b: r.b, at: r.at + 2, acc: 0, n: 0 };
                        left = restart;
                        fresh = true;
                    }
                    for x in 0..w {
                        for (k, t) in hs.iter().enumerate() {
                            r.fill();
                            let e = t.t[r.peek(16)];
                            if e == 0 {
                                return Err(bad());
                            }
                            r.n -= (e >> 8) as u32;
                            let s = (e & 255) as u32;
                            let diff = match s {
                                0 => 0,
                                16 => 32768,
                                17.. => return Err(bad()),
                                _ => {
                                    let v = r.peek(s) as i32;
                                    r.n -= s;
                                    if v < 1 << (s - 1) {
                                        v - (1 << s) + 1
                                    } else {
                                        v
                                    }
                                }
                            };
                            let i = y * row + x * n + k;
                            let p = if x == 0 && fresh {
                                start
                            } else if x == 0 {
                                o[i - row] as i32
                            } else if fresh {
                                o[i - n] as i32
                            } else {
                                let (a, b, c) = (o[i - n] as i32, o[i - row] as i32, o[i - row - n] as i32);
                                match pred {
                                    1 => a,
                                    2 => b,
                                    3 => c,
                                    4 => a + b - c,
                                    5 => a + ((b - c) >> 1),
                                    6 => b + ((a - c) >> 1),
                                    7 => (a + b) >> 1,
                                    _ => 0,
                                }
                            };
                            o[i] = (p + diff) as u16;
                        }
                        left = left.saturating_sub(1);
                    }
                }
                if pt > 0 {
                    o.iter_mut().for_each(|v| *v <<= pt);
                }
                return Ok((row, h, o));
            }
            _ => {}
        }
        at += 2 + len;
    }
}

// ---------------------------------------------------------------- sensor values

fn rows<T: Send>(data: &mut [T], w: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    let h = data.len() / w.max(1);
    let per = h.div_ceil(n).max(1);
    std::thread::scope(|s| {
        for (k, c) in data.chunks_mut(per * w).enumerate() {
            let f = &f;
            s.spawn(move || {
                for (j, r) in c.chunks_mut(w).enumerate() {
                    f(k * per + j, r);
                }
            });
        }
    });
}

pub fn read(path: &str) -> Result<Dng, String> {
    let b = std::fs::read(path).map_err(|e| e.to_string())?;
    parse(&b)
}
pub fn parse(b: &[u8]) -> Result<Dng, String> {
    let (t, main, d) = open(b)?;
    let (w, h) = (t.num(&d, 256, 0), t.num(&d, 257, 0));
    let bits = t.num(&d, 258, 16);
    let spp = t.num(&d, 277, 1);
    let comp = t.num(&d, 259, 1);
    let lin = t.num(&d, 262, 0) == 34892;
    if w == 0 || h == 0 || w * h > 1 << 28 || !(8..=16).contains(&bits) || !(spp == 1 && !lin || spp == 3 && lin) {
        return Err(format!("dieses DNG wird nicht unterstützt ({bits} Bit, {spp} Werte je Bildpunkt)"));
    }
    if comp != 1 && comp != 7 {
        return Err("dieses DNG ist auf eine Art gepackt, die nicht unterstützt wird".into());
    }
    let row = w * spp;
    let tiled = d.contains_key(&322);
    let (tw, th, off, len) = if tiled { (t.num(&d, 322, w), t.num(&d, 323, h), t.nums(&d, 324), t.nums(&d, 325)) } else { (w, t.num(&d, 278, h).min(h), t.nums(&d, 273), t.nums(&d, 279)) };
    if tw == 0 || th == 0 || off.is_empty() || off.len() != len.len() {
        return Err("beschädigte DNG-Datei".into());
    }
    let across = w.div_ceil(tw);
    let part = |i: usize| -> Result<(usize, Vec<u16>), String> {
        let (o, l) = (off[i] as usize, len[i] as usize);
        let s = b.get(o..(o + l).min(b.len())).ok_or("Die Datei ist unvollständig")?;
        let vals = tw * spp;
        if comp == 7 {
            let (_, _, v) = ljpeg(s)?;
            // some cameras pack two lines into one, the order of the values is the same
            return Ok((vals, v));
        }
        let line = (vals * bits).div_ceil(8);
        let v = match bits {
            16 => s.chunks_exact(2).map(|c| if t.le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect(),
            8 => s.iter().map(|v| *v as u16).collect(),
            _ => {
                let mut v = Vec::with_capacity(vals * th);
                for r in s.chunks_exact(line) {
                    let (mut acc, mut n, mut k) = (0u32, 0, 0);
                    for _ in 0..vals {
                        while n < bits {
                            acc = acc << 8 | r[k] as u32;
                            k += 1;
                            n += 8;
                        }
                        n -= bits;
                        v.push((acc >> n) as u16 & ((1u32 << bits) - 1) as u16);
                    }
                }
                v
            }
        };
        Ok((vals, v))
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let parts: Vec<Result<(usize, usize, Vec<u16>), String>> = std::thread::scope(|s| {
        let k = std::thread::available_parallelism().map_or(4, |n| n.get()).min(off.len());
        let hs: Vec<_> = (0..k)
            .map(|_| {
                s.spawn(|| {
                    let mut o = vec![];
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= off.len() {
                            return o;
                        }
                        o.push(part(i).map(|p| (i, p.0, p.1)));
                    }
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap_or_else(|_| vec![Err("beschädigte DNG-Datei".into())])).collect()
    });
    let mut raw = vec![0u16; row * h];
    for p in parts {
        let (i, vals, v) = p?;
        let (x0, y0) = (i % across * tw * spp, i / across * th);
        for (y, r) in v.chunks_exact(vals).enumerate().take(h.saturating_sub(y0).min(th)) {
            let n = vals.min(row - x0);
            raw[(y0 + y) * row + x0..][..n].copy_from_slice(&r[..n]);
        }
    }
    let table: Vec<u16> = t.nums(&d, 50712).iter().map(|v| *v as u16).collect();
    let white = t.nums(&d, 50717);
    let white = |k: usize| white.get(k).or(white.first()).copied().unwrap_or(((1u32 << bits) - 1) as f64);
    let bd = t.nums(&d, 50713);
    let (br, bc) = (bd.first().map_or(1, |v| (*v as usize).max(1)), bd.get(1).map_or(1, |v| (*v as usize).max(1)));
    let black = t.nums(&d, 50714);
    let ((l, r), (top, bottom)) = active(&t, &d);
    let (aw, ah) = (r - l, bottom - top);
    let mut data = vec![0f32; aw * ah * spp];
    rows(&mut data, aw * spp, |y, o| {
        for (i, v) in o.iter_mut().enumerate() {
            let (x, c) = (i / spp, i % spp);
            let mut q = raw[(top + y) * row + l * spp + i];
            if !table.is_empty() {
                q = table[(q as usize).min(table.len() - 1)];
            }
            let b = black.get(((y % br) * bc + x % bc) * spp + c).or(black.first()).copied().unwrap_or(0.0);
            *v = ((q as f64 - b) / (white(c) - b).max(1.0)) as f32;
        }
    });
    let cfa = if lin {
        None
    } else {
        let p = t.nums(&d, 33422);
        let dim = t.nums(&d, 33421);
        if p.len() != 4 || dim != [2.0, 2.0] || p.iter().any(|v| *v > 2.0) {
            return Err("diese Anordnung der Sensorfarben wird nicht unterstützt".into());
        }
        Some([0, 1, 2, 3].map(|i| p[i] as u8))
    };
    let mat = |tag: u16| -> Option<[[f64; 3]; 3]> {
        let v = t.nums(&main, tag);
        (v.len() == 9).then(|| [[v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]]])
    };
    let mut cm = vec![];
    for (m, il, def) in [(50721, 50778, 17), (50722, 50779, 21)] {
        if let Some(m) = mat(m) {
            let k = match t.num(&main, il, def) {
                17 => 2856.0,
                20 => 5503.0,
                21 | 1 | 4 | 9 => 6504.0,
                22 => 7504.0,
                23 | 14 => 5003.0,
                2 | 12..=16 => 4200.0,
                3 | 24 => 3200.0,
                _ => 5503.0,
            };
            cm.push((k, m));
        }
    }
    if cm.is_empty() {
        // unknown sensor: treat its colours as Rec.709
        cm.push((6504.0, cs::inverse(&cs::xyz_of(0))));
    }
    let n = t.nums(&main, 50728);
    let mut me = Dng { w: aw, h: ah, data, cfa, cm, neutral: [1.0; 3], baseline: t.nums(&main, 50730).first().copied().unwrap_or(0.0), orientation: t.num(&main, 274, 1) as u16 };
    me.neutral = if n.len() == 3 && n.iter().all(|v| *v > 1e-4) {
        [n[0], n[1], n[2]]
    } else {
        let w = t.nums(&main, 50729);
        me.neutral_of(if w.len() == 2 { [w[0], w[1]] } else { [0.3127, 0.3290] })
    };
    Ok(me)
}

// ---------------------------------------------------------------- white balance

/// daylight and lamp light: xy of a colour temperature
pub fn xy_of(k: f64) -> [f64; 2] {
    let k = k.clamp(1700.0, 25000.0);
    let t = 1000.0 / k;
    if k >= 4500.0 {
        let x = if k <= 7000.0 { -4.6070 * t * t * t + 2.9678 * t * t + 0.09911 * t + 0.244063 } else { -2.0064 * t * t * t + 1.9018 * t * t + 0.24748 * t + 0.237040 };
        [x, -3.0 * x * x + 2.870 * x - 0.275]
    } else {
        let x = if k < 4000.0 { -0.2661239 * t * t * t - 0.2343589 * t * t + 0.8776956 * t + 0.179910 } else { -3.0258469 * t * t * t + 2.1070379 * t * t + 0.2226347 * t + 0.240390 };
        let y = if k < 2222.0 { -1.1063814 * x * x * x - 1.34811020 * x * x + 2.18555832 * x - 0.20219683 } else { -0.9549476 * x * x * x - 1.37418593 * x * x + 2.09137015 * x - 0.16748867 };
        [x, y]
    }
}
fn cct(xy: [f64; 2]) -> f64 {
    let n = (xy[0] - 0.3320) / (0.1858 - xy[1]);
    (449.0 * n * n * n + 3525.0 * n * n + 6823.3 * n + 5520.33).clamp(1700.0, 25000.0)
}
impl Dng {
    /// XYZ to sensor for a light
    fn cm(&self, k: f64) -> [[f64; 3]; 3] {
        let (a, b) = (&self.cm[0], self.cm.last().unwrap());
        let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
        if b.0 - a.0 < 1.0 {
            return a.1;
        }
        let f = ((1.0 / k - 1.0 / b.0) / (1.0 / a.0 - 1.0 / b.0)).clamp(0.0, 1.0);
        let mut m = a.1;
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] = a.1[i][j] * f + b.1[i][j] * (1.0 - f);
            }
        }
        m
    }
    fn neutral_of(&self, xy: [f64; 2]) -> [f64; 3] {
        let v = cs::times(&self.cm(cct(xy)), [xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1]]);
        let m = v.iter().copied().fold(1e-6, f64::max);
        v.map(|x| (x / m).max(1e-3))
    }
    /// the light the camera was set to
    fn shot_xy(&self) -> [f64; 2] {
        let mut xy = [0.3457, 0.3585];
        for _ in 0..30 {
            let v = cs::times(&cs::inverse(&self.cm(cct(xy))), self.neutral);
            let s: f64 = v.iter().sum();
            let n = [v[0] / s, v[1] / s];
            let d = (n[0] - xy[0]).abs() + (n[1] - xy[1]).abs();
            xy = [(n[0]).clamp(0.2, 0.6), (n[1]).clamp(0.2, 0.55)];
            if d < 1e-7 {
                break;
            }
        }
        xy
    }
    pub fn shot_kelvin(&self) -> f64 {
        cct(self.shot_xy())
    }

    /// develops the picture to about `tw` x `th` (exactly that size)
    pub fn develop(&self, s: &RawDev, tw: usize, th: usize) -> Frame {
        let mut xy = if s.kelvin > 0.0 { xy_of(s.kelvin as f64) } else { self.shot_xy() };
        // tint: across the line of the lamp colours
        xy[1] += s.tint as f64 * 0.0004;
        let n = if s.kelvin > 0.0 || s.tint != 0.0 { self.neutral_of(xy) } else { self.neutral };
        // sensor -> XYZ of the scene -> as if lit by D65 -> wide gamut
        let m = cs::mul3(&cs::inverse(&cs::xyz_of(9)), &cs::mul3(&cs::adapt(xy), &cs::inverse(&self.cm(cct(xy)))));
        let white = cs::times(&m, n);
        let g = 2f64.powf(s.exposure as f64 + self.baseline) / white[1].max(1e-6);
        let mm = [0, 1, 2].map(|i| [0, 1, 2].map(|j| (m[i][j] * n[j] * g) as f32));
        let gain = n.map(|v| (1.0 / v) as f32);
        let turned = self.orientation >= 5;
        let (dw, dh) = if turned { (th, tw) } else { (tw, th) };
        let rgb = self.colours(dw, dh);
        // brightness at which the first colour is full
        let full = gain.iter().copied().fold(f32::MAX, f32::min);
        let mut out = vec![0u16; dw * dh * 4];
        rows(&mut out, dw * 4, |y, o| {
            for (x, p) in o.chunks_exact_mut(4).enumerate() {
                let c = rgb[y * dw + x];
                let mut v = [c[0] * gain[0], c[1] * gain[1], c[2] * gain[2]];
                if s.recover {
                    // a colour that is full is guessed from those that still show something
                    let cut = [c[0] >= 0.985, c[1] >= 0.985, c[2] >= 0.985];
                    if cut.iter().any(|x| *x) {
                        let rest: Vec<f32> = (0..3).filter(|k| !cut[*k]).map(|k| v[k]).collect();
                        let guess = if rest.is_empty() { v.iter().copied().fold(0.0, f32::max) } else { rest.iter().sum::<f32>() / rest.len() as f32 };
                        for k in 0..3 {
                            if cut[k] {
                                v[k] = v[k].max(guess);
                            }
                        }
                    }
                } else {
                    v = v.map(|x| x.min(full));
                }
                for k in 0..3 {
                    let l = mm[k][0] * v[0] + mm[k][1] * v[1] + mm[k][2] * v[2];
                    p[k] = (cs::encode(9, l).clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
                }
                p[3] = 65535;
            }
        });
        let out = turn(out, dw, dh, self.orientation);
        Frame::of16(tw, th, out)
    }

    /// three colours per pixel in the wanted size
    fn colours(&self, dw: usize, dh: usize) -> Vec<[f32; 3]> {
        let (w, h) = (self.w, self.h);
        let Some(p) = self.cfa else {
            let i: Vec<[f32; 3]> = self.data.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
            return resize(&i, w, h, dw, dh);
        };
        if dw * 2 <= w && dh * 2 <= h {
            // each group of four cells gives one pixel
            let (hw, hh) = (w / 2, h / 2);
            let mut o = vec![[0f32; 3]; hw * hh];
            rows(&mut o, hw, |y, r| {
                for (x, q) in r.iter_mut().enumerate() {
                    let i = y * 2 * w + x * 2;
                    for (k, v) in [self.data[i], self.data[i + 1], self.data[i + w], self.data[i + w + 1]].iter().enumerate() {
                        q[p[k] as usize] += if p[k] == 1 { v * 0.5 } else { *v };
                    }
                }
            });
            return resize(&o, hw, hh, dw, dh);
        }
        // Malvar-He-Cutler
        let at = |x: isize, y: isize| {
            let x = if x < 0 { -x } else if x >= w as isize { 2 * w as isize - 2 - x } else { x };
            let y = if y < 0 { -y } else if y >= h as isize { 2 * h as isize - 2 - y } else { y };
            self.data[y as usize * w + x as usize]
        };
        let mut o = vec![[0f32; 3]; w * h];
        rows(&mut o, w, |y, r| {
            let yi = y as isize;
            for (x, q) in r.iter_mut().enumerate() {
                let xi = x as isize;
                let col = |dx: usize, dy: usize| p[((y + dy) & 1) * 2 + ((x + dx) & 1)] as usize;
                let c = self.data[y * w + x];
                let (l1, r1, u1, d1) = (at(xi - 1, yi), at(xi + 1, yi), at(xi, yi - 1), at(xi, yi + 1));
                let (hh2, vv2) = (at(xi - 2, yi) + at(xi + 2, yi), at(xi, yi - 2) + at(xi, yi + 2));
                let diag = at(xi - 1, yi - 1) + at(xi + 1, yi - 1) + at(xi - 1, yi + 1) + at(xi + 1, yi + 1);
                let me = col(0, 0);
                q[me] = c;
                if me == 1 {
                    let side = |a: f32, b: f32, along: f32, cross: f32| (5.0 * c + 4.0 * (a + b) - diag - along + 0.5 * cross) / 8.0;
                    q[col(1, 0)] = side(l1, r1, hh2, vv2).max(0.0);
                    q[col(0, 1)] = side(u1, d1, vv2, hh2).max(0.0);
                } else {
                    q[1] = ((4.0 * c + 2.0 * (l1 + r1 + u1 + d1) - hh2 - vv2) / 8.0).max(0.0);
                    q[col(1, 1)] = ((6.0 * c + 2.0 * diag - 1.5 * (hh2 + vv2)) / 8.0).max(0.0);
                }
            }
        });
        resize(&o, w, h, dw, dh)
    }
}
fn turn(p: Vec<u16>, w: usize, h: usize, o: u16) -> Vec<u16> {
    if !(2..=8).contains(&o) {
        return p;
    }
    let (nw, nh) = if o >= 5 { (h, w) } else { (w, h) };
    let mut r = vec![0u16; p.len()];
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match o {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            r[(y * nw + x) * 4..][..4].copy_from_slice(&p[(sy * w + sx) * 4..][..4]);
        }
    }
    r
}
/// which cells of `n` make each of `d`
fn plan(n: usize, d: usize) -> Vec<Vec<(usize, f32)>> {
    let k = n as f32 / d as f32;
    (0..d)
        .map(|i| {
            if k > 1.0 {
                let (a, b) = (i as f32 * k, (i + 1) as f32 * k);
                (a as usize..(b.ceil() as usize).min(n)).map(|j| (j, ((j + 1) as f32).min(b) - (j as f32).max(a))).filter(|x| x.1 > 0.0).map(|(j, w)| (j, w / k)).collect()
            } else {
                let c = ((i as f32 + 0.5) * k - 0.5).clamp(0.0, (n - 1) as f32);
                let j = c as usize;
                vec![(j, 1.0 - c.fract()), ((j + 1).min(n - 1), c.fract())]
            }
        })
        .collect()
}
/// the same for finished pictures (four 16 bit values per pixel, the last one full)
pub fn resize16(s: &[u16], w: usize, h: usize, dw: usize, dh: usize) -> Vec<u16> {
    let (px, py) = (plan(w, dw), plan(h, dh));
    let mut o = vec![65535u16; dw * dh * 4];
    rows(&mut o, dw * 4, |y, r| {
        let mut sum = vec![[0f32; 3]; dw];
        for (j, ky) in &py[y] {
            let line = &s[j * w * 4..][..w * 4];
            for (o, p) in sum.iter_mut().zip(&px) {
                for (i, kx) in p {
                    let k = kx * ky;
                    for c in 0..3 {
                        o[c] += line[i * 4 + c] as f32 * k;
                    }
                }
            }
        }
        for (o, v) in r.chunks_exact_mut(4).zip(&sum) {
            for c in 0..3 {
                o[c] = (v[c] + 0.5) as u16;
            }
        }
    });
    o
}
/// area average when shrinking, linear when growing
fn resize(s: &[[f32; 3]], w: usize, h: usize, dw: usize, dh: usize) -> Vec<[f32; 3]> {
    if (w, h) == (dw, dh) {
        return s.to_vec();
    }
    let (px, py) = (plan(w, dw), plan(h, dh));
    let mut a = vec![[0f32; 3]; dw * h];
    rows(&mut a, dw, |y, r| {
        for (o, p) in r.iter_mut().zip(&px) {
            for (j, k) in p {
                for c in 0..3 {
                    o[c] += s[y * w + j][c] * k;
                }
            }
        }
    });
    let mut o = vec![[0f32; 3]; dw * dh];
    rows(&mut o, dw, |y, r| {
        for (j, k) in &py[y] {
            for (o, i) in r.iter_mut().zip(&a[j * dw..]) {
                for c in 0..3 {
                    o[c] += i[c] * k;
                }
            }
        }
    });
    o
}

#[cfg(test)]
pub mod tests {
    use super::*;
    /// a small CinemaDNG: camera colours = Rec.709, white at (r 0.5, g 1, b 0.6)
    pub fn build(w: usize, h: usize, bits: usize, pack: bool, big: bool, tile: bool, fps: Option<f64>, f: impl Fn(usize, usize) -> [f64; 3]) -> Vec<u8> {
        let max = ((1u32 << bits) - 1) as f64;
        let black = (max / 64.0).round();
        let neutral = [0.5, 1.0, 0.6];
        let v: Vec<u16> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let k = [[0, 1], [1, 2]][y & 1][x & 1];
                (black + (f(x, y)[k] * neutral[k]).clamp(0.0, 1.0) * (max - black)).round() as u16
            })
            .collect();
        let (tw, th) = if tile { (w / 2, h / 2) } else { (w, h) };
        let mut parts = vec![];
        for ty in 0..h / th {
            for tx in 0..w / tw {
                let sub: Vec<u16> = (0..tw * th).map(|i| v[(ty * th + i / tw) * w + tx * tw + i % tw]).collect();
                parts.push(if pack {
                    encode(&sub, tw / 2, th, 2, bits as u8)
                } else if bits == 16 {
                    sub.iter().flat_map(|x| if big { x.to_be_bytes() } else { x.to_le_bytes() }).collect()
                } else {
                    let mut o = vec![];
                    for r in sub.chunks(tw) {
                        let (mut acc, mut n) = (0u64, 0);
                        for x in r {
                            acc = acc << bits | *x as u64;
                            n += bits;
                            while n >= 8 {
                                n -= 8;
                                o.push((acc >> n) as u8);
                            }
                        }
                        if n > 0 {
                            o.push((acc << (8 - n)) as u8);
                        }
                    }
                    o
                });
            }
        }
        let e16 = |x: u16| if big { x.to_be_bytes() } else { x.to_le_bytes() };
        let e32 = |x: u32| if big { x.to_be_bytes() } else { x.to_le_bytes() };
        let m = cs::inverse(&cs::xyz_of(0));
        // sensor values of a white surface in daylight are `neutral`: the matrix contains it
        let mut mat: Vec<u8> = vec![];
        for i in 0..3 {
            for j in 0..3 {
                mat.extend(e32((m[i][j] * neutral[i] * 10000.0).round() as i32 as u32));
                mat.extend(e32(10000));
            }
        }
        let rat = |v: &[f64]| v.iter().flat_map(|x| [e32((x * 10000.0).round() as i32 as u32), e32(10000)].concat()).collect::<Vec<u8>>();
        let longs = |v: &[usize]| v.iter().flat_map(|x| e32(*x as u32)).collect::<Vec<u8>>();
        let shorts = |v: &[usize]| v.iter().flat_map(|x| e16(*x as u16)).collect::<Vec<u8>>();
        let mut at = 8;
        let offs: Vec<usize> = parts.iter().map(|p| { let o = at; at += p.len(); o }).collect();
        let lens: Vec<usize> = parts.iter().map(|p| p.len()).collect();
        let mut tags: Vec<(u16, u16, usize, Vec<u8>)> = vec![
            (256, 4, 1, longs(&[w])),
            (257, 4, 1, longs(&[h])),
            (258, 3, 1, shorts(&[bits])),
            (259, 3, 1, shorts(&[if pack { 7 } else { 1 }])),
            (262, 3, 1, shorts(&[32803])),
            (277, 3, 1, shorts(&[1])),
            (33421, 3, 2, shorts(&[2, 2])),
            (33422, 1, 4, vec![0, 1, 1, 2]),
            (50714, 3, 1, shorts(&[black as usize])),
            (50717, 4, 1, longs(&[max as usize])),
            (50721, 10, 9, mat),
            (50728, 5, 3, rat(&neutral)),
            (50778, 3, 1, shorts(&[21])),
        ];
        if tile {
            tags.extend([(322, 4, 1, longs(&[tw])), (323, 4, 1, longs(&[th])), (324, 4, offs.len(), longs(&offs)), (325, 4, lens.len(), longs(&lens))]);
        } else {
            tags.extend([(273, 4, 1, longs(&offs)), (278, 4, 1, longs(&[h])), (279, 4, 1, longs(&lens))]);
        }
        if let Some(f) = fps {
            tags.push((51044, 10, 1, rat(&[f])));
        }
        tags.sort_by_key(|t| t.0);
        let mut o = if big { vec![0x4D, 0x4D, 0, 42] } else { vec![0x49, 0x49, 42, 0] };
        let ifd = at.next_multiple_of(2);
        o.extend(e32(ifd as u32));
        o.extend(parts.concat());
        o.resize(ifd, 0);
        o.extend(e16(tags.len() as u16));
        let mut extra = ifd + 2 + tags.len() * 12 + 4;
        let mut tail = vec![];
        for (t, ty, n, d) in tags {
            o.extend(e16(t));
            o.extend(e16(ty));
            o.extend(e32(n as u32));
            if d.len() <= 4 {
                let mut d = d;
                d.resize(4, 0);
                o.extend(d);
            } else {
                o.extend(e32(extra as u32));
                extra += d.len();
                tail.extend(d);
            }
        }
        o.extend([0; 4]);
        o.extend(tail);
        o
    }
    /// lossless JPEG with predictor 1 and a fixed code of five bits
    fn encode(v: &[u16], w: usize, h: usize, comps: usize, prec: u8) -> Vec<u8> {
        let mut o = vec![0xFF, 0xD8, 0xFF, 0xC4, 0, 19 + 17, 0, 0, 0, 0, 0, 17];
        o.extend([0; 11]);
        o.extend(0..17u8);
        o.extend([0xFF, 0xC3, 0, (8 + 3 * comps) as u8, prec]);
        o.extend((h as u16).to_be_bytes());
        o.extend((w as u16).to_be_bytes());
        o.push(comps as u8);
        for k in 0..comps {
            o.extend([k as u8, 0x11, 0]);
        }
        o.extend([0xFF, 0xDA, 0, (6 + 2 * comps) as u8, comps as u8]);
        for k in 0..comps {
            o.extend([k as u8, 0]);
        }
        o.extend([1, 0, 0]);
        let (mut acc, mut n) = (0u64, 0u32);
        let mut put = |b: u64, k: u32, o: &mut Vec<u8>, flush: bool| {
            acc = acc << k | b;
            n += k;
            if flush && n % 8 > 0 {
                let f = 8 - n % 8;
                acc <<= f;
                n += f;
            }
            while n >= 8 {
                n -= 8;
                let x = (acc >> n) as u8;
                o.push(x);
                if x == 0xFF {
                    o.push(0);
                }
            }
        };
        let row = w * comps;
        for i in 0..row * h {
            let (x, y) = (i % row, i / row);
            let p = if x >= comps { v[i - comps] as i32 } else if y > 0 { v[i - row] as i32 } else { 1 << (prec - 1) };
            let d = v[i] as i32 - p;
            let s = 32 - d.unsigned_abs().leading_zeros();
            put(s as u64, 5, &mut o, false);
            if s > 0 && s < 16 {
                put((if d < 0 { d + (1 << s) - 1 } else { d }) as u64, s, &mut o, false);
            }
        }
        put(0, 0, &mut o, true);
        o.extend([0xFF, 0xD9]);
        o
    }
    pub fn lin(f: &Frame, x: usize, y: usize) -> [f32; 3] {
        let i = (y * f.w + x) * 4;
        [0, 1, 2].map(|k| cs::decode(9, f.deep[i + k] as f32 / 65535.0))
    }

    #[test]
    fn all_kinds_of_packing_give_the_same_picture() {
        // grey ramp from left to right, below a red area
        let scene = |x: usize, y: usize| if y < 32 { [x as f64 / 64.0; 3] } else { [0.5, 0.05, 0.05] };
        for (bits, pack, big, tile) in [(16, false, false, false), (16, false, true, false), (12, false, false, false), (10, false, true, true), (14, true, false, false), (12, true, false, true), (16, true, true, true)] {
            let d = parse(&build(64, 64, bits, pack, big, tile, None, scene)).unwrap();
            for (tw, th) in [(64, 64), (32, 32), (16, 16)] {
                let f = d.develop(&RawDev::default(), tw, th);
                let g = lin(&f, tw / 2, th / 4);
                assert!(g.iter().all(|v| (v - 0.5).abs() < 0.03), "{bits} {pack} {big} {tile} {tw}: Grau {g:?}");
                let c = cs::Transform::new(&crate::model::Cst { enabled: true, gamut_in: 9, curve_in: 3, gamut_out: 0, curve_out: 3, tonemap: false }).apply(lin(&f, tw / 2, th * 3 / 4));
                assert!((c[0] - 0.5).abs() < 0.03 && (c[1] - 0.05).abs() < 0.02 && (c[2] - 0.05).abs() < 0.02, "{bits} {pack} {big} {tile} {tw}: Rot {c:?}");
            }
        }
    }
    #[test]
    fn white_balance_exposure_and_highlights() {
        let d = parse(&build(64, 64, 14, true, false, false, None, |x, _| [x as f64 / 32.0; 3])).unwrap();
        assert!((d.shot_kelvin() - 6500.0).abs() < 150.0, "{}", d.shot_kelvin());
        let v = |s: RawDev, x: usize| lin(&d.develop(&s, 64, 64), x, 32);
        let base = v(RawDev::default(), 16);
        let up = v(RawDev { exposure: 1.0, ..Default::default() }, 16);
        assert!((up[1] / base[1] - 2.0).abs() < 0.02, "{base:?} {up:?}");
        // picture set to a warmer lamp than it was: becomes bluer
        let cold = v(RawDev { kelvin: 3200.0, ..Default::default() }, 16);
        assert!(cold[2] > cold[0] * 1.5, "{cold:?}");
        let same = v(RawDev { kelvin: 6500.0, ..Default::default() }, 16);
        assert!((0..3).all(|k| (same[k] - base[k]).abs() < 0.02), "{same:?}");
        // green is full from 1.0 on, red and blue go further: grey stays grey, and shows more
        let (cut, rec) = (v(RawDev { recover: false, ..Default::default() }, 44), v(RawDev::default(), 44));
        assert!(cut.iter().all(|c| (c - 1.0).abs() < 0.03), "{cut:?}");
        assert!(rec.iter().all(|c| (c - 1.375).abs() < 0.05), "{rec:?}");
    }
    /// FFmpeg's encoder as a second opinion on lossless JPEG
    #[test]
    fn lossless_jpeg_of_another_program() {
        for pred in ["left", "plane"] {
            let run = |args: &[&str]| crate::media::ffmpeg_cmd("ffmpeg").args(["-v", "error", "-nostdin", "-f", "lavfi", "-i", "testsrc2=s=128x96:d=0.04:r=25,format=bgr24", "-frames:v", "1"]).args(args).args(["-f", "rawvideo", "-"]).output().ok();
            let (Some(j), Some(r)) = (run(&["-c:v", "ljpeg", "-pred", pred, "-pix_fmt", "bgr24"]), run(&["-c:v", "rawvideo", "-pix_fmt", "rgb24"])) else { return };
            assert!(!j.stdout.is_empty(), "{}", String::from_utf8_lossy(&j.stderr));
            let (row, h, v) = ljpeg(&j.stdout).unwrap();
            assert_eq!((row, h), (384, 96));
            // FFmpeg stores brightness, and blue and red as difference to green, all modulo 512
            let ok = v.chunks(3).zip(r.stdout.chunks(3)).filter(|(a, c)| {
                let (r, g, b) = (c[0] as i32, c[1] as i32, c[2] as i32);
                let a = [a[0], a[1], a[2]].map(|v| v as i32 & 511);
                a == [(b + 2 * g + r) >> 2, b - g + 256, r - g + 256]
            }).count();
            assert!(ok == 128 * 96, "{pred}: {ok} von {}; {:?} {:?}", 128 * 96, &v[..6], &r.stdout[..6]);
        }
    }
}
