//! Titles: installed fonts, layout with alignment, outline, shadow and animation.
use crate::imgops::{blur, par_rows, smoothstep, Img};
use crate::model::*;
use ab_glyph::{Font, FontVec, ScaleFont};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex, OnceLock};

/// family -> faces (bold, italic, file, index inside a collection)
type Faces = BTreeMap<String, Vec<(bool, bool, String, u32)>>;

fn scan() -> Faces {
    let mut out: Faces = BTreeMap::new();
    let mut dirs = vec!["C:\\Windows\\Fonts".to_string(), "/usr/share/fonts".into(), "/Library/Fonts".into()];
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        dirs.push(format!("{l}\\Microsoft\\Windows\\Fonts"));
    }
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
                continue;
            }
            let _ = read_names(&p.to_string_lossy(), &mut out);
        }
    }
    out
}

/// only reads the name and OS/2 tables, not the whole file
fn read_names(path: &str, out: &mut Faces) -> Option<()> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut at = |f: &mut std::fs::File, pos: u64, n: usize| -> Option<Vec<u8>> {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut b = vec![0u8; n];
        f.read_exact(&mut b).ok()?;
        Some(b)
    };
    let u32be = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let head = at(&mut f, 0, 12)?;
    let offs: Vec<u32> = if &head[..4] == b"ttcf" {
        let n = u32be(&head[8..12]).min(64) as usize;
        at(&mut f, 12, n * 4)?.chunks(4).map(u32be).collect()
    } else {
        vec![0]
    };
    for (idx, o) in offs.iter().enumerate() {
        let h = at(&mut f, *o as u64, 12)?;
        let n = u16::from_be_bytes([h[4], h[5]]) as usize;
        let dir = at(&mut f, *o as u64 + 12, n * 16)?;
        let mut name = None;
        let mut os2 = None;
        for r in dir.chunks(16) {
            let (pos, len) = (u32be(&r[8..12]) as u64, u32be(&r[12..16]) as usize);
            if len > 4 << 20 {
                continue;
            }
            match &r[..4] {
                b"name" => name = at(&mut f, pos, len),
                b"OS/2" => os2 = at(&mut f, pos, len),
                _ => {}
            }
        }
        let Some(nt) = name else { continue };
        let Some(t) = ttf_parser::name::Table::parse(&nt) else { continue };
        let get = |id: u16| {
            let all: Vec<_> = t.names.into_iter().filter(|x| x.name_id == id && x.is_unicode()).collect();
            all.iter().find(|x| x.language_id == 0x409).or(all.first()).and_then(|x| x.to_string())
        };
        // "typographic family" keeps Light, Black … apart by adding the subfamily
        let Some(fam) = get(1) else { continue };
        if fam.starts_with('@') || fam.trim().is_empty() {
            continue;
        }
        let (bold, italic) = os2.as_deref().and_then(ttf_parser::os2::Table::parse).map(|o| (o.is_bold() || o.weight().to_number() >= 700, o.style() != ttf_parser::Style::Normal)).unwrap_or((false, false));
        out.entry(fam).or_default().push((bold, italic, path.to_string(), idx as u32));
    }
    Some(())
}

fn faces() -> &'static Faces {
    static F: OnceLock<Faces> = OnceLock::new();
    F.get_or_init(scan)
}

/// names of all installed font families (sorted)
pub fn families() -> Vec<String> {
    faces().keys().cloned().collect()
}

pub fn font(family: &str, bold: bool) -> Arc<FontVec> {
    static C: OnceLock<Mutex<HashMap<(String, bool), Arc<FontVec>>>> = OnceLock::new();
    let c = C.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (family.to_string(), bold);
    if let Some(f) = c.lock().unwrap().get(&key) {
        return f.clone();
    }
    let load = |fam: &str| -> Option<FontVec> {
        let v = faces().get(fam)?;
        let best = v.iter().min_by_key(|(b, i, _, _)| (*i as u8) * 2 + (*b != bold) as u8)?;
        FontVec::try_from_vec_and_index(std::fs::read(&best.2).ok()?, best.3).ok()
    };
    let f = if family.is_empty() { None } else { load(family) };
    let f = Arc::new(f.unwrap_or_else(|| {
        for n in if bold { ["segoeuib.ttf", "arialbd.ttf"] } else { ["segoeui.ttf", "arial.ttf"] } {
            if let Some(f) = std::fs::read(format!("C:\\Windows\\Fonts\\{n}")).ok().and_then(|b| FontVec::try_from_vec(b).ok()) {
                return f;
            }
        }
        FontVec::try_from_vec(epaint_default_fonts::UBUNTU_LIGHT.to_vec()).unwrap()
    }));
    c.lock().unwrap().insert(key, f.clone());
    f
}

struct Block<'a> {
    text: &'a str,
    size: f32,
    /// left edge, centre or right edge (depending on `align`)
    x: f32,
    cy: f32,
    align: u8,
    bold: bool,
    tracking: f32,
}

fn widths(font: &FontVec, b: &Block) -> Vec<f32> {
    let sf = font.as_scaled(b.size.max(1.0));
    b.text
        .split('\n')
        .map(|l| {
            let mut w = 0.0;
            let mut prev = None;
            for ch in l.chars() {
                let id = sf.glyph_id(ch);
                if let Some(p) = prev {
                    w += sf.kern(p, id);
                }
                w += sf.h_advance(id) + b.tracking * b.size;
                prev = Some(id);
            }
            w
        })
        .collect()
}

/// draws one text block with outline and shadow; `chars` limits the visible characters
fn draw(img: &mut Img, b: &Block, st: &TitleStyle, color: [u8; 4], bg: Option<[u8; 4]>, alpha: f32, chars: usize) {
    let (w, h) = (img.w, img.h);
    let font = font(&st.font, b.bold);
    let sf = font.as_scaled(b.size.max(1.0));
    let ws = widths(&font, b);
    let line_h = (sf.height() + sf.line_gap()) * st.line_spacing.clamp(0.3, 4.0);
    let total = line_h * ws.len() as f32;
    let maxw = ws.iter().cloned().fold(0.0, f32::max);
    let top = b.cy - total / 2.0;
    let left = match b.align {
        0 => b.x,
        2 => b.x - maxw,
        _ => b.x - maxw / 2.0,
    };
    let c4 = |c: [u8; 4], k: f32| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0 * k];
    if let Some(bgc) = bg {
        let pad = b.size * 0.35;
        let (x0, x1, y0, y1) = (left - pad, left + maxw + pad, top - pad * 0.5, top + total + pad * 0.5);
        let c = c4(bgc, alpha);
        over(img, c, |x, y| ((x + 0.5 - x0).min(x1 - x - 0.5) + 0.5).clamp(0.0, 1.0) * ((y + 0.5 - y0).min(y1 - y - 0.5) + 0.5).clamp(0.0, 1.0));
    }
    // coverage of the glyphs
    let mut cov = vec![0f32; w * h];
    let mut left_chars = chars;
    for (li, l) in b.text.split('\n').enumerate() {
        let mut x = match b.align {
            0 => left,
            2 => left + maxw - ws[li],
            _ => left + (maxw - ws[li]) / 2.0,
        };
        let base = top + li as f32 * line_h + sf.ascent();
        let mut prev = None;
        for ch in l.chars() {
            if left_chars == 0 {
                break;
            }
            left_chars -= 1;
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            if let Some(og) = font.outline_glyph(id.with_scale_and_position(b.size, ab_glyph::point(x, base))) {
                let bb = og.px_bounds();
                og.draw(|gx, gy, c| {
                    let (px, py) = (bb.min.x as i64 + gx as i64, bb.min.y as i64 + gy as i64);
                    if px >= 0 && py >= 0 && px < w as i64 && py < h as i64 {
                        let v = &mut cov[py as usize * w + px as usize];
                        *v = (*v + c).min(1.0);
                    }
                });
            }
            x += sf.h_advance(id) + b.tracking * b.size;
            prev = Some(id);
        }
    }
    let r = st.outline * b.size;
    let body: Vec<f32> = if r > 0.2 { grow(&cov, w, h, r) } else { vec![] };
    let shape: &[f32] = if body.is_empty() { &cov } else { &body };
    if st.shadow > 0.0 {
        let off = (st.shadow * b.size) as i64;
        let mut m = Img::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = (x as i64 - off, y as i64 - off);
                if sx >= 0 && sy >= 0 {
                    m.px[y * w + x][3] = shape[sy as usize * w + sx as usize];
                }
            }
        }
        let m = blur(&m, st.shadow_blur * b.size);
        over(img, c4(st.shadow_color, alpha), |x, y| m.px[y as usize * w + x as usize][3]);
    }
    if !body.is_empty() {
        over(img, c4(st.outline_color, alpha), |x, y| body[y as usize * w + x as usize]);
    }
    over(img, c4(color, alpha), |x, y| cov[y as usize * w + x as usize]);
}

/// lay a colour over the picture (straight alpha)
fn over(img: &mut Img, c: [f32; 4], f: impl Fn(f32, f32) -> f32 + Sync) {
    par_rows(img, |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            let a = f(x as f32, y as f32) * c[3];
            if a <= 0.0 {
                continue;
            }
            let o = a + p[3] * (1.0 - a);
            for k in 0..3 {
                p[k] = (c[k] * a + p[k] * p[3] * (1.0 - a)) / o;
            }
            p[3] = o;
        }
    });
}

/// widen a mask by r pixels (exact Euclidean distance)
fn grow(cov: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    const INF: f32 = 1e12;
    let line = |f: &[f32], out: &mut [f32]| {
        let n = f.len();
        let mut v = vec![0usize; n];
        let mut z = vec![0f32; n + 1];
        let mut k = 0;
        z[0] = -INF;
        z[1] = INF;
        for q in 1..n {
            loop {
                let p = v[k];
                let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * (q as f32 - p as f32));
                if s <= z[k] && k > 0 {
                    k -= 1;
                    continue;
                }
                if s <= z[k] {
                    v[0] = q;
                    z[1] = INF;
                } else {
                    k += 1;
                    v[k] = q;
                    z[k] = s;
                    z[k + 1] = INF;
                }
                break;
            }
        }
        k = 0;
        for (q, o) in out.iter_mut().enumerate() {
            while z[k + 1] < q as f32 {
                k += 1;
            }
            let d = q as f32 - v[k] as f32;
            *o = d * d + f[v[k]];
        }
    };
    let mut d: Vec<f32> = cov.iter().map(|c| if *c > 0.0 { (1.0 - c) * (1.0 - c) } else { 1e9 }).collect();
    let mut col = vec![0f32; h];
    let mut o = vec![0f32; h.max(w)];
    for x in 0..w {
        if (0..h).all(|y| d[y * w + x] >= 1e9) {
            continue;
        }
        for y in 0..h {
            col[y] = d[y * w + x];
        }
        line(&col, &mut o[..h]);
        for y in 0..h {
            d[y * w + x] = o[y];
        }
    }
    for row in d.chunks_mut(w) {
        let src = row.to_vec();
        line(&src, row);
    }
    d.iter().map(|v| (r + 0.5 - v.sqrt()).clamp(0.0, 1.0)).collect()
}

/// Render a title clip into a transparent image. `rel` = frame inside the clip, `dur` = its length.
pub fn render_title(kind: TitleKind, s: &TitleSettings, w: usize, h: usize, rel: i64, dur: i64) -> Img {
    let mut img = Img::new(w, h);
    let (wf, hf) = (w as f32, h as f32);
    let size = s.size * hf;
    let st = &s.x;
    let bg = if s.background { Some(s.bg_color) } else { None };
    let n = st.anim_frames.max(1) as f32;
    // 0 = not yet there, 1 = fully visible
    let ki = if st.anim_in == 0 { 1.0 } else { ((rel as f32 + 1.0) / n).clamp(0.0, 1.0) };
    let ko = if st.anim_out == 0 { 1.0 } else { ((dur - rel) as f32 / n).clamp(0.0, 1.0) };
    let (kind_a, k) = if ko < 1.0 { (st.anim_out, ko) } else { (st.anim_in, ki) };
    let e = smoothstep(0.0, 1.0, k);
    let (mut dx, mut dy, mut zoom, mut alpha) = (0.0, 0.0, 1.0, 1.0);
    let mut chars = usize::MAX;
    let mut soft = 0.0;
    if k < 1.0 {
        match kind_a {
            1 => alpha = e,
            2 => {
                dy = (1.0 - e) * size * 1.5;
                alpha = e;
            }
            3 => {
                dx = -(1.0 - e) * wf * 0.35;
                alpha = e;
            }
            4 => {
                dx = (1.0 - e) * wf * 0.35;
                alpha = e;
            }
            5 => {
                zoom = 0.5 + 0.5 * e;
                alpha = e;
            }
            6 => chars = (s.text.chars().filter(|c| *c != '\n').count() as f32 * k).round() as usize,
            7 => {
                soft = (1.0 - e) * size * 0.5;
                alpha = e;
            }
            _ => {}
        }
    }
    let ax = match st.align {
        0 => wf * 0.08,
        2 => wf * 0.92,
        _ => wf / 2.0,
    };
    match kind {
        TitleKind::Text | TitleKind::Centered => {
            let b = Block { text: &s.text, size: size * zoom, x: ax + s.pos_x * wf + dx, cy: hf / 2.0 - s.pos_y * hf + dy, align: st.align, bold: s.bold || kind == TitleKind::Centered, tracking: s.tracking };
            draw(&mut img, &b, st, s.color, bg, alpha, chars);
        }
        TitleKind::LowerThird => {
            let slide = if st.anim_in == 0 { smoothstep(0.0, 0.12 * dur.max(1) as f32, rel as f32) } else { 1.0 };
            let slide = if st.anim_in == 0 && dur <= 4 { 1.0 } else { slide } * alpha;
            let y0 = hf * (0.74 - s.pos_y) + dy;
            let y1 = y0 + size * 2.6;
            let x0 = wf * (0.06 + s.pos_x) + dx;
            let tx = x0 + size * 0.6;
            let mut lines = s.text.splitn(2, '\n');
            let (l1, l2) = (lines.next().unwrap_or(""), lines.next().unwrap_or(""));
            let mk = |text, k: f32, cy, bold| Block { text, size: size * k, x: tx, cy, align: 0, bold, tracking: s.tracking };
            let (b1, b2) = (mk(l1, 1.0, y0 + size * 0.85, true), mk(l2, 0.7, y0 + size * 1.95, false));
            // the bar always holds the whole text
            let need = [(&b1, true), (&b2, false)].iter().map(|(b, bold)| widths(&font(&st.font, *bold), b)[0]).fold(0.0, f32::max);
            let x1 = (wf * (0.5 + s.pos_x) + dx).max(tx + need + size * 0.6);
            let bc = s.bg_color;
            let edge = |x: f32, y: f32, x1: f32| ((x + 0.5 - x0).min(x1 - x - 0.5) + 0.5).clamp(0.0, 1.0) * ((y + 0.5 - y0).min(y1 - y - 0.5) + 0.5).clamp(0.0, 1.0);
            let xr = x0 + (x1 - x0) * slide;
            over(&mut img, [bc[0] as f32 / 255.0, bc[1] as f32 / 255.0, bc[2] as f32 / 255.0, bc[3] as f32 / 255.0 * slide], |x, y| edge(x, y, xr));
            over(&mut img, [0.9, 0.35, 0.1, slide], |x, y| edge(x, y, x0 + size * 0.25));
            draw(&mut img, &b1, st, s.color, None, slide, chars);
            if !l2.is_empty() {
                draw(&mut img, &b2, st, s.color, None, slide, chars.saturating_sub(l1.chars().count()));
            }
        }
        TitleKind::Scroll => {
            let f = font(&st.font, s.bold);
            let sf = f.as_scaled(size.max(1.0));
            let total = s.text.split('\n').count().max(1) as f32 * (sf.height() + sf.line_gap()) * st.line_spacing.clamp(0.3, 4.0);
            let p = rel as f32 / dur.max(1) as f32;
            let b = Block { text: &s.text, size, x: ax + s.pos_x * wf, cy: hf + total / 2.0 - p * (hf + total), align: st.align, bold: s.bold, tracking: s.tracking };
            draw(&mut img, &b, st, s.color, bg, alpha, usize::MAX);
        }
    }
    if soft > 0.5 {
        img = blur(&img, soft);
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bbox(i: &Img, f: impl Fn(&[f32; 4]) -> bool) -> (usize, usize) {
        let xs: Vec<usize> = (0..i.w).filter(|x| (0..i.h).any(|y| f(&i.px[y * i.w + x]))).collect();
        (*xs.first().unwrap_or(&0), *xs.last().unwrap_or(&0))
    }
    #[test]
    fn alignment_outline_and_animation() {
        let mut s = TitleSettings { text: "Hallo\nWelt am Abend".into(), size: 0.1, background: false, ..Default::default() };
        s.x.align = 0;
        let a = render_title(TitleKind::Text, &s, 640, 360, 50, 100);
        let (l, r) = bbox(&a, |p| p[3] > 0.5);
        assert!(l > 45 && l < 65 && r < 400, "links: {l}..{r}");
        s.x.align = 2;
        let (_, r2) = bbox(&render_title(TitleKind::Text, &s, 640, 360, 50, 100), |p| p[3] > 0.5);
        assert!(r2 > 570 && r2 < 595, "rechts: {r2}");
        s.x.align = 0;
        s.x.outline = 0.1;
        s.x.outline_color = [255, 0, 0, 255];
        let b = render_title(TitleKind::Text, &s, 640, 360, 50, 100);
        let (lo, _) = bbox(&b, |p| p[3] > 0.5 && p[0] > 0.9 && p[1] < 0.1);
        assert!((l as i64 - lo as i64 - 4).abs() <= 1, "Kontur {lo} statt {}", l - 4);
        s.x.anim_in = 1;
        let first = render_title(TitleKind::Text, &s, 640, 360, 0, 100);
        assert!(first.px.iter().all(|p| p[3] < 0.1));
        s.x.anim_in = 6;
        s.x.outline = 0.0;
        let part = render_title(TitleKind::Text, &s, 640, 360, 4, 100);
        assert!(part.px.iter().filter(|p| p[3] > 0.5).count() < a.px.iter().filter(|p| p[3] > 0.5).count() / 2);
    }
    #[test]
    fn installed_fonts_are_found() {
        if std::path::Path::new("C:\\Windows\\Fonts\\arial.ttf").exists() {
            let f = families();
            assert!(f.iter().any(|x| x == "Arial"), "{} Schriften", f.len());
            let (a, b) = (font("Arial", false), font("Segoe UI", false));
            let k = |f: &FontVec| f.as_scaled(100.0).h_advance(f.glyph_id('W'));
            assert_ne!(k(&a), k(&b));
        }
    }
}
