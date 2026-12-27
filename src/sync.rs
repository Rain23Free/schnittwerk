//! Audio based synchronisation: finds the time offset between two recordings of the
//! same event by cross-correlating their loudness onsets (FFT based).
use crate::media::{AudioBuf, SR};

/// envelope rate (values per second)
pub const RATE: usize = 1000;

/// onset envelope: positive change of log loudness, RATE values per second
pub fn onset_envelope(buf: &AudioBuf) -> Vec<f32> {
    let win = SR as usize / RATE;
    let frames = buf.samples.len() / 2;
    let n = frames / win;
    let mut e = Vec::with_capacity(n);
    for i in 0..n {
        let mut acc = 0f32;
        for j in 0..win {
            let k = (i * win + j) * 2;
            let v = (buf.samples[k] as f32 + buf.samples[k + 1] as f32) * (0.5 / 32768.0);
            acc += v * v;
        }
        e.push((acc / win as f32 + 1e-9).ln());
    }
    // smooth a little and take the positive derivative
    let mut out = vec![0f32; n];
    for i in 1..n {
        let d = e[i] - e[i - 1];
        out[i] = if d > 0.0 { d } else { 0.0 };
    }
    // remove the mean so silence does not correlate
    let mean = out.iter().sum::<f32>() / n.max(1) as f32;
    for v in out.iter_mut() {
        *v -= mean;
    }
    out
}

fn fft(re: &mut [f32], im: &mut [f32], inverse: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * std::f64::consts::PI / len as f64 * if inverse { 1.0 } else { -1.0 };
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < n {
            let (mut cr, mut ci) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let a = i + k;
                let b = a + len / 2;
                let tr = re[b] as f64 * cr - im[b] as f64 * ci;
                let ti = re[b] as f64 * ci + im[b] as f64 * cr;
                re[b] = (re[a] as f64 - tr) as f32;
                im[b] = (im[a] as f64 - ti) as f32;
                re[a] = (re[a] as f64 + tr) as f32;
                im[a] = (im[a] as f64 + ti) as f32;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
            i += len;
        }
        len <<= 1;
    }
    if inverse {
        let s = 1.0 / n as f32;
        for v in re.iter_mut() {
            *v *= s;
        }
        for v in im.iter_mut() {
            *v *= s;
        }
    }
}

/// Offset in seconds so that an event at time `t` in `reference` happens at
/// `t - offset` in `other`. Returns (offset, confidence 0..1).
pub fn find_offset(reference: &[f32], other: &[f32]) -> (f64, f32) {
    if reference.len() < 10 || other.len() < 10 {
        return (0.0, 0.0);
    }
    let need = reference.len() + other.len();
    let n = need.next_power_of_two();
    let mut ar = vec![0f32; n];
    let mut ai = vec![0f32; n];
    let mut br = vec![0f32; n];
    let mut bi = vec![0f32; n];
    ar[..reference.len()].copy_from_slice(reference);
    br[..other.len()].copy_from_slice(other);
    fft(&mut ar, &mut ai, false);
    fft(&mut br, &mut bi, false);
    // A * conj(B)
    for k in 0..n {
        let (x, y) = (ar[k], ai[k]);
        let (u, v) = (br[k], -bi[k]);
        ar[k] = x * u - y * v;
        ai[k] = x * v + y * u;
    }
    fft(&mut ar, &mut ai, true);
    let mut best = 0usize;
    let mut bv = f32::MIN;
    let mut sum = 0f64;
    for (k, v) in ar.iter().enumerate() {
        sum += v.abs() as f64;
        if *v > bv {
            bv = *v;
            best = k;
        }
    }
    let mean = (sum / n as f64) as f32;
    let lag = if best > n / 2 { best as i64 - n as i64 } else { best as i64 };
    let conf = if bv > 0.0 { (1.0 - mean / bv).clamp(0.0, 1.0) } else { 0.0 };
    (lag as f64 / RATE as f64, conf)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_shift() {
        let mut a = vec![0f32; 5000];
        let mut seed = 12345u32;
        for v in a.iter_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            if seed >> 28 == 0 {
                *v = 1.0;
            }
        }
        // b is a delayed by 300 → event at t in a happens at t+0.3 in b → offset = -0.3
        let mut b = vec![0f32; 5000];
        for i in 300..5000 {
            b[i] = a[i - 300];
        }
        let (o, _) = find_offset(&a, &b);
        assert!((o + 0.3).abs() < 0.0015, "offset {o}");
    }
}
