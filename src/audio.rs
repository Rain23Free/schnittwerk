//! Audio mixing (shared by playback and export), playback engine, recorder.
use crate::audiofx::{stretch, FxState, Loudness};
use crate::media::{decode_audio, make_audio_buf, AudioBuf, AudioCache, SR};
use crate::model::*;
use std::collections::HashMap;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Seg {
    pub buf: Arc<AudioBuf>,
    pub track: usize,
    pub start: f64, // timeline samples @48k
    pub len: f64,
    pub src_off: f64, // source samples
    pub speed: f64,
    pub reverse: bool,
    pub gain: f32,
    pub pan: f32,
    pub fade_in: f64,
    pub fade_out: f64,
    /// volume keyframes: (relative timeline samples, dB, smooth)
    pub env: Vec<(f64, f32, bool)>,
    /// cross-fades with the neighbour clip (equal power), in samples
    pub xf_in: f64,
    pub xf_out: f64,
    /// speed ramp: source offset in samples at every timeline frame, and samples per frame
    pub ramp: Option<(Vec<f64>, f64)>,
    /// 0 stereo, 1 left channel on both sides, 2 right channel on both sides
    pub chan: u32,
}

#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    pub z: [[f32; 2]; 2],
}
impl Biquad {
    /// low pass (true) or high pass
    pub fn pass(low: bool, f0: f32, q: f32, sr: f32) -> Self {
        let w0 = std::f32::consts::TAU * (f0 / sr).clamp(1e-5, 0.49);
        let (s, c) = w0.sin_cos();
        let alpha = s / (2.0 * q);
        let a0 = 1.0 + alpha;
        let (b0, b1) = if low { ((1.0 - c) / 2.0, 1.0 - c) } else { ((1.0 + c) / 2.0, -(1.0 + c)) };
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b0 / a0, a1: -2.0 * c / a0, a2: (1.0 - alpha) / a0, z: [[0.0; 2]; 2] }
    }
    /// high shelf with a given Q
    pub fn shelf_q(f0: f32, db: f32, q: f32, sr: f32) -> Self {
        let k = (std::f32::consts::PI * f0 / sr).tan();
        let vh = 10f32.powf(db / 20.0);
        let vb = vh.powf(0.499_666_77);
        let a0 = 1.0 + k / q + k * k;
        Biquad {
            b0: (vh + vb * k / q + k * k) / a0,
            b1: 2.0 * (k * k - vh) / a0,
            b2: (vh - vb * k / q + k * k) / a0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            z: [[0.0; 2]; 2],
        }
    }
    fn shelf(low: bool, f0: f32, db: f32, sr: f32) -> Self {
        let a = 10f32.powf(db / 40.0);
        let w0 = std::f32::consts::TAU * f0 / sr;
        let (s, c) = w0.sin_cos();
        let alpha = s / 2.0 * std::f32::consts::SQRT_2;
        let sa = 2.0 * a.sqrt() * alpha;
        let (b0, b1, b2, a0, a1, a2) = if low {
            (
                a * ((a + 1.0) - (a - 1.0) * c + sa),
                2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                a * ((a + 1.0) - (a - 1.0) * c - sa),
                (a + 1.0) + (a - 1.0) * c + sa,
                -2.0 * ((a - 1.0) + (a + 1.0) * c),
                (a + 1.0) + (a - 1.0) * c - sa,
            )
        } else {
            (
                a * ((a + 1.0) + (a - 1.0) * c + sa),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
                a * ((a + 1.0) + (a - 1.0) * c - sa),
                (a + 1.0) - (a - 1.0) * c + sa,
                2.0 * ((a - 1.0) - (a + 1.0) * c),
                (a + 1.0) - (a - 1.0) * c - sa,
            )
        };
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, z: [[0.0; 2]; 2] }
    }
    pub fn peak(f0: f32, db: f32, q: f32, sr: f32) -> Self {
        let a = 10f32.powf(db / 40.0);
        let w0 = std::f32::consts::TAU * f0 / sr;
        let (s, c) = w0.sin_cos();
        let alpha = s / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Biquad {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * c) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * c) / a0,
            a2: (1.0 - alpha / a) / a0,
            z: [[0.0; 2]; 2],
        }
    }
    #[inline]
    pub fn run(&mut self, ch: usize, x: f32) -> f32 {
        let y = self.b0 * x + self.z[ch][0];
        self.z[ch][0] = self.b1 * x - self.a1 * y + self.z[ch][1];
        self.z[ch][1] = self.b2 * x - self.a2 * y;
        y
    }
}

#[derive(Clone)]
pub struct TrackMix {
    pub gain: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub eq: Eq3,
    pub dynamics: Dynamics,
    pub routed: bool,
    filters: [Biquad; 3],
    eq_key: (f32, f32, f32, f32),
    env: f32,
    pub fx: AudioFx,
    state: FxState,
    /// level before the fader (controls other tracks)
    level: f32,
}
impl TrackMix {
    fn new(t: &Track) -> Self {
        TrackMix {
            gain: db_to_gain(t.volume_db),
            pan: t.pan,
            mute: t.mute,
            solo: t.solo,
            eq: t.eq.clone(),
            dynamics: t.dynamics.clone(),
            routed: !t.ext.unrouted,
            filters: [Biquad::default(); 3],
            eq_key: (f32::NAN, 0.0, 0.0, 0.0),
            env: 0.0,
            fx: t.ext.fx.clone(),
            state: FxState::default(),
            level: 0.0,
        }
    }
}

pub fn db_to_gain(db: f32) -> f32 {
    if db <= -95.0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}
pub fn gain_to_db(g: f32) -> f32 {
    if g <= 1e-5 {
        -100.0
    } else {
        20.0 * g.log10()
    }
}

#[derive(Clone, Default)]
pub struct Mixer {
    pub segs: Vec<Seg>,
    pub tracks: Vec<TrackMix>,
    pub master_gain: f32,
    pub meters: Vec<[f32; 2]>,
    pub master_meter: [f32; 2],
    pub loud: Loudness,
    pub master_fx: AudioFx,
    master_state: FxState,
    /// master bus format mono
    pub mono: bool,
    /// export: effects of its own, and nothing may be missing
    racks: Option<HashMap<u64, Arc<crate::vst::Private>>>,
    /// tracks without late effects wait for the others
    delays: Vec<std::collections::VecDeque<[f32; 2]>>,
}

/// identifies the content of a derived sound
fn key_of(v: &impl serde::Serialize) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(&serde_json::to_vec(v).unwrap_or_default());
    h.finish()
}

/// finished sound of a compound clip (mix of its timeline). `block` = compute now.
pub fn compound_buf(p: &Project, m: &MediaItem, cache: &AudioCache, block: bool, depth: u32) -> Option<Arc<AudioBuf>> {
    let sub = p.timelines.iter().find(|t| Some(t.id) == m.compound_timeline)?;
    if depth > 3 || !sub.audio.iter().any(|t| !t.clips.is_empty()) {
        return None;
    }
    // everything inside has to be there first
    let mut inner = vec![];
    for c in sub.audio.iter().flat_map(|t| &t.clips) {
        let im = p.media(c.media)?;
        if im.kind == MediaKind::Compound {
            inner.push(p.timelines.iter().find(|t| Some(t.id) == im.compound_timeline).map(|t| key_of(&t.audio)));
        }
        if !im.has_audio {
            continue;
        }
        if im.kind == MediaKind::Compound {
            let b = compound_buf(p, im, cache, block, depth + 1);
            if b.is_none() && !block {
                return None;
            }
        } else if block {
            load(im, cache);
        } else if cache.get(im).is_none() && !cache.failed(im.id) {
            return None;
        }
    }
    let key = key_of(&(&sub.audio, sub.master_db, &sub.ext.master_fx, p.fps(), p.ext.mono_master, inner));
    let id = m.id;
    if let Some(b) = cache.derived(key) {
        cache.set(id, b.clone());
        return Some(b);
    }
    let work = {
        // the background thread gets its own copy (without pictures and grades it would not need)
        let mut q = Project::new("");
        q.settings = p.settings.clone();
        q.media = p.media.clone();
        q.ext.mono_master = p.ext.mono_master;
        q.timelines = p.timelines.clone();
        let sub = sub.clone();
        move |cache: &AudioCache| {
            let end = sub.audio.iter().flat_map(|t| &t.clips).map(|c| c.end()).max().unwrap_or(0);
            make_audio_buf(mix_with(&q, &sub, cache, 0, end, &|| false, depth + 1))
        }
    };
    if block {
        let b = Arc::new(work(cache));
        cache.insert_derived(key, b.clone());
        cache.set(id, b.clone());
        return Some(b);
    }
    cache.derive(key, Box::new(work));
    None
}

fn load(m: &MediaItem, cache: &AudioCache) {
    if m.has_audio && m.kind != MediaKind::Compound && cache.bufs.lock().unwrap().get(&m.id).and_then(|b| b.clone()).is_none() {
        if let Some(b) = decode_audio(&m.path) {
            cache.insert(m.id, b);
        }
    }
}

/// load and prepare every sound of a timeline (blocking, for exports)
pub fn load_all(p: &Project, tl: &Timeline, cache: &AudioCache, depth: u32) {
    for c in tl.audio.iter().flat_map(|t| &t.clips) {
        if let Some(m) = p.media(c.media) {
            load(m, cache);
        }
    }
    let _ = Mixer::build(p, tl, cache, true, depth);
}

impl Mixer {
    pub fn from_timeline(p: &Project, tl: &Timeline, cache: &AudioCache) -> Mixer {
        Self::build(p, tl, cache, false, 0)
    }

    /// `block`: wait for stretched and nested sounds instead of using them later
    pub fn build(p: &Project, tl: &Timeline, cache: &AudioCache, block: bool, depth: u32) -> Mixer {
        let fps = p.fps();
        let spf = SR as f64 / fps;
        let mut segs = vec![];
        let mut tracks = vec![];
        for (ti, t) in tl.audio.iter().enumerate() {
            tracks.push(TrackMix::new(t));
            let mut order: Vec<&Clip> = t.clips.iter().collect();
            order.sort_by_key(|c| c.start);
            for (ci, c) in order.iter().enumerate() {
                if !c.enabled {
                    continue;
                }
                let Some(m) = p.media(c.media) else { continue };
                let buf = if m.kind == MediaKind::Compound {
                    if !m.has_audio {
                        continue;
                    }
                    compound_buf(p, m, cache, block, depth)
                } else {
                    cache.get(m)
                };
                let Some(buf) = buf else { continue };
                // cross-fade: the outgoing clip plays on under the incoming one
                let prev = ci.checked_sub(1).map(|i| order[i]).filter(|q| q.end() == c.start && q.enabled);
                let next = order.get(ci + 1).filter(|n| n.start == c.end() && n.enabled);
                let tin = c.transition_in.as_ref().map(|t| t.frames).unwrap_or(0);
                let tout = next.and_then(|n| n.transition_in.as_ref()).map(|t| t.frames).unwrap_or(0);
                let own_out = if tout > 0 { 0 } else { c.transition_out.as_ref().map(|t| t.frames).unwrap_or(0) };
                let len = c.duration + tout;
                let ramp = c.is_animated(KeyParam::Speed);
                let mut seg = Seg {
                    buf: buf.clone(),
                    track: ti,
                    start: c.start as f64 * spf,
                    len: len as f64 * spf,
                    src_off: c.source_in * SR as f64,
                    speed: if c.freeze { 0.0 } else { c.speed },
                    reverse: c.reverse,
                    gain: db_to_gain(c.volume_db),
                    pan: c.pan,
                    fade_in: c.fade_in.max(if prev.is_none() { tin } else { 0 }) as f64 * spf,
                    fade_out: if tout > 0 { 0.0 } else { c.fade_out.max(own_out) as f64 * spf },
                    env: c.keys_of(KeyParam::Volume).iter().map(|k| (k.frame as f64 * spf, k.value, k.ease)).collect(),
                    xf_in: if prev.is_some() { tin as f64 * spf } else { 0.0 },
                    xf_out: tout as f64 * spf,
                    ramp: ramp.then(|| ((0..=len + 1).map(|f| c.src_offset(f as f64, fps) * SR as f64).collect(), spf)),
                    chan: c.audio_channel,
                };
                let own_len = c.source_len(fps) * SR as f64;
                if !c.freeze && !c.ext.tape_pitch && (ramp || (c.speed - 1.0).abs() > 1e-4) {
                    // same pitch at a different speed
                    let table: Vec<f64> = (0..=len + 1).map(|f| c.src_offset(f as f64, fps) * SR as f64).collect();
                    let key = key_of(&("stretch", c.media, m.duration, c.source_in, c.reverse, &table));
                    let frames = (len as f64 * spf) as usize;
                    let (off, rev, src) = (c.source_in * SR as f64, c.reverse, buf);
                    let work = move |_: &AudioCache| {
                        let at = |o: f64| {
                            let f = (o / spf).max(0.0);
                            let i = (f as usize).min(table.len() - 2);
                            table[i] + (table[i + 1] - table[i]) * (f - i as f64)
                        };
                        if rev {
                            // turn the used piece around, then stretch it forwards
                            let end = ((off + own_len) as i64).max(0);
                            let n = (at(frames as f64) as i64 + 4800).max(1);
                            let mut b = Vec::with_capacity(n as usize * 2);
                            for i in 0..n {
                                let k = end - 1 - i;
                                let ok = k >= 0 && (k as usize) < src.frames();
                                for c in 0..2 {
                                    b.push(if ok { src.samples[k as usize * 2 + c] } else { 0 });
                                }
                            }
                            make_audio_buf(stretch(&b, frames, &at))
                        } else {
                            make_audio_buf(stretch(&src.samples, frames, &|o| off + at(o)))
                        }
                    };
                    let done = match cache.derived(key) {
                        Some(b) => Some(b),
                        None if block => {
                            let b = Arc::new(work(cache));
                            cache.insert_derived(key, b.clone());
                            Some(b)
                        }
                        None => {
                            cache.derive(key, Box::new(work));
                            None
                        }
                    };
                    if let Some(b) = done {
                        seg.buf = b;
                        seg.src_off = 0.0;
                        seg.speed = 1.0;
                        seg.reverse = false;
                        seg.ramp = None;
                    }
                } else if c.reverse {
                    // position counts from the end of the clip itself, not of the cross-fade
                    seg.src_off += own_len - seg.len * seg.speed;
                }
                segs.push(seg);
            }
        }
        let mut racks = None;
        if block {
            let mut m = HashMap::new();
            for c in tl.audio.iter().flat_map(|t| &t.ext.fx.vst).chain(&tl.ext.master_fx.vst).filter(|c| c.on) {
                match crate::vst::private(c, &|| false) {
                    Ok(h) => {
                        m.insert(c.uid, Arc::new(h));
                    }
                    Err(e) => crate::vst::problem(&c.name, &e),
                }
            }
            racks = Some(m);
        }
        Mixer {
            racks,
            delays: vec![],
            segs,
            meters: vec![[0.0; 2]; tracks.len()],
            tracks,
            master_gain: db_to_gain(tl.master_db),
            master_meter: [0.0; 2],
            loud: Loudness::default(),
            master_fx: tl.ext.master_fx.clone(),
            master_state: FxState::default(),
            mono: p.ext.mono_master,
        }
    }

    pub fn single(buf: Arc<AudioBuf>, src_off_samples: f64) -> Mixer {
        Mixer {
            segs: vec![Seg {
                len: buf.frames() as f64,
                buf,
                track: 0,
                start: 0.0,
                src_off: src_off_samples,
                speed: 1.0,
                reverse: false,
                gain: 1.0,
                pan: 0.0,
                fade_in: 0.0,
                fade_out: 0.0,
                env: vec![],
                xf_in: 0.0,
                xf_out: 0.0,
                ramp: None,
                chan: 0,
            }],
            tracks: vec![TrackMix::new(&Track::new(0, TrackKind::Audio, 0))],
            meters: vec![[0.0; 2]],
            master_gain: 1.0,
            master_meter: [0.0; 2],
            loud: Loudness::default(),
            master_fx: AudioFx::default(),
            master_state: FxState::default(),
            mono: false,
            racks: None,
            delays: vec![],
        }
    }

    /// update track parameters without rebuilding segments (live mixer changes)
    pub fn update_params(&mut self, tl: &Timeline) {
        for (ti, t) in tl.audio.iter().enumerate() {
            if let Some(m) = self.tracks.get_mut(ti) {
                m.gain = db_to_gain(t.volume_db);
                m.pan = t.pan;
                m.mute = t.mute;
                m.solo = t.solo;
                m.eq = t.eq.clone();
                m.dynamics = t.dynamics.clone();
                m.routed = !t.ext.unrouted;
                if m.fx != t.ext.fx {
                    m.fx = t.ext.fx.clone();
                }
            }
        }
        self.master_gain = db_to_gain(tl.master_db);
        if self.master_fx != tl.ext.master_fx {
            self.master_fx = tl.ext.master_fx.clone();
        }
    }

    /// Render `out.len()/2` stereo frames starting at timeline sample `pos`, advancing `step` timeline samples per frame.
    fn plugins(&self, fx: &AudioFx, b: &mut [f32]) {
        for c in fx.vst.iter().filter(|c| c.on) {
            match &self.racks {
                Some(r) => {
                    if let Some(Err(e)) = r.get(&c.uid).map(|h| h.0.run_sure(b)) {
                        crate::vst::problem(&c.name, &e);
                    }
                }
                None => {
                    if let Some(h) = crate::vst::get(c.uid) {
                        h.run(b);
                    }
                }
            }
        }
    }
    /// how much later the effects of a strip let the sound out (samples)
    fn lateness(&self, fx: &AudioFx) -> usize {
        fx.vst.iter().filter(|c| c.on).map(|c| match &self.racks {
            Some(r) => r.get(&c.uid).map_or(0, |h| h.0.latency()),
            None => crate::vst::get(c.uid).map_or(0, |h| h.latency()),
        }).sum::<usize>().min(48000)
    }
    /// of the whole mix
    pub fn delay(&self) -> usize {
        self.tracks.iter().map(|t| self.lateness(&t.fx)).max().unwrap_or(0) + self.lateness(&self.master_fx)
    }
    pub fn render(&mut self, pos: f64, step: f64, out: &mut [f32], sr: f32) {
        let frames = out.len() / 2;
        let any_solo = self.tracks.iter().any(|t| t.solo);
        for t in self.tracks.iter_mut() {
            let key = (t.eq.low_db, t.eq.mid_db, t.eq.high_db, sr);
            if t.eq_key != key {
                t.filters = [Biquad::shelf(true, 200.0, t.eq.low_db, sr), Biquad::peak(1000.0, t.eq.mid_db, 0.8, sr), Biquad::shelf(false, 5000.0, t.eq.high_db, sr)];
                t.eq_key = key;
            }
            if !t.fx.is_off() {
                t.state.prepare(&t.fx, sr);
            }
        }
        let master_on = !self.master_fx.is_off();
        if master_on {
            self.master_state.prepare(&self.master_fx, sr);
        }
        for m in self.meters.iter_mut() {
            *m = [m[0] * 0.85, m[1] * 0.85];
        }
        self.master_meter = [self.master_meter[0] * 0.85, self.master_meter[1] * 0.85];
        let end = pos + step * frames as f64;
        let (lo, hi) = (pos.min(end), pos.max(end));
        let active: Vec<usize> = self.segs.iter().enumerate().filter(|(_, s)| s.start < hi + 1.0 && s.start + s.len > lo - 1.0).map(|(i, _)| i).collect();
        let mut track_buf = vec![[0f32; 2]; self.tracks.len()];
        // sound of the tracks before their faders
        let mut lanes = vec![vec![0f32; frames * 2]; self.tracks.len()];
        for i in 0..frames {
            let t = pos + step * i as f64;
            for tb in track_buf.iter_mut() {
                *tb = [0.0, 0.0];
            }
            for &si in &active {
                let s = &self.segs[si];
                let rel = t - s.start;
                if rel < 0.0 || rel >= s.len {
                    continue;
                }
                let off = match &s.ramp {
                    Some((t, spf)) => {
                        let f = rel / spf;
                        let k = (f as usize).min(t.len() - 2);
                        t[k] + (t[k + 1] - t[k]) * (f - k as f64)
                    }
                    None => rel * s.speed,
                };
                let srcpos = if s.reverse {
                    let total = s.ramp.as_ref().map(|(t, _)| t[t.len() - 2]).unwrap_or(s.len * s.speed);
                    s.src_off + total - off
                } else {
                    s.src_off + off
                };
                let base = srcpos.floor();
                let idx = base as i64;
                let n = s.buf.frames() as i64;
                if idx < 0 || idx >= n {
                    continue;
                }
                let fr = (srcpos - base) as f32;
                let smp = |i: i64, c: usize| if i < 0 || i >= n { 0.0 } else { s.buf.samples[i as usize * 2 + c] as f32 / 32768.0 };
                let get = |c: usize| {
                    if fr < 1e-4 {
                        return smp(idx, c);
                    }
                    // cubic interpolation between the samples
                    let (a, b, d, e) = (smp(idx - 1, c), smp(idx, c), smp(idx + 1, c), smp(idx + 2, c));
                    let c1 = 0.5 * (d - a);
                    let c2 = a - 2.5 * b + 2.0 * d - 0.5 * e;
                    let c3 = 0.5 * (e - a) + 1.5 * (b - d);
                    ((c3 * fr + c2) * fr + c1) * fr + b
                };
                let mut l = get(0);
                let mut r = get(1);
                match s.chan {
                    1 => r = l,
                    2 => l = r,
                    _ => {}
                }
                let mut g = if s.env.is_empty() { s.gain } else { db_to_gain(env_db(&s.env, rel)) };
                if s.fade_in > 0.0 && rel < s.fade_in {
                    g *= (rel / s.fade_in) as f32;
                }
                if s.fade_out > 0.0 && rel > s.len - s.fade_out {
                    g *= ((s.len - rel) / s.fade_out) as f32;
                }
                if s.xf_in > 0.0 && rel < s.xf_in {
                    g *= ((rel / s.xf_in) as f32 * std::f32::consts::FRAC_PI_2).sin();
                }
                if s.xf_out > 0.0 && rel > s.len - s.xf_out {
                    g *= (((s.len - rel) / s.xf_out) as f32 * std::f32::consts::FRAC_PI_2).sin();
                }
                let pl = (1.0 - s.pan).min(1.0);
                let pr = (1.0 + s.pan).min(1.0);
                track_buf[s.track][0] += l * g * pl;
                track_buf[s.track][1] += r * g * pr;
            }
            for ti in 0..self.tracks.len() {
                let side = self.tracks[ti].fx.duck_by.filter(|d| *d != ti).and_then(|d| self.tracks.get(d)).map(|t| if t.mute { 0.0 } else { t.level }).unwrap_or(0.0);
                let tm = &mut self.tracks[ti];
                let mut l = track_buf[ti][0];
                let mut r = track_buf[ti][1];
                if tm.eq.enabled {
                    for f in tm.filters.iter_mut() {
                        l = f.run(0, l);
                        r = f.run(1, r);
                    }
                }
                if tm.dynamics.enabled {
                    let lvl = l.abs().max(r.abs());
                    let coef = if lvl > tm.env { 0.01 } else { 0.0005 };
                    tm.env += (lvl - tm.env) * coef;
                    let db = gain_to_db(tm.env);
                    let over = db - tm.dynamics.threshold_db;
                    let red = if over > 0.0 { over - over / tm.dynamics.ratio.max(1.0) } else { 0.0 };
                    let g = db_to_gain(-red + tm.dynamics.makeup_db);
                    l *= g;
                    r *= g;
                }
                if !tm.fx.is_off() {
                    let TrackMix { fx, state, .. } = tm;
                    state.run(fx, &mut l, &mut r, side, sr);
                }
                tm.level = l.abs().max(r.abs()).max(tm.level * 0.9998);
                lanes[ti][i * 2] = l;
                lanes[ti][i * 2 + 1] = r;
            }
        }
        // effects of other makers work on whole blocks
        let late: Vec<usize> = self.tracks.iter().map(|t| self.lateness(&t.fx)).collect();
        let most = late.iter().copied().max().unwrap_or(0);
        for (ti, lane) in lanes.iter_mut().enumerate() {
            self.plugins(&self.tracks[ti].fx, lane);
        }
        if most > 0 || self.delays.iter().any(|d| !d.is_empty()) {
            self.delays.resize_with(self.tracks.len(), Default::default);
            for (ti, lane) in lanes.iter_mut().enumerate() {
                let d = &mut self.delays[ti];
                while d.len() > most - late[ti] {
                    d.pop_front();
                }
                while d.len() < most - late[ti] {
                    d.push_front([0.0; 2]);
                }
                if !d.is_empty() {
                    for f in lane.chunks_exact_mut(2) {
                        d.push_back([f[0], f[1]]);
                        let o = d.pop_front().unwrap_or_default();
                        f.copy_from_slice(&o);
                    }
                }
            }
        }
        out.fill(0.0);
        for (ti, lane) in lanes.iter().enumerate() {
            let tm = &self.tracks[ti];
            let audible = !tm.mute && (!any_solo || tm.solo) && tm.routed;
            let (gl, gr) = (tm.gain * (1.0 - tm.pan).min(1.0), tm.gain * (1.0 + tm.pan).min(1.0));
            let mut peak = self.meters.get(ti).copied().unwrap_or_default();
            for (o, f) in out.chunks_exact_mut(2).zip(lane.chunks_exact(2)) {
                let (l, r) = (f[0] * gl, f[1] * gr);
                peak = [peak[0].max(l.abs()), peak[1].max(r.abs())];
                if audible {
                    o[0] += l;
                    o[1] += r;
                }
            }
            if let Some(m) = self.meters.get_mut(ti) {
                *m = peak;
            }
        }
        for f in out.chunks_exact_mut(2) {
            let (mut ml, mut mr) = (f[0] * self.master_gain, f[1] * self.master_gain);
            if master_on {
                self.master_state.run(&self.master_fx, &mut ml, &mut mr, 0.0, sr);
            }
            (f[0], f[1]) = (ml, mr);
        }
        self.plugins(&self.master_fx, out);
        for f in out.chunks_exact_mut(2) {
            if self.mono {
                let m = (f[0] + f[1]) * 0.5;
                (f[0], f[1]) = (m, m);
            }
            self.master_meter[0] = self.master_meter[0].max(f[0].abs());
            self.master_meter[1] = self.master_meter[1].max(f[1].abs());
            self.loud.push(f[0], f[1], sr);
        }
    }
}

pub struct EngineShared {
    pub mixer: Mixer,
    pub playing: bool,
    pub pos: f64,
    pub rate: f64,
    pub end: f64,
    pub loop_range: Option<(f64, f64)>,
    pub device_sr: f32,
    /// monitoring: dim (-20 dB), mono, mute
    pub dim: bool,
    pub mono_mon: bool,
    pub mute_mon: bool,
    /// test tone (frequency Hz, level dBFS); phase kept by the callback
    pub tone: Option<(f32, f32)>,
    pub tone_phase: f32,
}

pub struct AudioEngine {
    pub shared: Arc<Mutex<EngineShared>>,
    _stream: Option<cpal::Stream>,
    pub device_name: String,
    pub ok: bool,
}

impl AudioEngine {
    pub fn new(enable: bool) -> AudioEngine {
        Self::with_device(enable, "")
    }
    /// names of all output devices
    pub fn output_devices() -> Vec<String> {
        cpal::default_host().output_devices().map(|d| d.filter_map(|x| x.name().ok()).collect()).unwrap_or_default()
    }
    pub fn input_devices() -> Vec<String> {
        cpal::default_host().input_devices().map(|d| d.filter_map(|x| x.name().ok()).collect()).unwrap_or_default()
    }
    pub fn with_device(enable: bool, device: &str) -> AudioEngine {
        let shared = Arc::new(Mutex::new(EngineShared {
            mixer: Mixer::default(),
            playing: false,
            pos: 0.0,
            rate: 1.0,
            end: f64::MAX,
            loop_range: None,
            device_sr: 48000.0,
            dim: false,
            mono_mon: false,
            mute_mon: false,
            tone: None,
            tone_phase: 0.0,
        }));
        if !enable {
            return AudioEngine { shared, _stream: None, device_name: "Aus".into(), ok: false };
        }
        let host = cpal::default_host();
        let chosen = if device.is_empty() { None } else { host.output_devices().ok().and_then(|mut d| d.find(|x| x.name().ok().as_deref() == Some(device))) };
        let Some(dev) = chosen.or_else(|| host.default_output_device()) else {
            return AudioEngine { shared, _stream: None, device_name: "Kein Ausgabegerät".into(), ok: false };
        };
        let name = dev.name().unwrap_or_else(|_| "Ausgabe".into());
        let Ok(cfg) = dev.default_output_config() else {
            return AudioEngine { shared, _stream: None, device_name: name, ok: false };
        };
        let channels = cfg.channels() as usize;
        let sr = cfg.sample_rate().0 as f32;
        shared.lock().unwrap().device_sr = sr;
        let sh = shared.clone();
        let mut tmp: Vec<f32> = vec![];
        let stream = dev.build_output_stream(
            &cfg.config(),
            move |data: &mut [f32], _| {
                let frames = data.len() / channels.max(1);
                tmp.resize(frames * 2, 0.0);
                let mut s = sh.lock().unwrap();
                if s.playing && s.rate.abs() <= 4.0 {
                    let step = s.rate * SR as f64 / sr as f64;
                    let pos = s.pos;
                    s.mixer.render(pos, step, &mut tmp, sr);
                    s.pos += step * frames as f64;
                    if let Some((a, b)) = s.loop_range {
                        if s.pos >= b {
                            s.pos = a;
                        }
                    }
                } else {
                    for v in tmp.iter_mut() {
                        *v = 0.0;
                    }
                    if s.playing {
                        let step = s.rate * SR as f64 / sr as f64;
                        s.pos += step * frames as f64;
                    }
                    for m in s.mixer.meters.iter_mut() {
                        *m = [m[0] * 0.8, m[1] * 0.8];
                    }
                    s.mixer.master_meter = [s.mixer.master_meter[0] * 0.8, s.mixer.master_meter[1] * 0.8];
                }
                if s.pos < 0.0 {
                    s.pos = 0.0;
                }
                if let Some((f, db)) = s.tone {
                    let g = db_to_gain(db);
                    let mut ph = s.tone_phase;
                    let inc = std::f32::consts::TAU * f / sr;
                    for i in 0..frames {
                        let v = ph.sin() * g;
                        tmp[i * 2] = v;
                        tmp[i * 2 + 1] = v;
                        ph = (ph + inc) % std::f32::consts::TAU;
                    }
                    s.tone_phase = ph;
                }
                let (dim, mono, mute) = (s.dim, s.mono_mon, s.mute_mon);
                drop(s);
                for i in 0..frames {
                    if mono {
                        let m = (tmp[i * 2] + tmp[i * 2 + 1]) * 0.5;
                        tmp[i * 2] = m;
                        tmp[i * 2 + 1] = m;
                    }
                    let g = if mute { 0.0 } else if dim { 0.1 } else { 1.0 };
                    tmp[i * 2] *= g;
                    tmp[i * 2 + 1] *= g;
                }
                for f in 0..frames {
                    for c in 0..channels {
                        data[f * channels + c] = tmp[f * 2 + (c.min(1))].clamp(-1.0, 1.0);
                    }
                }
            },
            |_| {},
            None,
        );
        match stream {
            Ok(st) => {
                let _ = st.play();
                AudioEngine { shared, _stream: Some(st), device_name: name, ok: true }
            }
            Err(_) => AudioEngine { shared, _stream: None, device_name: name, ok: false },
        }
    }
}

/// Offline mix of a timeline range to interleaved i16 stereo @48k
pub fn mix_offline(p: &Project, tl: &Timeline, cache: &AudioCache, from_frame: i64, to_frame: i64, cancel: &dyn Fn() -> bool) -> Vec<i16> {
    mix_with(p, tl, cache, from_frame, to_frame, cancel, 0)
}

fn mix_with(p: &Project, tl: &Timeline, cache: &AudioCache, from_frame: i64, to_frame: i64, cancel: &dyn Fn() -> bool, depth: u32) -> Vec<i16> {
    let mut mixer = Mixer::build(p, tl, cache, true, depth);
    let spf = SR as f64 / p.fps();
    let start = from_frame as f64 * spf;
    let total = ((to_frame - from_frame) as f64 * spf) as usize;
    let mut out = Vec::with_capacity(total * 2);
    let mut buf = vec![0f32; 4096 * 2];
    let mut done = 0usize;
    // effects that need their time: their silence at the beginning is left out
    let mut skip = mixer.delay();
    let total = total + skip;
    while done < total {
        if cancel() {
            break;
        }
        let n = (total - done).min(4096);
        mixer.render(start + done as f64, 1.0, &mut buf[..n * 2], SR as f32);
        let cut = skip.min(n);
        skip -= cut;
        for v in &buf[cut * 2..n * 2] {
            out.push((v.clamp(-1.0, 1.0) * 32767.0).round() as i16);
        }
        done += n;
    }
    out
}

// ------------------------------------------------------------------ recorder

pub struct Recorder {
    pub samples: Arc<Mutex<Vec<f32>>>,
    pub sr: u32,
    pub channels: u16,
    _stream: Option<cpal::Stream>,
    pub level: Arc<Mutex<f32>>,
}

impl Recorder {
    pub fn start(device: &str) -> Result<Recorder, String> {
        if crate::dlg::headless() {
            return Err("Kein Mikrofon/Eingang gefunden".into());
        }
        let host = cpal::default_host();
        let chosen = if device.is_empty() { None } else { host.input_devices().ok().and_then(|mut d| d.find(|x| x.name().ok().as_deref() == Some(device))) };
        let dev = chosen.or_else(|| host.default_input_device()).ok_or("Kein Mikrofon/Eingang gefunden")?;
        let cfg = dev.default_input_config().map_err(|e| e.to_string())?;
        let sr = cfg.sample_rate().0;
        let channels = cfg.channels();
        let samples = Arc::new(Mutex::new(Vec::new()));
        let level = Arc::new(Mutex::new(0.0f32));
        let s2 = samples.clone();
        let l2 = level.clone();
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => dev.build_input_stream(
                &cfg.config(),
                move |d: &[f32], _| {
                    let mut pk = 0.0f32;
                    for v in d {
                        pk = pk.max(v.abs());
                    }
                    *l2.lock().unwrap() = pk;
                    s2.lock().unwrap().extend_from_slice(d);
                },
                |_| {},
                None,
            ),
            cpal::SampleFormat::I16 => dev.build_input_stream(
                &cfg.config(),
                move |d: &[i16], _| {
                    let mut v = s2.lock().unwrap();
                    let mut pk = 0.0f32;
                    for s in d {
                        let f = *s as f32 / 32768.0;
                        pk = pk.max(f.abs());
                        v.push(f);
                    }
                    *l2.lock().unwrap() = pk;
                },
                |_| {},
                None,
            ),
            _ => return Err("Eingabeformat wird nicht unterstützt".into()),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Recorder { samples, sr, channels, _stream: Some(stream), level })
    }

    /// stop and return stereo i16 @48k
    pub fn finish(mut self) -> Vec<i16> {
        self._stream = None;
        let raw = self.samples.lock().unwrap().clone();
        let ch = self.channels.max(1) as usize;
        let frames = raw.len() / ch;
        let ratio = self.sr as f64 / SR as f64;
        let out_frames = (frames as f64 / ratio) as usize;
        let mut out = Vec::with_capacity(out_frames * 2);
        for i in 0..out_frames {
            let si = ((i as f64 * ratio) as usize).min(frames.saturating_sub(1));
            let l = raw[si * ch];
            let r = if ch > 1 { raw[si * ch + 1] } else { l };
            out.push((l.clamp(-1.0, 1.0) * 32767.0) as i16);
            out.push((r.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
        out
    }
}

/// interpolate a volume envelope (dB) at relative sample position
pub fn env_db(env: &[(f64, f32, bool)], rel: f64) -> f32 {
    if rel <= env[0].0 {
        return env[0].1;
    }
    for w in env.windows(2) {
        if rel <= w[1].0 {
            let span = (w[1].0 - w[0].0).max(1.0);
            let mut t = ((rel - w[0].0) / span).clamp(0.0, 1.0) as f32;
            if w[0].2 || w[1].2 {
                t = t * t * (3.0 - 2.0 * t);
            }
            return w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    env[env.len() - 1].1
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(f: f32, secs: f32, amp: f32) -> AudioBuf {
        make_audio_buf((0..(48000.0 * secs) as usize).flat_map(|i| [((std::f32::consts::TAU * f * i as f32 / 48000.0).sin() * amp * 32767.0) as i16; 2]).collect())
    }
    /// project with one 1 kHz tone on A1 (4 s)
    fn project() -> (Project, Arc<AudioCache>, Id) {
        let mut p = Project::new("Test");
        let mut m = MediaItem::blank("Ton", MediaKind::Audio);
        m.id = p.id();
        m.has_audio = true;
        m.duration = 4.0;
        let cache = AudioCache::new();
        cache.insert(m.id, tone(1000.0, 4.0, 0.5));
        p.media.push(m.clone());
        let c = crate::edit_ops::new_clip(&mut p, &m, 0, 100, 0.0);
        let id = c.id;
        let tl = p.timeline_mut().unwrap();
        if tl.audio.is_empty() {
            tl.audio.push(Track::new(99, TrackKind::Audio, 0));
        }
        tl.audio[0].clips.push(c);
        (p, cache, id)
    }
    fn rms(x: &[i16]) -> f32 {
        (x.iter().map(|v| (*v as f32 / 32767.0).powi(2)).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }
    fn hz(x: &[i16]) -> f32 {
        let l: Vec<i16> = x.chunks(2).map(|c| c[0]).collect();
        l.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() as f32 / (l.len() as f32 / 48000.0)
    }
    #[test]
    fn nested_timelines_are_audible() {
        let (mut p, cache, _) = project();
        let direct = mix_offline(&p, p.timeline().unwrap(), &cache, 0, 100, &|| false);
        let sub = p.current_timeline;
        let mut m = MediaItem::blank("Verschachtelt", MediaKind::Compound);
        m.id = p.id();
        m.has_audio = true;
        m.compound_timeline = Some(sub);
        m.duration = 4.0;
        p.media.push(m.clone());
        let c = crate::edit_ops::new_clip(&mut p, &m, 10, 50, 1.0);
        let id = p.new_timeline("Aussen");
        p.timelines.iter_mut().find(|t| t.id == id).unwrap().audio[0].clips.push(c);
        p.current_timeline = id;
        let out = mix_offline(&p, p.timeline().unwrap(), &cache, 0, 70, &|| false);
        assert!(rms(&out[..10 * 1920 * 2 - 10]) < 1e-4);
        assert!((rms(&out[12 * 1920 * 2..50 * 1920 * 2]) - rms(&direct[..60000])).abs() < 0.01);
        assert!((hz(&out[12 * 1920 * 2..50 * 1920 * 2]) - 1000.0).abs() < 5.0);
    }
    #[test]
    fn speed_keeps_the_pitch_unless_tape() {
        let (mut p, cache, id) = project();
        {
            let c = p.timeline_mut().unwrap().clip_mut(id).unwrap();
            c.speed = 2.0;
            c.duration = 50;
        }
        let o = mix_offline(&p, p.timeline().unwrap(), &cache, 0, 50, &|| false);
        let mid = &o[9600..o.len() - 9600];
        assert!((hz(mid) - 1000.0).abs() < 15.0, "{}", hz(mid));
        p.timeline_mut().unwrap().clip_mut(id).unwrap().ext.tape_pitch = true;
        let o = mix_offline(&p, p.timeline().unwrap(), &cache, 0, 50, &|| false);
        assert!((hz(&o[9600..o.len() - 9600]) - 2000.0).abs() < 15.0);
        // backwards
        {
            let c = p.timeline_mut().unwrap().clip_mut(id).unwrap();
            c.reverse = true;
            c.ext.tape_pitch = false;
        }
        let o = mix_offline(&p, p.timeline().unwrap(), &cache, 0, 50, &|| false);
        assert!(rms(&o[9600..o.len() - 9600]) > 0.3);
    }
    #[test]
    fn crossfade_overlaps_both_clips() {
        let (mut p, cache, id) = project();
        let m = p.media[0].clone();
        let mut c2 = crate::edit_ops::new_clip(&mut p, &m, 50, 50, 0.0);
        c2.transition_in = Some(Transition { kind: TransitionKind::AudioCrossfade, frames: 20 });
        let tl = p.timeline_mut().unwrap();
        tl.clip_mut(id).unwrap().duration = 50;
        tl.audio[0].clips.push(c2);
        let o = mix_offline(&p, p.timeline().unwrap(), &cache, 0, 100, &|| false);
        // both clips carry the same tone in phase: louder in the middle of the cross-fade, never a hole
        for f in 45..80 {
            assert!(rms(&o[f * 3840..(f + 1) * 3840]) > 0.3, "Loch bei Bild {f}");
        }
        assert!(rms(&o[60 * 3840..61 * 3840]) > 0.45);
    }
}
