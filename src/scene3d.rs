//! 3D scenes: bodies, extruded text and imported models with materials, lights, shadows and a
//! camera. Drawn by the processor; every value can have keyframes.
use crate::imgops::{par_rows, Img};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

pub type V3 = [f32; 3];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    Plane,
    Cube,
    Sphere,
    Cylinder,
    Cone,
    Torus,
    Text(String),
    Model(String),
}
impl Shape {
    pub fn name(&self) -> &'static str {
        match self {
            Shape::Plane => "Fläche",
            Shape::Cube => "Würfel",
            Shape::Sphere => "Kugel",
            Shape::Cylinder => "Zylinder",
            Shape::Cone => "Kegel",
            Shape::Torus => "Ring",
            Shape::Text(_) => "3D-Text",
            Shape::Model(_) => "Modell",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightKind {
    #[default]
    Sun,
    Point,
    Spot,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Body {
    pub id: u32,
    pub name: String,
    pub shape: Shape,
    pub on: bool,
    pub pos: V3,
    /// degrees
    pub rot: V3,
    pub size: V3,
    pub color: [u8; 3],
    /// the picture at the node's input lies on the surface
    pub picture: bool,
    pub metal: f32,
    pub rough: f32,
    pub glow: f32,
    pub opacity: f32,
    pub bold: bool,
}
impl Default for Body {
    fn default() -> Self {
        Body { id: 0, name: String::new(), shape: Shape::Cube, on: true, pos: [0.0; 3], rot: [0.0; 3], size: [1.0; 3], color: [205, 205, 210], picture: false, metal: 0.0, rough: 0.45, glow: 0.0, opacity: 1.0, bold: true }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Light {
    pub id: u32,
    pub kind: LightKind,
    pub on: bool,
    pub pos: V3,
    pub power: f32,
    pub color: [u8; 3],
    pub shadow: bool,
    /// opening of a spot light in degrees; it points to the middle of the scene
    pub angle: f32,
}
impl Default for Light {
    fn default() -> Self {
        Light { id: 0, kind: LightKind::Sun, on: true, pos: [3.0, 5.0, 4.0], power: 1.0, color: [255, 250, 240], shadow: true, angle: 40.0 }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera {
    pub pos: V3,
    pub look: V3,
    /// focal length on a 36 x 20.25 mm picture
    pub lens: f32,
    pub roll: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Camera { pos: [0.0, 1.0, 6.0], look: [0.0; 3], lens: 35.0, roll: 0.0 }
    }
}
/// what a keyframe belongs to: 0 = camera, otherwise the number of a body or light
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub of: u32,
    pub p: u8,
    pub frame: i64,
    pub v: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub next: u32,
    pub bodies: Vec<Body>,
    pub lights: Vec<Light>,
    pub cam: Camera,
    /// light from everywhere
    pub ambient: f32,
    pub sky: [u8; 3],
    pub ground: [u8; 3],
    /// show the sky instead of the picture below
    pub backdrop: bool,
    pub keys: Vec<Key>,
}
impl Default for Scene {
    fn default() -> Self {
        Scene {
            next: 3,
            bodies: vec![Body { id: 1, name: "Würfel".into(), rot: [0.0, 30.0, 0.0], ..Default::default() }],
            lights: vec![Light { id: 2, ..Default::default() }],
            cam: Default::default(),
            ambient: 0.5,
            sky: [150, 175, 210],
            ground: [70, 62, 55],
            backdrop: false,
            keys: vec![],
        }
    }
}
impl Scene {
    /// number `p` of the camera (0), a body or a light
    pub fn value(&mut self, of: u32, p: u8) -> Option<&mut f32> {
        let i = p as usize;
        if of == 0 {
            return match p {
                0..=2 => Some(&mut self.cam.pos[i]),
                3..=5 => Some(&mut self.cam.look[i - 3]),
                6 => Some(&mut self.cam.lens),
                7 => Some(&mut self.cam.roll),
                _ => None,
            };
        }
        if let Some(b) = self.bodies.iter_mut().find(|b| b.id == of) {
            return match p {
                0..=2 => Some(&mut b.pos[i]),
                3..=5 => Some(&mut b.rot[i - 3]),
                6..=8 => Some(&mut b.size[i - 6]),
                9 => Some(&mut b.opacity),
                10 => Some(&mut b.glow),
                _ => None,
            };
        }
        let l = self.lights.iter_mut().find(|l| l.id == of)?;
        match p {
            0..=2 => Some(&mut l.pos[i]),
            3 => Some(&mut l.power),
            _ => None,
        }
    }
    /// the scene at a picture of the clip
    pub fn at(&self, frame: f64) -> Scene {
        let mut s = self.clone();
        let mut by: HashMap<(u32, u8), Vec<(f64, f32)>> = HashMap::new();
        for k in &self.keys {
            by.entry((k.of, k.p)).or_default().push((k.frame as f64, k.v));
        }
        for ((of, p), mut k) in by {
            k.sort_by(|a, b| a.0.total_cmp(&b.0));
            if let Some(v) = s.value(of, p) {
                *v = curve(&k, frame);
            }
        }
        s
    }
    pub fn set_key(&mut self, of: u32, p: u8, frame: i64, v: f32) {
        self.keys.retain(|k| !(k.of == of && k.p == p && k.frame == frame));
        self.keys.push(Key { of, p, frame, v });
        self.keys.sort_by_key(|k| (k.of, k.p, k.frame));
    }
}
/// smooth through all points, standing still at both ends, never beyond neighbouring values
fn curve(k: &[(f64, f32)], t: f64) -> f32 {
    let (Some(a), Some(b)) = (k.first(), k.last()) else { return 0.0 };
    if t <= a.0 {
        return a.1;
    }
    if t >= b.0 {
        return b.1;
    }
    let i = k.iter().rposition(|x| x.0 <= t).unwrap_or(0);
    let slope = |i: usize| -> f64 {
        if i == 0 || i + 1 >= k.len() {
            return 0.0;
        }
        let d = |a: usize, b: usize| (k[b].1 - k[a].1) as f64 / (k[b].0 - k[a].0).max(1e-9);
        let (l, r) = (d(i - 1, i), d(i, i + 1));
        if l * r <= 0.0 {
            0.0
        } else {
            2.0 * l * r / (l + r)
        }
    };
    let (p, q) = (k[i], k[i + 1]);
    let h = q.0 - p.0;
    let u = (t - p.0) / h;
    let (u2, u3) = (u * u, u * u * u);
    ((2.0 * u3 - 3.0 * u2 + 1.0) * p.1 as f64 + (u3 - 2.0 * u2 + u) * h * slope(i) + (-2.0 * u3 + 3.0 * u2) * q.1 as f64 + (u3 - u2) * h * slope(i + 1)) as f32
}

// ---------------------------------------------------------------- small vector maths

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-12 {
        mul(a, 1.0 / l)
    } else {
        [0.0, 1.0, 0.0]
    }
}
/// first around X, then Y, then Z
fn rotation(r: V3) -> [V3; 3] {
    let [(sx, cx), (sy, cy), (sz, cz)] = r.map(|a| a.to_radians().sin_cos());
    [[cy * cz, sx * sy * cz - cx * sz, cx * sy * cz + sx * sz], [cy * sz, sx * sy * sz + cx * cz, cx * sy * sz - sx * cz], [-sy, sx * cy, cx * cy]]
}
fn app(m: &[V3; 3], v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}
/// axes right, up, back of something at `from` looking to `to`
fn axes(from: V3, to: V3, roll: f32) -> [V3; 3] {
    let back = norm(sub(from, to));
    let up = if back[1].abs() > 0.999 { [0.0, 0.0, -back[1].signum()] } else { [0.0, 1.0, 0.0] };
    let r = norm(cross(up, back));
    let u = cross(back, r);
    let (s, c) = roll.to_radians().sin_cos();
    [add(mul(r, c), mul(u, s)), add(mul(u, c), mul(r, -s)), back]
}
fn lin(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn lin8(c: [u8; 3]) -> V3 {
    c.map(|v| lin(v as f32 / 255.0))
}
fn unlin(c: f32) -> f32 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

// ---------------------------------------------------------------- bodies

#[derive(Clone, Copy, Default)]
pub struct Vert {
    p: V3,
    n: V3,
    uv: [f32; 2],
}
#[derive(Clone, Default)]
pub struct Mat {
    /// multiplied with the colour of the body
    color: V3,
    tex: Option<Arc<Img>>,
    metal: Option<f32>,
    rough: Option<f32>,
}
#[derive(Default)]
pub struct Mesh {
    pub tris: Vec<([Vert; 3], u16)>,
    pub mats: Vec<Mat>,
}
fn plain() -> Mat {
    Mat { color: [1.0; 3], ..Default::default() }
}
impl Mesh {
    fn quad(&mut self, v: [Vert; 4], m: u16) {
        self.tris.push(([v[0], v[1], v[2]], m));
        self.tris.push(([v[0], v[2], v[3]], m));
    }
    /// surface from a function of two parameters 0..1
    fn sheet(&mut self, a: usize, b: usize, f: impl Fn(f32, f32) -> (V3, V3)) {
        let v = |i: usize, j: usize| {
            let (u, w) = (i as f32 / a as f32, j as f32 / b as f32);
            let (p, n) = f(u, w);
            Vert { p, n, uv: [u, w] }
        };
        for i in 0..a {
            for j in 0..b {
                self.quad([v(i, j), v(i + 1, j), v(i + 1, j + 1), v(i, j + 1)], 0);
            }
        }
    }
    fn disc(&mut self, y: f32, up: f32) {
        let v = |i: usize| {
            let (s, c) = (i as f32 / 64.0 * std::f32::consts::TAU).sin_cos();
            Vert { p: [c, y, s], n: [0.0, up, 0.0], uv: [0.5 + c / 2.0, 0.5 + s / 2.0] }
        };
        for i in 0..64 {
            self.tris.push(([Vert { p: [0.0, y, 0.0], n: [0.0, up, 0.0], uv: [0.5; 2] }, v(i), v(i + 1)], 0));
        }
    }
    /// middle at zero, largest side 2
    fn fit(&mut self) {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in self.tris.iter().flat_map(|t| &t.0) {
            for k in 0..3 {
                lo[k] = lo[k].min(v.p[k]);
                hi[k] = hi[k].max(v.p[k]);
            }
        }
        let s = 2.0 / (0..3).map(|k| hi[k] - lo[k]).fold(1e-9, f32::max);
        let c = mul(add(lo, hi), 0.5);
        for v in self.tris.iter_mut().flat_map(|t| &mut t.0) {
            v.p = mul(sub(v.p, c), s);
        }
    }
}
fn build(s: &Shape, bold: bool) -> Result<Mesh, String> {
    use std::f32::consts::{PI, TAU};
    let mut m = Mesh { tris: vec![], mats: vec![plain()] };
    match s {
        Shape::Plane => {
            let v = |x: f32, y: f32| Vert { p: [x, y, 0.0], n: [0.0, 0.0, 1.0], uv: [(x / (16.0 / 9.0) + 1.0) / 2.0, (1.0 - y) / 2.0] };
            let a = 16.0 / 9.0;
            m.quad([v(-a, -1.0), v(a, -1.0), v(a, 1.0), v(-a, 1.0)], 0);
        }
        Shape::Cube => {
            for (n, r) in [([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]), ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0]), ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0]), ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]), ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0])] {
                let u = cross(n, r);
                let v = |x: f32, y: f32| Vert { p: add(n, add(mul(r, x), mul(u, y))), n, uv: [(x + 1.0) / 2.0, (1.0 - y) / 2.0] };
                m.quad([v(-1.0, -1.0), v(1.0, -1.0), v(1.0, 1.0), v(-1.0, 1.0)], 0);
            }
        }
        Shape::Sphere => m.sheet(64, 32, |u, w| {
            let ((sa, ca), (sb, cb)) = ((u * TAU).sin_cos(), (w * PI).sin_cos());
            let p = [-ca * sb, cb, sa * sb];
            (p, p)
        }),
        Shape::Cylinder => {
            m.sheet(64, 1, |u, w| {
                let (s, c) = (u * TAU).sin_cos();
                ([-c, 1.0 - 2.0 * w, s], [-c, 0.0, s])
            });
            m.disc(1.0, 1.0);
            m.disc(-1.0, -1.0);
        }
        Shape::Cone => {
            m.sheet(64, 1, |u, w| {
                let (s, c) = (u * TAU).sin_cos();
                ([-c * w, 1.0 - 2.0 * w, s * w], norm([-c, 0.5, s]))
            });
            m.disc(-1.0, -1.0);
        }
        Shape::Torus => m.sheet(96, 32, |u, w| {
            let ((sa, ca), (sb, cb)) = ((u * TAU).sin_cos(), (w * TAU).sin_cos());
            let n = [ca * cb, sa * cb, sb];
            (add([ca * 0.72, sa * 0.72, 0.0], mul(n, 0.28)), n)
        }),
        Shape::Text(t) => text(&mut m, t, bold),
        Shape::Model(f) => return load(f),
    }
    Ok(m)
}
/// front and back are the written text as a picture, the sides follow the outlines of the letters
fn text(m: &mut Mesh, t: &str, bold: bool) {
    use ab_glyph::{Font, OutlineCurve, ScaleFont};
    let f = crate::imgops::fonts();
    let font = if bold { &f.bold } else { &f.regular };
    let px = 160.0f32;
    let sf = font.as_scaled(px);
    let lines: Vec<&str> = t.split('\n').collect();
    let width = |l: &str| {
        let mut w = 0.0;
        let mut prev = None;
        for ch in l.chars() {
            let id = sf.glyph_id(ch);
            w += prev.map_or(0.0, |p| sf.kern(p, id)) + sf.h_advance(id);
            prev = Some(id);
        }
        w
    };
    let lh = sf.height() + sf.line_gap();
    let (w, h) = ((lines.iter().map(|l| width(l)).fold(1.0, f32::max) + 40.0).min(8000.0).ceil(), (lh * lines.len() as f32 + 20.0).ceil());
    let mut pic = Img::new(w as usize, h as usize);
    crate::imgops::draw_text(&mut pic, t, px, w / 2.0, h / 2.0, [255; 4], bold, 0.0, None);
    m.mats.push(Mat { tex: Some(Arc::new(pic)), ..plain() });
    // one line is one unit high
    let k = 1.0 / lh;
    let d = 0.12;
    for (z, n) in [(d, 1.0), (-d, -1.0)] {
        let v = |x: f32, y: f32| Vert { p: [(x - 0.5) * w * k, (0.5 - y) * h * k, z], n: [0.0, 0.0, n], uv: [x, y] };
        m.quad([v(0.0, 1.0), v(1.0, 1.0), v(1.0, 0.0), v(0.0, 0.0)], 1);
    }
    let top = h / 2.0 - lh * lines.len() as f32 / 2.0;
    for (li, l) in lines.iter().enumerate() {
        let mut x = w / 2.0 - width(l) / 2.0;
        let base = top + sf.ascent() + li as f32 * lh;
        let mut prev = None;
        for ch in l.chars() {
            let id = sf.glyph_id(ch);
            x += prev.map_or(0.0, |p| sf.kern(p, id));
            let (sx, sy) = (sf.h_scale_factor(), sf.v_scale_factor());
            for c in font.outline(id).map(|o| o.curves).unwrap_or_default() {
                let pts: Vec<[f32; 2]> = match c {
                    OutlineCurve::Line(a, b) => vec![[a.x, a.y], [b.x, b.y]],
                    OutlineCurve::Quad(a, b, c) => (0..=6)
                        .map(|i| {
                            let t = i as f32 / 6.0;
                            let q = |a: f32, b: f32, c: f32| (1.0 - t) * (1.0 - t) * a + 2.0 * t * (1.0 - t) * b + t * t * c;
                            [q(a.x, b.x, c.x), q(a.y, b.y, c.y)]
                        })
                        .collect(),
                    OutlineCurve::Cubic(a, b, c, d) => (0..=8)
                        .map(|i| {
                            let t = i as f32 / 8.0;
                            let s = 1.0 - t;
                            let q = |a: f32, b: f32, c: f32, d: f32| s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d;
                            [q(a.x, b.x, c.x, d.x), q(a.y, b.y, c.y, d.y)]
                        })
                        .collect(),
                };
                let at = |p: [f32; 2]| [(x + p[0] * sx - w / 2.0) * k, (h / 2.0 - base + p[1] * sy) * k];
                for s in pts.windows(2) {
                    let (a, b) = (at(s[0]), at(s[1]));
                    let n = norm([b[1] - a[1], a[0] - b[0], 0.0]);
                    let v = |p: [f32; 2], z: f32| Vert { p: [p[0], p[1], z], n, uv: [0.5; 2] };
                    m.quad([v(a, -d), v(b, -d), v(b, d), v(a, d)], 0);
                }
            }
            x += sf.h_advance(id);
            prev = Some(id);
        }
    }
}

// ---------------------------------------------------------------- models

fn picture(b: &[u8]) -> Option<Arc<Img>> {
    let i = image::load_from_memory(b).ok()?;
    let i = if i.width().max(i.height()) > 2048 { i.thumbnail(2048, 2048) } else { i }.to_rgba8();
    let mut o = Img::new(i.width() as usize, i.height() as usize);
    for (a, b) in o.px.iter_mut().zip(i.pixels()) {
        *a = b.0.map(|v| v as f32 / 255.0);
    }
    Some(Arc::new(o))
}
fn flat(v: &mut [Vert; 3]) {
    if v.iter().any(|v| dot(v.n, v.n) < 1e-9) {
        let n = norm(cross(sub(v[1].p, v[0].p), sub(v[2].p, v[0].p)));
        v.iter_mut().for_each(|v| v.n = n);
    }
}
pub fn load(path: &str) -> Result<Mesh, String> {
    let b = std::fs::read(path).map_err(|_| "Modelldatei nicht gefunden".to_string())?;
    let dir = Path::new(path).parent().unwrap_or(Path::new("."));
    let ext = crate::media::ext_of(path);
    let mut m = match ext.as_str() {
        "obj" => obj(&String::from_utf8_lossy(&b), dir),
        "stl" => stl(&b),
        "glb" | "gltf" => gltf(&b, dir)?,
        _ => return Err("nur OBJ, STL, GLB und glTF".into()),
    };
    if m.tris.is_empty() {
        return Err("Die Datei enthält keine Flächen".into());
    }
    if m.tris.len() > 3_000_000 {
        return Err("Das Modell hat mehr als 3 Millionen Flächen".into());
    }
    m.tris.iter_mut().for_each(|t| flat(&mut t.0));
    m.fit();
    Ok(m)
}
fn obj(t: &str, dir: &Path) -> Mesh {
    let mut m = Mesh { tris: vec![], mats: vec![plain()] };
    let mut names: HashMap<String, u16> = HashMap::new();
    let (mut p, mut n, mut uv): (Vec<V3>, Vec<V3>, Vec<[f32; 2]>) = (vec![], vec![], vec![]);
    let mut cur = 0;
    for l in t.lines() {
        let mut w = l.split_whitespace();
        let key = w.next().unwrap_or("");
        let nums = |w: std::str::SplitWhitespace| -> V3 {
            let v: Vec<f32> = w.map(|x| x.parse().unwrap_or(0.0)).collect();
            [0, 1, 2].map(|i| v.get(i).copied().unwrap_or(0.0))
        };
        match key {
            "v" => p.push(nums(w)),
            "vn" => n.push(nums(w)),
            "vt" => {
                let v = nums(w);
                uv.push([v[0], 1.0 - v[1]]);
            }
            "mtllib" => {
                let t = std::fs::read_to_string(dir.join(l[6..].trim())).unwrap_or_default();
                for l in t.lines() {
                    let l = l.trim();
                    let (k, r) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
                    match k {
                        "newmtl" => {
                            names.insert(r.trim().into(), m.mats.len() as u16);
                            m.mats.push(plain());
                        }
                        "Kd" if m.mats.len() > 1 => m.mats.last_mut().unwrap().color = nums(r.split_whitespace()),
                        "map_Kd" if m.mats.len() > 1 => {
                            let f = r.trim();
                            let x = m.mats.last_mut().unwrap();
                            x.tex = std::fs::read(dir.join(f)).ok().and_then(|b| picture(&b));
                            if x.tex.is_some() && x.color == [0.0; 3] {
                                x.color = [1.0; 3];
                            }
                        }
                        _ => {}
                    }
                }
            }
            "usemtl" => cur = names.get(l[6..].trim()).copied().unwrap_or(0),
            "f" => {
                let v: Vec<Vert> = w
                    .filter_map(|c| {
                        let mut i = c.split('/').map(|x| x.parse::<i64>().unwrap_or(0));
                        let at = |i: i64, n: usize| if i < 0 { (n as i64 + i) as usize } else { (i - 1).max(0) as usize };
                        let pi = i.next()?;
                        let (ti, ni) = (i.next().unwrap_or(0), i.next().unwrap_or(0));
                        Some(Vert { p: *p.get(at(pi, p.len()))?, uv: if ti != 0 { uv.get(at(ti, uv.len())).copied().unwrap_or_default() } else { [0.0; 2] }, n: if ni != 0 { n.get(at(ni, n.len())).copied().unwrap_or_default() } else { [0.0; 3] } })
                    })
                    .collect();
                for i in 1..v.len().saturating_sub(1) {
                    m.tris.push(([v[0], v[i], v[i + 1]], cur));
                }
            }
            _ => {}
        }
    }
    m
}
fn stl(b: &[u8]) -> Mesh {
    let mut m = Mesh { tris: vec![], mats: vec![plain()] };
    let f = |o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let n = if b.len() >= 84 { u32::from_le_bytes([b[80], b[81], b[82], b[83]]) as usize } else { 0 };
    // Z is up in STL files
    let v = |p: V3| Vert { p: [p[0], p[2], -p[1]], ..Default::default() };
    if n > 0 && b.len() >= 84 + n * 50 {
        for i in 0..n {
            let o = 84 + i * 50 + 12;
            m.tris.push(([0, 1, 2].map(|k| v([f(o + k * 12), f(o + k * 12 + 4), f(o + k * 12 + 8)])), 0));
        }
    } else {
        let t = String::from_utf8_lossy(b);
        let p: Vec<V3> = t.lines().filter_map(|l| l.trim().strip_prefix("vertex")).map(|l| { let q: Vec<f32> = l.split_whitespace().map(|x| x.parse().unwrap_or(0.0)).collect(); [0, 1, 2].map(|i| q.get(i).copied().unwrap_or(0.0)) }).collect();
        for c in p.chunks_exact(3) {
            m.tris.push(([v(c[0]), v(c[1]), v(c[2])], 0));
        }
    }
    m
}
fn gltf(b: &[u8], dir: &Path) -> Result<Mesh, String> {
    let bad = || "Die glTF-Datei ist beschädigt".to_string();
    let (js, mut bin): (serde_json::Value, Option<Vec<u8>>) = if b.starts_with(b"glTF") {
        let len = |o: usize| b.get(o..o + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize);
        let n = len(12).ok_or_else(bad)?;
        let j = serde_json::from_slice(b.get(20..20 + n).ok_or_else(bad)?).map_err(|_| bad())?;
        let o = 20 + n;
        (j, len(o).and_then(|l| b.get(o + 8..o + 8 + l)).map(|x| x.to_vec()))
    } else {
        (serde_json::from_slice(b).map_err(|_| bad())?, None)
    };
    if let Some(e) = js["extensionsRequired"].as_array().and_then(|a| a.iter().filter_map(|x| x.as_str()).find(|x| x.contains("draco") || x.contains("meshopt") || x.contains("basisu"))) {
        return Err(format!("Das Modell ist gepackt ({e}). Bitte ohne Komprimierung speichern."));
    }
    let uri = |u: &str| -> Option<Vec<u8>> {
        match u.split_once(";base64,") {
            Some((_, d)) => Some(crate::tie::unbase64(d)),
            None => std::fs::read(dir.join(u.replace("%20", " "))).ok(),
        }
    };
    let arr = |v: &serde_json::Value| v.as_array().cloned().unwrap_or_default();
    let bufs: Vec<Vec<u8>> = arr(&js["buffers"]).iter().map(|x| x["uri"].as_str().and_then(uri).or_else(|| bin.take()).unwrap_or_default()).collect();
    let views = arr(&js["bufferViews"]);
    let accs = arr(&js["accessors"]);
    let us = |v: &serde_json::Value| v.as_u64().unwrap_or(0) as usize;
    let read = |i: &serde_json::Value| -> Option<(usize, Vec<f32>)> {
        let a = accs.get(i.as_u64()? as usize)?;
        let v = views.get(us(&a["bufferView"]))?;
        let buf = bufs.get(us(&v["buffer"]))?;
        let c = match a["type"].as_str()? {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            _ => 4,
        };
        let (ct, normed) = (us(&a["componentType"]), a["normalized"] == true);
        let s = match ct {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            _ => 4,
        };
        let stride = v["byteStride"].as_u64().map_or(c * s, |x| x as usize);
        let base = us(&v["byteOffset"]) + us(&a["byteOffset"]);
        let n = us(&a["count"]);
        let mut o = Vec::with_capacity((n * c).min(buf.len()));
        for i in 0..n {
            for k in 0..c {
                let at = base + i * stride + k * s;
                let x = buf.get(at..at + s)?;
                o.push(match ct {
                    5126 => f32::from_le_bytes([x[0], x[1], x[2], x[3]]),
                    5125 => u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as f32,
                    5123 => u16::from_le_bytes([x[0], x[1]]) as f32 / if normed { 65535.0 } else { 1.0 },
                    5122 => i16::from_le_bytes([x[0], x[1]]) as f32 / if normed { 32767.0 } else { 1.0 },
                    5121 => x[0] as f32 / if normed { 255.0 } else { 1.0 },
                    _ => x[0] as i8 as f32 / if normed { 127.0 } else { 1.0 },
                });
            }
        }
        Some((c, o))
    };
    let images: Vec<Option<Arc<Img>>> = arr(&js["images"])
        .iter()
        .map(|i| match i["uri"].as_str() {
            Some(u) => uri(u).and_then(|b| picture(&b)),
            None => {
                let v = views.get(us(&i["bufferView"]))?;
                let o = us(&v["byteOffset"]);
                picture(bufs.get(us(&v["buffer"]))?.get(o..o + us(&v["byteLength"]))?)
            }
        })
        .collect();
    let texs = arr(&js["textures"]);
    let mut m = Mesh { tris: vec![], mats: vec![plain()] };
    for x in arr(&js["materials"]) {
        let p = &x["pbrMetallicRoughness"];
        let f = arr(&p["baseColorFactor"]);
        let c = [0, 1, 2].map(|i| f.get(i).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32);
        let tex = p["baseColorTexture"]["index"].as_u64().and_then(|t| texs.get(t as usize)).and_then(|t| images.get(us(&t["source"])).cloned().flatten());
        m.mats.push(Mat { color: c, tex, metal: Some(p["metallicFactor"].as_f64().unwrap_or(1.0) as f32 * if p["metallicRoughnessTexture"].is_object() { 0.3 } else { 1.0 }), rough: Some(p["roughnessFactor"].as_f64().unwrap_or(1.0) as f32) });
    }
    let nodes = arr(&js["nodes"]);
    let meshes = arr(&js["meshes"]);
    type M4 = [[f32; 4]; 4];
    let id: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let mm = |a: &M4, b: &M4| -> M4 { [0, 1, 2, 3].map(|i| [0, 1, 2, 3].map(|j| (0..4).map(|k| a[i][k] * b[k][j]).sum())) };
    let local = |n: &serde_json::Value| -> M4 {
        let fs = |k: &str, d: &[f32]| -> Vec<f32> { n[k].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect()).unwrap_or_else(|| d.to_vec()) };
        let mt = fs("matrix", &[]);
        if mt.len() == 16 {
            return [0, 1, 2, 3].map(|i| [0, 1, 2, 3].map(|j| mt[j * 4 + i]));
        }
        let (t, r, s) = (fs("translation", &[0.0; 3]), fs("rotation", &[0.0, 0.0, 0.0, 1.0]), fs("scale", &[1.0; 3]));
        if t.len() < 3 || r.len() < 4 || s.len() < 3 {
            return id;
        }
        let (x, y, z, w) = (r[0], r[1], r[2], r[3]);
        let q = [[1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)], [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)], [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)]];
        [[q[0][0] * s[0], q[0][1] * s[1], q[0][2] * s[2], t[0]], [q[1][0] * s[0], q[1][1] * s[1], q[1][2] * s[2], t[1]], [q[2][0] * s[0], q[2][1] * s[1], q[2][2] * s[2], t[2]], [0.0, 0.0, 0.0, 1.0]]
    };
    let roots = arr(&js["scenes"][us(&js["scene"])]["nodes"]);
    let mut todo: Vec<(usize, M4, u8)> = if roots.is_empty() { (0..nodes.len()).map(|i| (i, id, 0)).collect() } else { roots.iter().map(|r| (us(r), id, 0)).collect() };
    while let Some((i, par, depth)) = todo.pop() {
        let Some(n) = nodes.get(i) else { continue };
        let w = mm(&par, &local(n));
        if depth < 60 {
            todo.extend(arr(&n["children"]).iter().map(|c| (us(c), w, depth + 1)));
        }
        let Some(me) = n["mesh"].as_u64().and_then(|x| meshes.get(x as usize)) else { continue };
        let lin = [[w[0][0], w[0][1], w[0][2]], [w[1][0], w[1][1], w[1][2]], [w[2][0], w[2][1], w[2][2]]];
        let nm = normal_matrix(&lin);
        for pr in arr(&me["primitives"]) {
            if pr["mode"].as_u64().unwrap_or(4) != 4 {
                continue;
            }
            let at = &pr["attributes"];
            let Some((3, p)) = read(&at["POSITION"]) else { continue };
            let nn = read(&at["NORMAL"]).map(|x| x.1).unwrap_or_default();
            let uv = read(&at["TEXCOORD_0"]).map(|x| x.1).unwrap_or_default();
            let idx: Vec<usize> = read(&pr["indices"]).map(|x| x.1.iter().map(|v| *v as usize).collect()).unwrap_or_else(|| (0..p.len() / 3).collect());
            let mat = pr["material"].as_u64().map_or(0, |x| x as u16 + 1).min(m.mats.len() as u16 - 1);
            let v = |i: usize| -> Option<Vert> {
                let q = p.get(i * 3..i * 3 + 3)?;
                let n = nn.get(i * 3..i * 3 + 3).map_or([0.0; 3], |n| norm(app(&nm, [n[0], n[1], n[2]])));
                Some(Vert { p: add(app(&lin, [q[0], q[1], q[2]]), [w[0][3], w[1][3], w[2][3]]), n, uv: uv.get(i * 2..i * 2 + 2).map_or([0.0; 2], |t| [t[0], t[1]]) })
            };
            for t in idx.chunks_exact(3) {
                if let (Some(a), Some(b), Some(c)) = (v(t[0]), v(t[1]), v(t[2])) {
                    m.tris.push(([a, b, c], mat));
                }
            }
        }
    }
    Ok(m)
}
fn normal_matrix(m: &[V3; 3]) -> [V3; 3] {
    // cofactors: right for uneven sizes too
    [cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1])]
}

type Cached = Result<Arc<Mesh>, String>;
pub fn mesh(b: &Body) -> Cached {
    static C: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
    let key = match &b.shape {
        Shape::Model(f) => format!("m{f}|{:?}", std::fs::metadata(f).and_then(|m| m.modified()).ok()),
        s => format!("{s:?}{}", b.bold),
    };
    let c = C.get_or_init(Default::default);
    if let Some(m) = c.lock().unwrap().get(&key) {
        return m.clone();
    }
    let m = build(&b.shape, b.bold).map(Arc::new);
    let mut l = c.lock().unwrap();
    if l.len() > 60 {
        l.clear();
    }
    l.insert(key, m.clone());
    m
}

// ---------------------------------------------------------------- drawing

struct Tri {
    v: [Vert; 3],
    body: u16,
    mat: u16,
    /// edge functions: value at (x, y) = a x + b y + c, one per corner (divided by the depth)
    e: [[f32; 3]; 3],
    /// area on the picture that can be covered
    x: (f32, f32),
    y: (f32, f32),
}
/// how the world lands on a picture
struct View {
    from: V3,
    ax: [V3; 3],
    /// focal length in pixels; 0 = parallel, then `half` pixels per unit
    f: f32,
    per: f32,
    c: [f32; 2],
}
impl View {
    /// x, y (times depth) and depth
    fn to(&self, p: V3) -> [f64; 3] {
        let d = sub(p, self.from);
        let (x, y, z) = (dot(self.ax[0], d) as f64, dot(self.ax[1], d) as f64, -dot(self.ax[2], d) as f64);
        if self.f > 0.0 {
            [x * self.f as f64 + self.c[0] as f64 * z, -y * self.f as f64 + self.c[1] as f64 * z, z]
        } else {
            [x * self.per as f64 + self.c[0] as f64, -y * self.per as f64 + self.c[1] as f64, 1.0]
        }
    }
    fn setup(&self, v: &[Vert; 3], body: u16, mat: u16, w: f32, h: f32) -> Option<Tri> {
        let m = v.map(|v| self.to(v.p));
        if m.iter().all(|p| p[2] < 0.02) {
            return None;
        }
        // homogeneous rasterising: needs no cutting at the camera
        let cr = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let (e0, e1, e2) = (cr(m[1], m[2]), cr(m[2], m[0]), cr(m[0], m[1]));
        let det = m[0][0] * e0[0] + m[0][1] * e0[1] + m[0][2] * e0[2];
        if det.abs() < 1e-9 {
            return None;
        }
        let e = [e0, e1, e2].map(|e| e.map(|x| (x / det) as f32));
        let (mut x, mut y) = ((0.0, w), (0.0, h));
        if m.iter().all(|p| p[2] > 0.02) {
            let px = m.map(|p| (p[0] / p[2]) as f32);
            let py = m.map(|p| (p[1] / p[2]) as f32);
            let mm = |a: [f32; 3]| (a.iter().copied().fold(f32::MAX, f32::min), a.iter().copied().fold(f32::MIN, f32::max));
            let (bx, by) = (mm(px), mm(py));
            x = (bx.0.max(0.0), bx.1.min(w));
            y = (by.0.max(0.0), by.1.min(h));
            if x.0 >= x.1 || y.0 >= y.1 {
                return None;
            }
        }
        Some(Tri { v: *v, body, mat, e, x, y })
    }
}
impl Tri {
    #[inline]
    fn at(&self, x: f32, y: f32) -> [f32; 3] {
        self.e.map(|e| e[0] * x + e[1] * y + e[2])
    }
}
#[inline]
fn blend<const N: usize>(v: [[f32; N]; 3], b: [f32; 3]) -> [f32; N] {
    let mut o = [0.0; N];
    for k in 0..N {
        o[k] = v[0][k] * b[0] + v[1][k] * b[1] + v[2][k] * b[2];
    }
    o
}
fn texel(t: &Img, uv: [f32; 2]) -> [f32; 4] {
    let (x, y) = ((uv[0] - uv[0].floor()) * t.w as f32 - 0.5, (uv[1] - uv[1].floor()) * t.h as f32 - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let g = |x: f32, y: f32| t.px[(y.max(0.0) as usize).min(t.h - 1) * t.w + (x.max(0.0) as usize).min(t.w - 1)];
    let (a, b, c, d) = (g(x0, y0), g(x0 + 1.0, y0), g(x0, y0 + 1.0), g(x0 + 1.0, y0 + 1.0));
    [0, 1, 2, 3].map(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy)
}
struct Part<'a> {
    b: &'a Body,
    mesh: Arc<Mesh>,
}
fn holes<'a>(p: &'a Part, mat: u16, pic: Option<&'a Img>) -> Option<&'a Img> {
    match &p.mesh.mats[mat as usize].tex {
        Some(t) => Some(t),
        None if p.b.picture => pic,
        _ => None,
    }
}
/// nearest triangle for every sample. `n` samples per side and pixel.
fn raster(tris: &[Tri], parts: &[Part], pic: Option<&Img>, w: usize, h: usize, n: usize) -> Vec<(f32, u32)> {
    let sw = w * n;
    let mut buf = vec![(0f32, u32::MAX); sw * h * n];
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    // narrow strips: busy parts of the picture are shared by all threads
    let strip = 8 * n;
    let next = Mutex::new(buf.chunks_mut(strip * sw).enumerate());
    let bands: Vec<Vec<u32>> = {
        let mut b = vec![vec![]; (h * n).div_ceil(strip)];
        for (i, t) in tris.iter().enumerate() {
            let last = b.len() - 1;
            for s in &mut b[(t.y.0 * n as f32) as usize / strip..=((t.y.1 * n as f32) as usize / strip).min(last)] {
                s.push(i as u32);
            }
        }
        b
    };
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let Some((si, rows)) = next.lock().unwrap().next() else { return };
                for &ti in &bands[si] {
                    let t = &tris[ti as usize];
                    let tex = holes(&parts[t.body as usize], t.mat, pic);
                    let (x0, x1) = ((t.x.0 * n as f32) as usize, ((t.x.1 * n as f32).ceil() as usize).min(sw));
                    for (ry, row) in rows.chunks_mut(sw).enumerate() {
                        let y = ((si * strip + ry) as f32 + 0.5) / n as f32;
                        if y < t.y.0 - 1.0 || y > t.y.1 + 1.0 {
                            continue;
                        }
                        for (x, o) in row.iter_mut().enumerate().take(x1).skip(x0) {
                            let e = t.at((x as f32 + 0.5) / n as f32, y);
                            if e[0] < 0.0 || e[1] < 0.0 || e[2] < 0.0 {
                                continue;
                            }
                            let near = e[0] + e[1] + e[2];
                            // closer than 2 cm to the camera: cut
                            if near <= o.0 || near > 50.0 {
                                continue;
                            }
                            if let Some(i) = tex {
                                let uv = blend(t.v.map(|v| v.uv), e.map(|v| v / near));
                                if texel(i, uv)[3] < 0.5 {
                                    continue;
                                }
                            }
                            *o = (near, ti);
                        }
                    }
                }
            });
        }
    });
    buf
}
struct Shadow {
    view: View,
    n: usize,
    d: Vec<f32>,
    /// size of one cell at distance 1 (or everywhere for the sun)
    cell: f32,
}
impl Shadow {
    fn new(l: &Light, tris: &[(usize, [Vert; 3], u16)], parts: &[Part], pic: Option<&Img>, mid: V3, r: f32) -> Shadow {
        let n = 1536;
        let c = [n as f32 / 2.0; 2];
        let view = if l.kind == LightKind::Sun {
            let dir = norm(l.pos);
            View { from: add(mid, mul(dir, r * 2.0 + 0.1)), ax: axes(add(mid, dir), mid, 0.0), f: 0.0, per: n as f32 / (2.0 * r), c }
        } else {
            View { from: l.pos, ax: axes(l.pos, mid, 0.0), f: n as f32 / 2.0 / (l.angle.clamp(5.0, 150.0) / 2.0 + 1.0).to_radians().tan(), per: 0.0, c }
        };
        let t: Vec<Tri> = tris.iter().filter_map(|(b, v, m)| view.setup(v, *b as u16, *m, n as f32, n as f32)).collect();
        let cell = if view.f > 0.0 { 1.0 / view.f } else { 1.0 / view.per };
        let d = if view.f > 0.0 {
            raster(&t, parts, pic, n, n, 1).iter().map(|x| if x.1 == u32::MAX { f32::MAX } else { 1.0 / x.0 }).collect()
        } else {
            // parallel light: the depth has to be interpolated
            let mut d = vec![f32::MAX; n * n];
            let z = |p: V3| -dot(view.ax[2], sub(p, view.from));
            let next = std::sync::atomic::AtomicUsize::new(0);
            let rows = Mutex::new(&mut d);
            let k = std::thread::available_parallelism().map_or(4, |n| n.get());
            std::thread::scope(|s| {
                for _ in 0..k {
                    s.spawn(|| loop {
                        let b = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let (y0, y1) = (b * 64, ((b + 1) * 64).min(n));
                        if y0 >= n {
                            return;
                        }
                        let mut mine = vec![f32::MAX; (y1 - y0) * n];
                        for t in t.iter().filter(|t| t.y.1 >= y0 as f32 && t.y.0 <= y1 as f32) {
                            let tex = holes(&parts[t.body as usize], t.mat, pic);
                            let zs = t.v.map(|v| z(v.p));
                            for y in (t.y.0 as usize).max(y0)..(t.y.1.ceil() as usize).min(y1) {
                                for x in t.x.0 as usize..(t.x.1.ceil() as usize).min(n) {
                                    let e = t.at(x as f32 + 0.5, y as f32 + 0.5);
                                    if e.iter().any(|v| *v < 0.0) {
                                        continue;
                                    }
                                    if tex.is_some_and(|i| texel(i, blend(t.v.map(|v| v.uv), e))[3] < 0.5) {
                                        continue;
                                    }
                                    let o = &mut mine[(y - y0) * n + x];
                                    *o = o.min(zs[0] * e[0] + zs[1] * e[1] + zs[2] * e[2]);
                                }
                            }
                        }
                        rows.lock().unwrap()[y0 * n..y1 * n].copy_from_slice(&mine);
                    });
                }
            });
            d
        };
        Shadow { view, n, d, cell }
    }
    /// part of the light that arrives
    fn at(&self, p: V3, nrm: V3, l: V3) -> f32 {
        let slope = (1.0 - dot(nrm, l).max(0.0)).sqrt();
        let z0 = -dot(self.view.ax[2], sub(p, self.view.from));
        let cell = if self.view.f > 0.0 { self.cell * z0.max(0.1) } else { self.cell };
        let q = add(p, mul(nrm, cell * (1.5 + 2.5 * slope)));
        let t = self.view.to(q);
        if t[2] < 0.02 {
            return 1.0;
        }
        let (x, y) = ((t[0] / t[2]) as f32 - 0.5, (t[1] / t[2]) as f32 - 0.5);
        let z = -dot(self.view.ax[2], sub(q, self.view.from)) - cell;
        let mut s = 0.0;
        let (fx, fy) = (x - x.floor(), y - y.floor());
        for j in -1..=2i32 {
            for i in -1..=2i32 {
                let (u, v) = (x.floor() as i32 + i, y.floor() as i32 + j);
                let lit = u < 0 || v < 0 || u >= self.n as i32 || v >= self.n as i32 || self.d[v as usize * self.n + u as usize] >= z;
                let k = |i: i32, f: f32| match i {
                    -1 => 1.0 - f,
                    2 => f,
                    _ => 1.0,
                };
                s += lit as u8 as f32 * k(i, fx) * k(j, fy);
            }
        }
        s / 9.0
    }
}

/// draws the scene over a transparent picture. `quality`: samples per side of a pixel.
/// Returns also what could not be shown.
pub fn render(s: &Scene, w: usize, h: usize, pic: Option<&Img>, quality: usize) -> (Img, Vec<String>) {
    let mut bad = vec![];
    let mut parts = vec![];
    for b in s.bodies.iter().filter(|b| b.on && b.opacity > 0.0) {
        match mesh(b) {
            Ok(m) => parts.push(Part { b, mesh: m }),
            Err(e) => bad.push(format!("{}: {e}", if b.name.is_empty() { b.shape.name() } else { &b.name })),
        }
    }
    let pic_lin = pic;
    // everything in the world
    let mut world: Vec<(usize, [Vert; 3], u16)> = vec![];
    for (i, p) in parts.iter().enumerate() {
        let r = rotation(p.b.rot);
        let sz = p.b.size;
        let m = [0, 1, 2].map(|k| [r[k][0] * sz[0], r[k][1] * sz[1], r[k][2] * sz[2]]);
        let nm = normal_matrix(&m);
        let flip = if sz[0] * sz[1] * sz[2] < 0.0 { -1.0 } else { 1.0 };
        world.extend(p.mesh.tris.iter().map(|(v, mt)| (i, v.map(|v| Vert { p: add(app(&m, v.p), p.b.pos), n: norm(mul(app(&nm, v.n), flip)), uv: v.uv }), *mt)));
    }
    let solid = |i: usize| parts[i].b.opacity >= 0.999;
    let casting: Vec<_> = world.iter().filter(|t| parts[t.0].b.opacity > 0.4).cloned().collect();
    // sphere around what throws shadows
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in casting.iter().flat_map(|t| &t.1) {
        for k in 0..3 {
            lo[k] = lo[k].min(v.p[k]);
            hi[k] = hi[k].max(v.p[k]);
        }
    }
    let (mid, rad) = if casting.is_empty() { ([0.0; 3], 1.0) } else { (mul(add(lo, hi), 0.5), (dot(sub(hi, lo), sub(hi, lo)).sqrt() / 2.0).clamp(0.01, 200.0)) };
    let lights: Vec<(&Light, V3, Option<Shadow>)> = s.lights.iter().filter(|l| l.on && l.power > 0.0).map(|l| (l, mul(lin8(l.color), l.power), (l.shadow && l.kind != LightKind::Point && !casting.is_empty()).then(|| Shadow::new(l, &casting, &parts, pic, mid, rad)))).collect();

    let cam = &s.cam;
    let view = View { from: cam.pos, ax: axes(cam.pos, cam.look, cam.roll), f: cam.lens.clamp(5.0, 800.0) / 36.0 * w as f32, per: 0.0, c: [w as f32 / 2.0, h as f32 / 2.0] };
    let (sky, ground) = (lin8(s.sky), lin8(s.ground));
    let env = |d: V3, rough: f32| -> V3 {
        // sky above, ground below; the rougher, the softer the horizon
        let k = crate::imgops::smoothstep(-0.05 - rough, 0.05 + rough, d[1]);
        add(mul(ground, 1.0 - k), mul(sky, k))
    };
    let shade = |t: &Tri, x: f32, y: f32| -> [f32; 4] {
        // samples at the rim may lie just outside: keep inside the triangle
        let e = t.at(x, y).map(|v| v.max(0.0));
        let sum = (e[0] + e[1] + e[2]).max(1e-12);
        let b = e.map(|v| v / sum);
        let p = blend(t.v.map(|v| v.p), b);
        let v = norm(sub(view.from, p));
        let mut n = norm(blend(t.v.map(|v| v.n), b));
        let g = cross(sub(t.v[1].p, t.v[0].p), sub(t.v[2].p, t.v[0].p));
        // both sides of a surface can be seen
        let side = if dot(g, v) < 0.0 { mul(g, -1.0) } else { g };
        if dot(n, side) < 0.0 {
            n = mul(n, -1.0);
        }
        let part = &parts[t.body as usize];
        let (bd, mt) = (part.b, &part.mesh.mats[t.mat as usize]);
        let mut col = lin8(bd.color);
        for k in 0..3 {
            col[k] *= mt.color[k];
        }
        let mut a = bd.opacity.clamp(0.0, 1.0);
        let uv = blend(t.v.map(|v| v.uv), b);
        if let Some(i) = &mt.tex {
            let c = texel(i, uv);
            for k in 0..3 {
                col[k] *= lin(c[k]);
            }
        } else if let (true, Some(i)) = (bd.picture, pic_lin) {
            let c = texel(i, uv);
            col = [lin(c[0].max(0.0)), lin(c[1].max(0.0)), lin(c[2].max(0.0))];
            a *= c[3];
        }
        let metal = mt.metal.unwrap_or(0.0).max(bd.metal).clamp(0.0, 1.0);
        let rough = (if mt.rough.is_some() { mt.rough.unwrap_or(1.0) * (bd.rough / 0.45) } else { bd.rough }).clamp(0.04, 1.0);
        let f0 = col.map(|c| 0.04 * (1.0 - metal) + c * metal);
        let diff = col.map(|c| c * (1.0 - metal));
        let nv = dot(n, v).max(1e-3);
        let mut o = [0.0; 3];
        for (l, lc, sh) in &lights {
            let (ld, mut k) = match l.kind {
                LightKind::Sun => (norm(l.pos), 1.0),
                _ => {
                    let d = sub(l.pos, p);
                    let r2 = dot(d, d).max(0.01);
                    (norm(d), 25.0 / r2)
                }
            };
            if l.kind == LightKind::Spot {
                let c = dot(ld, norm(sub(l.pos, mid)));
                let half = (l.angle.clamp(5.0, 150.0) / 2.0).to_radians();
                k *= crate::imgops::smoothstep(half.cos(), (half * 0.8).cos(), c);
            }
            let nl = dot(n, ld);
            if nl <= 0.0 || k <= 0.0 {
                continue;
            }
            if let Some(s) = sh {
                k *= s.at(p, n, ld);
            }
            let hv = norm(add(ld, v));
            let (nh, vh) = (dot(n, hv).max(0.0), dot(v, hv).max(0.0));
            let a2 = rough.powi(4);
            let den = nh * nh * (a2 - 1.0) + 1.0;
            let d = a2 / (std::f32::consts::PI * den * den);
            let kg = (rough + 1.0) * (rough + 1.0) / 8.0;
            let vis = 0.25 / ((nv * (1.0 - kg) + kg) * (nl * (1.0 - kg) + kg));
            let fr = (1.0 - vh).powi(5);
            for c in 0..3 {
                let f = f0[c] + (1.0 - f0[c]) * fr;
                // power 1 = a white surface facing the light becomes white
                o[c] += (diff[c] * (1.0 - f) + (d * vis * f * std::f32::consts::PI).min(8.0)) * nl * k * lc[c];
            }
        }
        let refl = sub(mul(n, 2.0 * dot(n, v)), v);
        let (amb, spec) = (env(n, 1.0), env(refl, rough));
        let fr = (1.0 - nv).powi(5) * (1.0 - rough);
        for c in 0..3 {
            o[c] += s.ambient * (diff[c] * amb[c] + (f0[c] + (1.0 - f0[c]) * fr) * spec[c]) + col[c] * bd.glow;
        }
        [o[0], o[1], o[2], a]
    };

    let mut out = Img::new(w, h);
    if s.backdrop {
        par_rows(&mut out, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let (dx, dy) = (x as f32 + 0.5 - view.c[0], view.c[1] - y as f32 - 0.5);
                let d = norm(add(add(mul(view.ax[0], dx), mul(view.ax[1], dy)), mul(view.ax[2], -view.f)));
                let c = env(d, 0.5);
                *p = [c[0], c[1], c[2], 1.0];
            }
        });
    }
    let n = quality.clamp(1, 4);
    // first everything solid, then see-through bodies from far to near
    let mut order: Vec<Option<usize>> = vec![None];
    let mut glass: Vec<usize> = (0..parts.len()).filter(|i| !solid(*i)).collect();
    let far = |i: &usize| dot(sub(parts[*i].b.pos, view.from), sub(parts[*i].b.pos, view.from));
    glass.sort_by(|a, b| far(b).total_cmp(&far(a)));
    order.extend(glass.into_iter().map(Some));
    let mut depth: Vec<(f32, u32)> = vec![];
    for pass in order {
        let tris: Vec<Tri> = world.iter().filter(|t| pass.map_or(solid(t.0), |i| t.0 == i)).filter_map(|(b, v, m)| view.setup(v, *b as u16, *m, w as f32, h as f32)).collect();
        if tris.is_empty() && pass.is_some() {
            continue;
        }
        let buf = raster(&tris, &parts, pic, w, h, n);
        let front = &depth;
        par_rows(&mut out, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let mut seen: [(u32, u32); 16] = [(u32::MAX, 0); 16];
                let mut kinds = 0;
                for j in 0..n {
                    for i in 0..n {
                        let at = (y * n + j) * w * n + x * n + i;
                        let (z, t) = buf[at];
                        if t == u32::MAX || (!front.is_empty() && front[at].0 > z) {
                            continue;
                        }
                        match seen[..kinds].iter_mut().find(|s| s.0 == t) {
                            Some(s) => s.1 += 1,
                            None => {
                                seen[kinds] = (t, 1);
                                kinds += 1;
                            }
                        }
                    }
                }
                if kinds == 0 {
                    continue;
                }
                let (mut c, mut a) = ([0.0; 3], 0.0);
                for (t, k) in &seen[..kinds] {
                    let q = shade(&tris[*t as usize], x as f32 + 0.5, y as f32 + 0.5);
                    let k = *k as f32 / (n * n) as f32 * q[3];
                    // bright spots at rims would flicker
                    c = add(c, mul([q[0].min(4.0), q[1].min(4.0), q[2].min(4.0)], k));
                    a += k;
                }
                let rest = p[3] * (1.0 - a);
                let all = a + rest;
                if all > 0.0 {
                    for k in 0..3 {
                        p[k] = (c[k] + p[k] * rest) / all;
                    }
                }
                p[3] = all;
            }
        });
        if pass.is_none() {
            depth = buf;
        }
    }
    par_rows(&mut out, |_, row| {
        for p in row.iter_mut() {
            for c in p[..3].iter_mut() {
                // white stays reachable, brighter light runs out softly
                let v = if *c > 0.7 { 0.7 + 0.3 * (1.0 - (-(*c - 0.7) / 0.3).exp()) } else { *c };
                *c = unlin(v.max(0.0));
            }
        }
    });
    (out, bad)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn empty() -> Scene {
        Scene { bodies: vec![], lights: vec![], cam: Camera { pos: [0.0, 0.0, 6.0], ..Default::default() }, ambient: 0.0, ..Default::default() }
    }
    fn px(i: &Img, x: usize, y: usize) -> [f32; 4] {
        i.px[y * i.w + x]
    }
    #[test]
    fn size_and_place_follow_perspective() {
        let mut s = empty();
        s.ambient = 1.0;
        s.sky = [255; 3];
        s.ground = [255; 3];
        s.bodies.push(Body { shape: Shape::Plane, size: [0.5; 3], ..Default::default() });
        let (w, h) = (360, 200);
        let cover = |s: &Scene| render(s, w, h, None, 2).0.px.iter().map(|p| p[3] as f64).sum::<f64>();
        // 1.777 x 1 units at distance 6 with 35 mm: 350 pixels focal length
        let a = cover(&s);
        let want = (16.0 / 9.0 * 350.0 / 6.0) * (350.0 / 6.0);
        assert!((a - want).abs() / want < 0.01, "{a} statt {want}");
        // twice as close: four times the area
        s.cam.pos[2] = 3.0;
        assert!((cover(&s) / a - 4.0).abs() < 0.05);
        // a body behind the camera is not shown, one through the camera does no harm
        s.bodies[0].pos[2] = 5.0;
        assert_eq!(cover(&s), 0.0);
        s.bodies[0] = Body { shape: Shape::Plane, pos: [0.0, -1.0, 0.0], rot: [-90.0, 0.0, 0.0], size: [20.0; 3], ..Default::default() };
        let i = render(&s, w, h, None, 2).0;
        assert!(px(&i, 180, 190)[3] > 0.99 && px(&i, 180, 20)[3] == 0.0, "Boden");
        // the nearer body hides the other
        s = empty();
        s.bodies = vec![Body { glow: 1.0, color: [255, 0, 0], ..Default::default() }, Body { pos: [0.0, 0.0, 2.5], size: [0.2; 3], color: [0, 255, 0], glow: 1.0, ..Default::default() }];
        let i = render(&s, w, h, None, 2).0;
        assert!(px(&i, 180, 100)[1] > 0.8 && px(&i, 180, 100)[0] < 0.1 && px(&i, 140, 100)[0] > 0.8);
    }
    #[test]
    fn light_shadow_and_glass() {
        let mut s = empty();
        s.cam.pos = [0.0, 6.0, 6.0];
        s.bodies = vec![Body { shape: Shape::Plane, rot: [-90.0, 0.0, 0.0], size: [4.0; 3], color: [255; 3], rough: 1.0, ..Default::default() }, Body { shape: Shape::Sphere, pos: [0.0, 2.0, 0.0], size: [0.8; 3], ..Default::default() }];
        for kind in [LightKind::Sun, LightKind::Spot] {
            s.lights = vec![Light { id: 9, kind, pos: [0.0, 9.0, 0.01], power: if kind == LightKind::Sun { 1.0 } else { 3.0 }, angle: 80.0, ..Default::default() }];
            let on = render(&s, 320, 180, None, 1).0;
            s.lights[0].shadow = false;
            let off = render(&s, 320, 180, None, 1).0;
            // the floor under the sphere is seen just below it; elsewhere nothing changes
            let dark = on.px.iter().zip(&off.px).filter(|(a, b)| a[1] < b[1] - 0.3).count();
            let other = on.px.iter().zip(&off.px).filter(|(a, b)| (a[1] - b[1]).abs() > 0.02).count();
            assert!(dark > 300 && other < dark * 2, "{kind:?}: {dark} {other}");
            assert!(px(&off, 40, 160)[1] > 0.6, "{:?}", px(&off, 40, 160));
        }
        // half see-through: half of what is behind
        let mut s = empty();
        s.bodies = vec![Body { glow: 1.0, color: [255, 255, 255], opacity: 0.5, ..Default::default() }];
        let i = render(&s, 90, 60, None, 2).0;
        assert!((px(&i, 45, 30)[3] - 0.5).abs() < 0.01);
    }
    #[test]
    fn all_shapes_text_and_models() {
        let mut s = empty();
        s.lights.push(Light::default());
        s.cam.pos = [2.0, 2.0, 5.0];
        for shape in [Shape::Plane, Shape::Cube, Shape::Sphere, Shape::Cylinder, Shape::Cone, Shape::Torus, Shape::Text("Öl & i\nXY".into())] {
            s.bodies = vec![Body { shape: shape.clone(), ..Default::default() }];
            let (i, bad) = render(&s, 200, 120, None, 2);
            let n = i.px.iter().filter(|p| p[3] > 0.5).count();
            assert!(n > 400 && n < 12000 && bad.is_empty(), "{shape:?}: {n}");
            // no light from inside: normals point outwards
            assert!(i.px.iter().any(|p| p[3] > 0.9 && p[1] > 0.4), "{shape:?} bleibt dunkel");
        }
        // the letter O: hole in the middle, and its walls close the gap between front and back
        s.cam.pos = [0.0, 0.0, 3.0];
        s.bodies = vec![Body { shape: Shape::Text("O".into()), size: [2.0; 3], ..Default::default() }];
        let i = render(&s, 200, 200, None, 2).0;
        let row: Vec<bool> = (0..200).map(|y| px(&i, 100, y)[3] > 0.5).collect();
        let edges = row.windows(2).filter(|w| w[0] != w[1]).count();
        assert_eq!(edges, 4, "Loch im O");
        let d = std::env::temp_dir().join(format!("schnittwerk_3d_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.mtl"), "newmtl rot\nKd 1 0 0\n").unwrap();
        std::fs::write(d.join("a.obj"), "mtllib a.mtl\nv 0 0 0\nv 4 0 0\nv 4 4 0\nv 0 4 0\nusemtl rot\nf 1 2 3 4\n").unwrap();
        std::fs::write(d.join("a.stl"), "solid a\nfacet normal 0 1 0\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 1 0 1\nendloop\nendfacet\nendsolid").unwrap();
        // glTF: a square, moved and scaled by its node, green
        let mut b: Vec<u8> = vec![];
        for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0] {
            b.extend(v.to_le_bytes());
        }
        for i in [0u16, 1, 2, 0, 2, 3] {
            b.extend(i.to_le_bytes());
        }
        let j = serde_json::json!({ "scenes": [{ "nodes": [0] }], "nodes": [{ "children": [1], "scale": [3, 3, 3] }, { "mesh": 0, "translation": [5, 0, 0] }], "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1, "material": 0 }] }],
            "materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [0, 1, 0, 1], "metallicFactor": 0 } }],
            "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3" }, { "bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR" }],
            "bufferViews": [{ "buffer": 0, "byteLength": 48 }, { "buffer": 0, "byteOffset": 48, "byteLength": 12 }], "buffers": [{ "byteLength": 60 }] });
        let mut js = j.to_string().into_bytes();
        js.resize(js.len().next_multiple_of(4), b' ');
        let mut g = b"glTF".to_vec();
        for x in [2u32, (12 + 8 + js.len() + 8 + b.len()) as u32, js.len() as u32] {
            g.extend(x.to_le_bytes());
        }
        g.extend(b"JSON");
        g.extend(&js);
        g.extend((b.len() as u32).to_le_bytes());
        g.extend(b"BIN\0");
        g.extend(&b);
        std::fs::write(d.join("a.glb"), g).unwrap();
        s.lights[0].pos = [0.0, 1.0, 5.0];
        s.cam.pos = [0.0, 0.5, 5.0];
        for (f, col) in [("a.obj", Some(0)), ("a.glb", Some(1)), ("a.stl", None)] {
            s.bodies = vec![Body { shape: Shape::Model(d.join(f).to_string_lossy().into()), color: [255; 3], ..Default::default() }];
            let (i, bad) = render(&s, 200, 120, None, 2);
            assert!(bad.is_empty(), "{bad:?}");
            assert!(i.px.iter().filter(|p| p[3] > 0.5).count() > 500, "{f}");
            if let Some(c) = col {
                let p = px(&i, 105, 62);
                assert!(p[c] > 0.5 && p[2] < 0.4, "{f}: {p:?}");
            }
        }
        s.bodies = vec![Body { shape: Shape::Model("C:/gibt/es/nicht.obj".into()), ..Default::default() }];
        assert_eq!(render(&s, 20, 20, None, 1).1.len(), 1);
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn keyframes_move_smoothly() {
        let mut s = Scene::default();
        for (f, v) in [(0, 0.0), (10, 5.0), (20, 6.0), (30, 0.0)] {
            s.set_key(0, 0, f, v);
        }
        let x = |f: f64| s.at(f).cam.pos[0];
        assert_eq!((x(-5.0), x(0.0), x(10.0), x(20.0), x(99.0)), (0.0, 0.0, 5.0, 6.0, 0.0));
        let mut last = 0.0;
        for i in 0..=200 {
            let v = x(i as f64 / 10.0);
            assert!(v >= last - 1e-4 && v <= 6.0, "springt bei {i}");
            last = v;
        }
    }
    #[test]
    #[ignore]
    fn speed_3d() {
        let mut s = Scene::default();
        s.bodies.push(Body { shape: Shape::Text("Schnittwerk".into()), pos: [0.0, 1.5, 0.0], ..Default::default() });
        s.bodies.push(Body { shape: Shape::Plane, rot: [-90.0, 0.0, 0.0], pos: [0.0, -1.0, 0.0], size: [5.0; 3], ..Default::default() });
        s.bodies.push(Body { shape: Shape::Sphere, pos: [2.5, 0.0, 0.0], metal: 1.0, rough: 0.1, ..Default::default() });
        for q in [1, 2] {
            let t = std::time::Instant::now();
            for _ in 0..5 {
                render(&s, 1920, 1080, None, q);
            }
            println!("Güte {q}: {:.0} ms", t.elapsed().as_secs_f64() * 200.0);
        }
        s.backdrop = true;
        let i = render(&s, 960, 540, None, 2).0;
        image::RgbaImage::from_raw(960, 540, i.to_rgba8()).unwrap().save(std::env::var("SW_BILD").unwrap()).unwrap();
    }
}
