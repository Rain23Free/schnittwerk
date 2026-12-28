//! Sound processing: filters, channel strip effects, loudness (BS.1770) and
//! time stretching without changing the pitch.
use crate::audio::{db_to_gain, gain_to_db, Biquad};
use crate::model::AudioFx;

/// running state of an effect strip
#[derive(Clone, Default)]
pub struct FxState {
    key: Option<(AudioFx, f32)>,
    filters: Vec<Biquad>,
    ess: [Biquad; 4],
    gate_env: f32,
    gate_gain: f32,
    ess_env: f32,
    lim_gain: f32,
    duck_gain: f32,
    delay: Vec<[f32; 2]>,
    dpos: usize,
    combs: Vec<(Vec<f32>, usize, f32)>,
    alls: Vec<(Vec<f32>, usize)>,
}

const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLS: [usize; 4] = [556, 441, 341, 225];

impl FxState {
    /// adapt the filters to changed settings
    pub fn prepare(&mut self, fx: &AudioFx, sr: f32) {
        if self.key.as_ref().is_some_and(|(k, s)| k == fx && *s == sr) {
            return;
        }
        let old = std::mem::take(&mut self.filters);
        if fx.low_cut > 0.0 {
            // two stages, Butterworth 24 dB/octave
            self.filters.push(Biquad::pass(false, fx.low_cut, 0.541, sr));
            self.filters.push(Biquad::pass(false, fx.low_cut, 1.307, sr));
        }
        if fx.high_cut > 0.0 && fx.high_cut < sr * 0.45 {
            self.filters.push(Biquad::pass(true, fx.high_cut, 0.541, sr));
            self.filters.push(Biquad::pass(true, fx.high_cut, 1.307, sr));
        }
        for b in fx.bands.iter().filter(|b| b.on && b.db != 0.0) {
            self.filters.push(Biquad::peak(b.freq.clamp(20.0, sr * 0.45), b.db, b.q.clamp(0.1, 12.0), sr));
        }
        // keep the memory of the filters: no clicks while a control is moved
        if old.len() == self.filters.len() {
            for (n, o) in self.filters.iter_mut().zip(&old) {
                n.z = o.z;
            }
        }
        // de-esser: phase-true split at 5 kHz (Linkwitz-Riley), both parts add up to a flat response
        for (i, f) in self.ess.iter_mut().enumerate() {
            let z = f.z;
            *f = Biquad::pass(i < 2, 5000.0, std::f32::consts::FRAC_1_SQRT_2, sr);
            f.z = z;
        }
        if self.key.is_none() {
            self.lim_gain = 1.0;
            self.duck_gain = 1.0;
        }
        let k = sr / 44100.0;
        if fx.delay > 0.0 {
            let n = ((fx.delay_ms.clamp(1.0, 2000.0) / 1000.0 * sr) as usize).max(1);
            if self.delay.len() != n {
                self.delay = vec![[0.0; 2]; n];
                self.dpos = 0;
            }
        }
        if fx.reverb > 0.0 && self.combs.is_empty() {
            for ch in 0..2 {
                for c in COMBS {
                    self.combs.push((vec![0.0; ((c + ch * 23) as f32 * k) as usize], 0, 0.0));
                }
            }
            for ch in 0..2 {
                for a in ALLS {
                    self.alls.push((vec![0.0; ((a + ch * 23) as f32 * k) as usize], 0));
                }
            }
        }
        self.key = Some((fx.clone(), sr));
    }

    /// one stereo sample; `side` = level of the track that ducks this one
    #[inline]
    pub fn run(&mut self, fx: &AudioFx, l: &mut f32, r: &mut f32, side: f32, sr: f32) {
        for f in self.filters.iter_mut() {
            *l = f.run(0, *l);
            *r = f.run(1, *r);
        }
        // time constant -> coefficient
        let tc = |ms: f32| 1.0 - (-1000.0 / (ms * sr)).exp();
        if fx.gate {
            let lvl = l.abs().max(r.abs());
            self.gate_env = lvl.max(self.gate_env * (1.0 - tc(60.0)));
            let want = if self.gate_env > db_to_gain(fx.gate_db) { 1.0 } else { 0.0 };
            self.gate_gain += (want - self.gate_gain) * if want > self.gate_gain { tc(2.0) } else { tc(120.0) };
            *l *= self.gate_gain;
            *r *= self.gate_gain;
        }
        if fx.deess {
            let [a, b, c, d] = &mut self.ess;
            let (ll, lr) = (b.run(0, a.run(0, *l)), b.run(1, a.run(1, *r)));
            let (hl, hr) = (d.run(0, c.run(0, *l)), d.run(1, c.run(1, *r)));
            let lvl = hl.abs().max(hr.abs());
            self.ess_env += (lvl - self.ess_env) * if lvl > self.ess_env { tc(1.0) } else { tc(40.0) };
            let over = gain_to_db(self.ess_env) - fx.deess_db;
            // take back only the hiss, not the whole voice
            let g = if over > 0.0 { db_to_gain(-over * 0.8) } else { 1.0 };
            *l = ll + hl * g;
            *r = lr + hr * g;
        }
        if fx.delay > 0.0 && !self.delay.is_empty() {
            let d = self.delay[self.dpos];
            self.delay[self.dpos] = [*l + d[0] * 0.4, *r + d[1] * 0.4];
            self.dpos = (self.dpos + 1) % self.delay.len();
            *l += d[0] * fx.delay;
            *r += d[1] * fx.delay;
        }
        if fx.reverb > 0.0 && self.combs.len() == 16 {
            let input = (*l + *r) * 0.015;
            let fb = 0.7 + fx.reverb_size.clamp(0.0, 1.0) * 0.28;
            let mut out = [0f32; 2];
            for (i, (buf, pos, lp)) in self.combs.iter_mut().enumerate() {
                let y = buf[*pos];
                *lp = y * 0.8 + *lp * 0.2;
                buf[*pos] = input + *lp * fb;
                *pos = (*pos + 1) % buf.len();
                out[i / 8] += y;
            }
            for (i, (buf, pos)) in self.alls.iter_mut().enumerate() {
                let o = &mut out[i / 4];
                let b = buf[*pos];
                buf[*pos] = *o + b * 0.5;
                *pos = (*pos + 1) % buf.len();
                *o = b - *o;
            }
            *l += out[0] * fx.reverb * 3.0;
            *r += out[1] * fx.reverb * 3.0;
        }
        if fx.duck_by.is_some() {
            let want = if side > 0.01 { db_to_gain(fx.duck_db) } else { 1.0 };
            self.duck_gain += (want - self.duck_gain) * if want < self.duck_gain { tc(80.0) } else { tc(500.0) };
            *l *= self.duck_gain;
            *r *= self.duck_gain;
        }
        if fx.limiter {
            let c = db_to_gain(fx.ceiling_db);
            let pk = l.abs().max(r.abs());
            let need = if pk > c { c / pk } else { 1.0 };
            self.lim_gain = if need < self.lim_gain { need } else { (self.lim_gain + (1.0 - self.lim_gain) * tc(80.0)).min(need) };
            *l *= self.lim_gain;
            *r *= self.lim_gain;
        }
    }
}

/// loudness after ITU-R BS.1770 / EBU R128
#[derive(Clone, Default)]
pub struct Loudness {
    sr: f32,
    pre: Biquad,
    rlb: Biquad,
    acc: f64,
    n: usize,
    /// mean square of 100 ms blocks
    blocks: Vec<f32>,
}
impl Loudness {
    pub fn reset(&mut self) {
        *self = Loudness::default();
    }
    #[inline]
    pub fn push(&mut self, l: f32, r: f32, sr: f32) {
        if self.sr != sr {
            self.sr = sr;
            self.pre = Biquad::shelf_q(1681.974_4, 3.999_843_9, 0.707_175_25, sr);
            self.rlb = Biquad::pass(false, 38.135_47, 0.500_327_05, sr);
        }
        let a = self.pre.run(0, l);
        let a = self.rlb.run(0, a);
        let b = self.pre.run(1, r);
        let b = self.rlb.run(1, b);
        self.acc += (a * a + b * b) as f64;
        self.n += 1;
        if self.n >= (sr / 10.0) as usize {
            self.blocks.push((self.acc / self.n as f64) as f32);
            self.acc = 0.0;
            self.n = 0;
        }
    }
    fn lufs(ms: f64) -> f32 {
        (-0.691 + 10.0 * ms.max(1e-10).log10()) as f32
    }
    fn last(&self, n: usize) -> f32 {
        let b = &self.blocks[self.blocks.len().saturating_sub(n)..];
        if b.is_empty() {
            return -70.0;
        }
        Self::lufs(b.iter().map(|v| *v as f64).sum::<f64>() / b.len() as f64).max(-70.0)
    }
    /// 400 ms
    pub fn momentary(&self) -> f32 {
        self.last(4)
    }
    /// 3 s
    pub fn short_term(&self) -> f32 {
        self.last(30)
    }
    /// gated loudness since the last reset
    pub fn integrated(&self) -> f32 {
        let z: Vec<f64> = self.blocks.windows(4).map(|w| w.iter().map(|v| *v as f64).sum::<f64>() / 4.0).filter(|z| Self::lufs(*z) > -70.0).collect();
        if z.is_empty() {
            return -70.0;
        }
        let rel = Self::lufs(z.iter().sum::<f64>() / z.len() as f64) - 10.0;
        let g: Vec<f64> = z.into_iter().filter(|z| Self::lufs(*z) > rel).collect();
        Self::lufs(g.iter().sum::<f64>() / g.len().max(1) as f64)
    }
}

/// stretch or squeeze sound without changing the pitch (WSOLA). `map` gives the source
/// position (in samples) for every output sample; `frames` = output length.
pub fn stretch(src: &[i16], frames: usize, map: &dyn Fn(f64) -> f64) -> Vec<i16> {
    const HOP: usize = 960;
    const WIN: usize = HOP * 2;
    const SEEK: i64 = 480;
    let n = (src.len() / 2) as i64;
    let mono = |i: i64| -> f32 {
        if i < 0 || i >= n {
            0.0
        } else {
            (src[i as usize * 2] as f32 + src[i as usize * 2 + 1] as f32) / 65536.0
        }
    };
    let win: Vec<f32> = (0..WIN).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WIN as f32).cos()).collect();
    let mut out = vec![0f32; (frames + WIN * 2) * 2];
    let mut prev: Option<i64> = None;
    let mut k = 0usize;
    // the first window starts half a window early, so that the beginning is complete
    while k * HOP < frames + HOP {
        let at = k as i64 * HOP as i64 - HOP as i64;
        let ideal = map(at as f64 + HOP as f64).round() as i64 - HOP as i64;
        let pos = match prev {
            None => ideal,
            Some(p) => {
                // the piece that continues the previous one best
                let cont = p + HOP as i64;
                if (cont - ideal).abs() <= 2 {
                    cont
                } else {
                    let score = |d: i64, step: usize| -> f32 {
                        let (mut c, mut e) = (0.0, 1e-6);
                        for i in (0..HOP).step_by(step) {
                            let (a, b) = (mono(cont + i as i64), mono(ideal + d + i as i64));
                            c += a * b;
                            e += b * b;
                        }
                        c / e.sqrt()
                    };
                    let mut best = (f32::MIN, 0);
                    for d in (-SEEK..=SEEK).step_by(8) {
                        let s = score(d, 6);
                        if s > best.0 {
                            best = (s, d);
                        }
                    }
                    let mid = best.1;
                    best.0 = f32::MIN;
                    for d in mid - 7..=mid + 7 {
                        let s = score(d, 2);
                        if s > best.0 {
                            best = (s, d);
                        }
                    }
                    ideal + best.1
                }
            }
        };
        for i in 0..WIN {
            let o = at + i as i64;
            let s = pos + i as i64;
            if o >= 0 && s >= 0 && s < n && (o as usize) < frames {
                for c in 0..2 {
                    out[o as usize * 2 + c] += src[s as usize * 2 + c] as f32 * win[i];
                }
            }
        }
        prev = Some(pos);
        k += 1;
    }
    out.truncate(frames * 2);
    out.iter().map(|v| v.round().clamp(-32768.0, 32767.0) as i16).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sine(f: f32, db: f32, secs: f32) -> Vec<[f32; 2]> {
        let g = db_to_gain(db);
        (0..(48000.0 * secs) as usize).map(|i| [(std::f32::consts::TAU * f * i as f32 / 48000.0).sin() * g; 2]).collect()
    }
    fn run(fx: &AudioFx, x: &[[f32; 2]], side: f32) -> Vec<[f32; 2]> {
        let mut st = FxState::default();
        st.prepare(fx, 48000.0);
        x.iter()
            .map(|v| {
                let (mut l, mut r) = (v[0], v[1]);
                st.run(fx, &mut l, &mut r, side, 48000.0);
                [l, r]
            })
            .collect()
    }
    fn rms_db(x: &[[f32; 2]]) -> f32 {
        let x = &x[x.len() / 2..];
        10.0 * (x.iter().map(|v| v[0] * v[0]).sum::<f32>() / x.len() as f32).max(1e-12).log10() + 3.01
    }
    #[test]
    fn loudness_reference() {
        // EBU Tech 3341: stereo 1 kHz sine at -23 dBFS = -23 LUFS
        let mut l = Loudness::default();
        for v in sine(1000.0, -23.0, 5.0) {
            l.push(v[0], v[1], 48000.0);
        }
        assert!((l.integrated() + 23.0).abs() < 0.1, "{}", l.integrated());
        // silence afterwards does not count
        for _ in 0..48000 * 5 {
            l.push(0.0, 0.0, 48000.0);
        }
        assert!((l.integrated() + 23.0).abs() < 0.3, "{}", l.integrated());
    }
    #[test]
    fn strip_effects_measured() {
        let d = AudioFx::default();
        let f = AudioFx { low_cut: 200.0, ..d.clone() };
        assert!(rms_db(&run(&f, &sine(50.0, -10.0, 1.0), 0.0)) < -50.0);
        assert!((rms_db(&run(&f, &sine(2000.0, -10.0, 1.0), 0.0)) + 10.0).abs() < 0.2);
        let f = AudioFx { high_cut: 3000.0, ..d.clone() };
        assert!(rms_db(&run(&f, &sine(12000.0, -10.0, 1.0), 0.0)) < -50.0);
        let f = AudioFx { limiter: true, ceiling_db: -6.0, ..d.clone() };
        let pk = run(&f, &sine(440.0, 6.0, 1.0), 0.0).iter().map(|v| v[0].abs()).fold(0.0, f32::max);
        assert!(pk <= db_to_gain(-6.0) + 1e-4, "{pk}");
        let f = AudioFx { gate: true, gate_db: -40.0, ..d.clone() };
        assert!(rms_db(&run(&f, &sine(440.0, -50.0, 1.0), 0.0)) < -80.0);
        assert!((rms_db(&run(&f, &sine(440.0, -20.0, 1.0), 0.0)) + 20.0).abs() < 0.2);
        let f = AudioFx { duck_by: Some(1), duck_db: -12.0, ..d.clone() };
        assert!((rms_db(&run(&f, &sine(440.0, -20.0, 2.0), 0.5)) + 32.0).abs() < 0.5);
        assert!((rms_db(&run(&f, &sine(440.0, -20.0, 2.0), 0.0)) + 20.0).abs() < 0.2);
        let f = AudioFx { deess: true, deess_db: -40.0, ..d.clone() };
        assert!(rms_db(&run(&f, &sine(8000.0, -10.0, 1.0), 0.0)) < -20.0);
        assert!((rms_db(&run(&f, &sine(400.0, -10.0, 1.0), 0.0)) + 10.0).abs() < 0.6);
        let f = AudioFx { reverb: 0.5, ..d };
        let mut x = sine(440.0, -10.0, 0.5);
        x.extend(vec![[0.0; 2]; 24000]);
        let y = run(&f, &x, 0.0);
        let tail = y[26000..30000].iter().map(|v| v[0].abs()).fold(0.0, f32::max);
        assert!(tail > 0.002 && y.iter().all(|v| v[0].abs() < 1.0), "{tail}");
    }
    #[test]
    fn stretching_keeps_the_pitch() {
        let src: Vec<i16> = sine(440.0, -6.0, 3.0).iter().flat_map(|v| [(v[0] * 32767.0) as i16; 2]).collect();
        for speed in [0.5f64, 0.8, 1.5, 2.0] {
            let n = (100_000.0 / speed) as usize;
            let y = stretch(&src, n, &|o| o * speed);
            assert_eq!(y.len(), n * 2);
            let m: Vec<f32> = y.chunks(2).map(|c| c[0] as f32).collect();
            let m = &m[4000..n - 4000];
            let zc = m.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            let f = zc as f32 / (m.len() as f32 / 48000.0);
            assert!((f - 440.0).abs() < 6.0, "Tempo {speed}: {f} Hz");
            let rms = (m.iter().map(|v| v * v).sum::<f32>() / m.len() as f32).sqrt() / 32768.0;
            assert!((gain_to_db(rms) + 9.03).abs() < 1.0, "Tempo {speed}: Pegel {}", gain_to_db(rms));
        }
    }
}
