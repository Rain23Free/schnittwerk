//! Colour space transforms: camera log curves and gamuts to display spaces and back.
//! Linear values are scene referred (0.18 = mid grey); display curves use 1.0 = white.
use crate::model::Cst;
use std::sync::OnceLock;

/// name, primaries (xy of R, G, B), white point
pub const GAMUTS: &[(&str, [[f64; 2]; 3], [f64; 2])] = &[
    ("Rec.709 / sRGB", [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]], [0.3127, 0.3290]),
    ("Rec.2020", [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]], [0.3127, 0.3290]),
    ("P3-D65", [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]], [0.3127, 0.3290]),
    ("Sony S-Gamut3.Cine", [[0.766, 0.275], [0.225, 0.800], [0.089, -0.087]], [0.3127, 0.3290]),
    ("Sony S-Gamut3", [[0.730, 0.280], [0.140, 0.855], [0.100, -0.050]], [0.3127, 0.3290]),
    ("ARRI Wide Gamut 3", [[0.6840, 0.3130], [0.2210, 0.8480], [0.0861, -0.1020]], [0.3127, 0.3290]),
    ("ARRI Wide Gamut 4", [[0.7347, 0.2653], [0.1424, 0.8576], [0.0991, -0.0308]], [0.3127, 0.3290]),
    ("Panasonic V-Gamut", [[0.730, 0.280], [0.165, 0.840], [0.100, -0.030]], [0.3127, 0.3290]),
    ("Canon Cinema Gamut", [[0.740, 0.270], [0.170, 1.140], [0.080, -0.100]], [0.3127, 0.3290]),
    ("DaVinci Wide Gamut", [[0.8000, 0.3130], [0.1682, 0.9877], [0.0790, -0.1155]], [0.3127, 0.3290]),
    ("ACES AP1", [[0.713, 0.293], [0.165, 0.830], [0.128, 0.044]], [0.32168, 0.33767]),
];

pub const CURVES: &[&str] = &["Gamma 2,4", "sRGB", "Gamma 2,2", "Linear", "Sony S-Log3", "ARRI LogC3", "ARRI LogC4", "Panasonic V-Log", "Canon Log 3", "DaVinci Intermediate", "ACEScct", "PQ (ST 2084)", "HLG"];

/// choices for the colour space of a media file: name, gamut, curve
pub const INPUTS: &[(&str, u8, u8)] = &[
    ("Wie Datei (keine Wandlung)", 0, 0),
    ("Sony S-Log3 / S-Gamut3.Cine", 3, 4),
    ("Sony S-Log3 / S-Gamut3", 4, 4),
    ("ARRI LogC3 / Wide Gamut 3", 5, 5),
    ("ARRI LogC4 / Wide Gamut 4", 6, 6),
    ("Panasonic V-Log / V-Gamut", 7, 7),
    ("Canon Log 3 / Cinema Gamut", 8, 8),
    ("DaVinci Intermediate / Wide Gamut", 9, 9),
    ("ACEScct / AP1", 10, 10),
    ("Rec.2020 PQ (HDR10)", 1, 11),
    ("Rec.2020 HLG", 1, 12),
];

/// curves that already describe a display picture
fn is_display(c: u8) -> bool {
    c <= 2
}

pub fn decode(curve: u8, x: f32) -> f32 {
    match curve {
        0 => x.max(0.0).powf(2.4),
        1 => {
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        }
        2 => x.max(0.0).powf(2.2),
        3 => x,
        4 => {
            let v = x * 1023.0;
            if v >= 171.210_3 {
                10f32.powf((v - 420.0) / 261.5) * 0.19 - 0.01
            } else {
                (v - 95.0) * 0.01125 / (171.210_3 - 95.0)
            }
        }
        5 => {
            if x > 5.367655 * 0.010591 + 0.092809 {
                (10f32.powf((x - 0.385537) / 0.247190) - 0.052272) / 5.555556
            } else {
                (x - 0.092809) / 5.367655
            }
        }
        6 => {
            let (a, b, c, s, t) = logc4();
            if x >= 0.0 {
                (2f32.powf(14.0 * (x - c) / b + 6.0) - 64.0) / a
            } else {
                x * s + t
            }
        }
        7 => {
            if x < 0.181 {
                (x - 0.125) / 5.6
            } else {
                10f32.powf((x - 0.598206) / 0.241514) - 0.00873
            }
        }
        8 => {
            let r = if x < 0.097465473 {
                -(10f32.powf((0.12783901 - x) / 0.36726845) - 1.0) / 14.98325
            } else if x <= 0.15277891 {
                (x - 0.12512219) / 1.9754798
            } else {
                (10f32.powf((x - 0.12240537) / 0.36726845) - 1.0) / 14.98325
            };
            r * 0.9
        }
        9 => {
            if x <= 0.02740668 {
                x / 10.44426855
            } else {
                2f32.powf(x / 0.07329248 - 7.0) - 0.0075
            }
        }
        10 => {
            if x <= 0.155251141552511 {
                (x - 0.0729055341958355) / 10.5402377416545
            } else {
                2f32.powf(x * 17.52 - 9.72).min(65504.0)
            }
        }
        11 => {
            let p = x.clamp(0.0, 1.0).powf(1.0 / 78.84375);
            let n = ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.1593017578125);
            n * 100.0
        }
        _ => {
            // HLG: inverse OETF and system gamma for a 1000 nit display, 1.0 = 100 nits
            let x = x.clamp(0.0, 1.0);
            let e = if x <= 0.5 { x * x / 3.0 } else { (((x - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_92) / 12.0 };
            10.0 * e.powf(1.2)
        }
    }
}

pub fn encode(curve: u8, l: f32) -> f32 {
    match curve {
        0 => l.max(0.0).powf(1.0 / 2.4),
        1 => {
            if l <= 0.0031308 {
                l * 12.92
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            }
        }
        2 => l.max(0.0).powf(1.0 / 2.2),
        3 => l,
        4 => {
            if l >= 0.01125 {
                (420.0 + ((l + 0.01) / 0.19).log10() * 261.5) / 1023.0
            } else {
                (l * (171.210_3 - 95.0) / 0.01125 + 95.0) / 1023.0
            }
        }
        5 => {
            if l > 0.010591 {
                0.247190 * (5.555556 * l + 0.052272).log10() + 0.385537
            } else {
                5.367655 * l + 0.092809
            }
        }
        6 => {
            let (a, b, c, s, t) = logc4();
            if l >= t {
                ((a * l + 64.0).log2() - 6.0) / 14.0 * b + c
            } else {
                (l - t) / s
            }
        }
        7 => {
            if l < 0.01 {
                5.6 * l + 0.125
            } else {
                0.241514 * (l + 0.00873).log10() + 0.598206
            }
        }
        8 => {
            let r = l / 0.9;
            if r < -0.014 {
                0.12783901 - 0.36726845 * (1.0 - 14.98325 * r).log10()
            } else if r <= 0.014 {
                1.9754798 * r + 0.12512219
            } else {
                0.36726845 * (14.98325 * r + 1.0).log10() + 0.12240537
            }
        }
        9 => {
            if l <= 0.00262409 {
                l * 10.44426855
            } else {
                ((l + 0.0075).log2() + 7.0) * 0.07329248
            }
        }
        10 => {
            if l <= 0.0078125 {
                10.5402377416545 * l + 0.0729055341958355
            } else {
                (l.log2() + 9.72) / 17.52
            }
        }
        11 => {
            let y = (l / 100.0).clamp(0.0, 1.0).powf(0.1593017578125);
            ((0.8359375 + 18.8515625 * y) / (1.0 + 18.6875 * y)).powf(78.84375)
        }
        _ => {
            let e = (l.max(0.0) / 10.0).powf(1.0 / 1.2);
            if e <= 1.0 / 12.0 {
                (3.0 * e).sqrt()
            } else {
                0.178_832_77 * (12.0 * e - 0.284_668_92).ln() + 0.559_910_7
            }
        }
    }
}

pub(crate) fn logc4() -> (f32, f32, f32, f32, f32) {
    let a = (262144.0 - 16.0) / 117.45;
    let b = (1023.0 - 95.0) / 1023.0;
    let c = 95.0 / 1023.0;
    let s = (7.0 * std::f32::consts::LN_2 * 2f32.powf(7.0 - 14.0 * c / b)) / (a * b);
    let t = (2f32.powf(14.0 * (-c / b) + 6.0) - 64.0) / a;
    (a, b, c, s, t)
}

pub(crate) type M3 = [[f64; 3]; 3];
pub(crate) use {app as times, inv as inverse, mul as mul3, to_xyz as xyz_of};
/// light of this colour to daylight (Bradford)
pub(crate) fn adapt(xy: [f64; 2]) -> M3 {
    let col = |c: [f64; 2]| [c[0] / c[1], 1.0, (1.0 - c[0] - c[1]) / c[1]];
    let br: M3 = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
    let (a, b) = (app(&br, col(xy)), app(&br, col([0.3127, 0.3290])));
    let mut sc = [[0.0; 3]; 3];
    for i in 0..3 {
        sc[i][i] = b[i] / a[i];
    }
    mul(&inv(&br), &mul(&sc, &br))
}
pub(crate) fn mul(a: &M3, b: &M3) -> M3 {
    let mut o = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            o[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    o
}
pub(crate) fn inv(m: &M3) -> M3 {
    let c = |a: usize, b: usize, x: usize, y: usize| m[a][x] * m[b][y] - m[a][y] * m[b][x];
    let det = m[0][0] * c(1, 2, 1, 2) - m[0][1] * c(1, 2, 0, 2) + m[0][2] * c(1, 2, 0, 1);
    let d = 1.0 / det;
    [
        [c(1, 2, 1, 2) * d, -c(0, 2, 1, 2) * d, c(0, 1, 1, 2) * d],
        [-c(1, 2, 0, 2) * d, c(0, 2, 0, 2) * d, -c(0, 1, 0, 2) * d],
        [c(1, 2, 0, 1) * d, -c(0, 2, 0, 1) * d, c(0, 1, 0, 1) * d],
    ]
}
pub(crate) fn app(m: &M3, v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}
/// RGB to XYZ, adapted to D65
pub(crate) fn to_xyz(g: u8) -> M3 {
    let (_, p, w) = GAMUTS[(g as usize).min(GAMUTS.len() - 1)];
    let col = |c: [f64; 2]| [c[0] / c[1], 1.0, (1.0 - c[0] - c[1]) / c[1]];
    let (r, g, b, wp) = (col(p[0]), col(p[1]), col(p[2]), col(w));
    let m = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
    let s = app(&inv(&m), wp);
    let mut o = m;
    for row in o.iter_mut() {
        for j in 0..3 {
            row[j] *= s[j];
        }
    }
    let d65 = col([0.3127, 0.3290]);
    if (wp[0] - d65[0]).abs() < 1e-6 {
        return o;
    }
    let br: M3 = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
    let (a, b) = (app(&br, wp), app(&br, d65));
    let mut sc = [[0.0; 3]; 3];
    for i in 0..3 {
        sc[i][i] = b[i] / a[i];
    }
    mul(&mul(&inv(&br), &mul(&sc, &br)), &o)
}

/// filmic tone curve: 0.18 -> 0.11, 16 -> 1.0
const A: f32 = 1.2;
const D: f32 = 0.97;
pub(crate) fn tone_constants() -> (f32, f32) {
    static K: OnceLock<(f32, f32)> = OnceLock::new();
    *K.get_or_init(|| {
        let (hdr, mi, mo) = (16f32, 0.18f32, 0.11f32);
        let (ha, had, ma, mad) = (hdr.powf(A), hdr.powf(A * D), mi.powf(A), mi.powf(A * D));
        ((-ma + ha * mo) / ((had - mad) * mo), (had * ma - ha * mad * mo) / ((had - mad) * mo))
    })
}
fn tone(x: f32) -> f32 {
    let (b, c) = tone_constants();
    let x = x.max(0.0);
    let p = x.powf(A);
    p / (x.powf(A * D) * b + c)
}

fn bend(x: f32, [gain, peak, knee]: [f32; 3]) -> f32 {
    let (l, k) = (x * gain, knee * peak);
    if l > k {
        k + (peak - k) * (1.0 - (-(l - k) / (peak - k)).exp())
    } else {
        l
    }
}

/// ready to use transform
pub struct Transform {
    pub(crate) m: [[f32; 3]; 3],
    pub(crate) ci: u8,
    pub(crate) co: u8,
    /// 0 = none, 1 = film curve to a screen, 2 = scale, then bend bright parts below the peak
    pub(crate) tone: u8,
    /// for 2: factor, peak, where the bend begins (part of the peak)
    pub(crate) bend: [f32; 3],
}
impl Transform {
    pub fn new(c: &Cst) -> Self {
        let m = mul(&inv(&to_xyz(c.gamut_out)), &to_xyz(c.gamut_in));
        Transform { m: m.map(|r| r.map(|v| v as f32)), ci: c.curve_in, co: c.curve_out, tone: (c.tonemap && is_display(c.curve_out) && !is_display(c.curve_in)) as u8, bend: [1.0; 3] }
    }
    /// camera material to the Rec.709 timeline
    pub fn input(cs: u8) -> Option<Self> {
        let (_, g, c) = *INPUTS.get(cs as usize)?;
        if cs == 0 {
            return None;
        }
        Some(Self::new(&Cst { enabled: true, gamut_in: g, curve_in: c, gamut_out: 0, curve_out: 0, tonemap: true }))
    }
    /// into an HDR timeline (1 = PQ, 2 = HLG) whose screen reaches `nits`. White of ordinary
    /// pictures becomes 203 nits (ITU-R BT.2408), grey of camera material about 29.
    pub fn to_hdr(cs: u8, hdr: u8, nits: f32) -> Option<Self> {
        let (_, g, c) = *INPUTS.get(cs as usize)?;
        let out = if hdr == 1 { 11 } else { 12 };
        let mut t = Self::new(&Cst { enabled: true, gamut_in: g, curve_in: c, gamut_out: 1, curve_out: out, tonemap: false });
        let peak = nits.clamp(200.0, 10000.0) / 100.0;
        let k = if c >= 11 { 1.0 } else if is_display(c) { 2.03 } else { 1.6 };
        (t.tone, t.bend) = (2, [k, if hdr == 2 { peak.min(10.0) } else { peak }, if c >= 11 { 0.9 } else { 0.5 }]);
        Some(t)
    }
    /// an HDR timeline on an ordinary screen
    pub fn hdr_to_sdr(hdr: u8) -> Self {
        let mut t = Self::new(&Cst { enabled: true, gamut_in: 1, curve_in: if hdr == 1 { 11 } else { 12 }, gamut_out: 0, curve_out: 0, tonemap: false });
        (t.tone, t.bend) = (2, [1.0 / 2.03, 1.0, 0.75]);
        t
    }
    #[inline]
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let l = c.map(|v| decode(self.ci, v));
        let m = &self.m;
        let mut o = [0, 1, 2].map(|i| m[i][0] * l[0] + m[i][1] * l[1] + m[i][2] * l[2]);
        match self.tone {
            1 => o = o.map(tone),
            2 => o = o.map(|v| bend(v, self.bend)),
            _ => {}
        }
        o.map(|v| encode(self.co, v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curves_invert_and_hit_mid_grey() {
        for c in 0..CURVES.len() as u8 {
            for i in 0..=20 {
                let x = 0.02 + i as f32 / 20.0 * 0.9;
                let y = encode(c, decode(c, x));
                assert!((x - y).abs() < 2e-3, "{}: {x} -> {y}", CURVES[c as usize]);
            }
        }
        // published code values of 18 % grey
        for (c, v) in [(4u8, 420.0 / 1023.0), (5, 0.391), (6, 0.2784), (7, 0.4233), (8, 0.3434), (9, 0.3360), (10, 0.4136)] {
            let y = encode(c, 0.18);
            assert!((y - v).abs() < 0.002, "{}: 18 % = {y}, erwartet {v}", CURVES[c as usize]);
        }
    }
    #[test]
    fn white_stays_white() {
        for g in 0..GAMUTS.len() as u8 {
            let t = Transform::new(&Cst { enabled: true, gamut_in: g, curve_in: 3, gamut_out: 0, curve_out: 3, tonemap: false });
            let o = t.apply([0.5, 0.5, 0.5]);
            assert!(o.iter().all(|v| (v - 0.5).abs() < 1e-3), "{}: {o:?}", GAMUTS[g as usize].0);
        }
        // S-Gamut3.Cine to Rec.709: matrix published by Sony
        let t = Transform::new(&Cst { enabled: true, gamut_in: 3, curve_in: 3, gamut_out: 0, curve_out: 3, tonemap: false });
        let r = t.apply([1.0, 0.0, 0.0]);
        assert!((r[0] - 1.6269).abs() < 0.01 && (r[1] + 0.1785).abs() < 0.01, "{r:?}");
    }
}
