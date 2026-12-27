//! Audio mixing (shared by playback and export), playback engine, recorder.
use crate::media::{AudioBuf, AudioCache, SR};
use crate::model::*;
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
    /// 0 stereo, 1 left channel on both sides, 2 right channel on both sides
    pub chan: u32,
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z: [[f32; 2]; 2],
}
impl Biquad {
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
    fn peak(f0: f32, db: f32, q: f32, sr: f32) -> Self {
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
    fn run(&mut self, ch: usize, x: f32) -> f32 {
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
    pub loudness_acc: f64,
    pub loudness_n: f64,
    /// master bus format mono
    pub mono: bool,
}

impl Mixer {
    pub fn from_timeline(p: &Project, tl: &Timeline, cache: &AudioCache) -> Mixer {
        let fps = p.fps();
        let spf = SR as f64 / fps;
        let mut segs = vec![];
        let mut tracks = vec![];
        for (ti, t) in tl.audio.iter().enumerate() {
            tracks.push(TrackMix {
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
            });
            for c in &t.clips {
                if !c.enabled {
                    continue;
                }
                let Some(m) = p.media(c.media) else { continue };
                let buf = if m.kind == MediaKind::Compound { None } else { cache.get(m) };
                let Some(buf) = buf else { continue };
                segs.push(Seg {
                    buf,
                    track: ti,
                    start: c.start as f64 * spf,
                    len: c.duration as f64 * spf,
                    src_off: c.source_in * SR as f64,
                    speed: if c.freeze { 0.0 } else { c.speed },
                    reverse: c.reverse,
                    gain: db_to_gain(c.volume_db),
                    pan: c.pan,
                    fade_in: c.fade_in as f64 * spf,
                    fade_out: c.fade_out as f64 * spf,
                    env: c.keys_of(KeyParam::Volume).iter().map(|k| (k.frame as f64 * spf, k.value, k.ease)).collect(),
                    chan: c.audio_channel,
                });
            }
        }
        Mixer {
            segs,
            meters: vec![[0.0; 2]; tracks.len()],
            tracks,
            master_gain: db_to_gain(tl.master_db),
            master_meter: [0.0; 2],
            loudness_acc: 0.0,
            loudness_n: 0.0,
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
                chan: 0,
            }],
            tracks: vec![TrackMix {
                gain: 1.0,
                pan: 0.0,
                mute: false,
                solo: false,
                eq: Eq3::default(),
                dynamics: Dynamics::default(),
                routed: true,
                filters: [Biquad::default(); 3],
                eq_key: (f32::NAN, 0.0, 0.0, 0.0),
                env: 0.0,
            }],
            meters: vec![[0.0; 2]],
            master_gain: 1.0,
            master_meter: [0.0; 2],
            loudness_acc: 0.0,
            loudness_n: 0.0,
            mono: false,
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
            }
        }
        self.master_gain = db_to_gain(tl.master_db);
    }

    /// Render `out.len()/2` stereo frames starting at timeline sample `pos`, advancing `step` timeline samples per frame.
    pub fn render(&mut self, pos: f64, step: f64, out: &mut [f32], sr: f32) {
        let frames = out.len() / 2;
        let any_solo = self.tracks.iter().any(|t| t.solo);
        for t in self.tracks.iter_mut() {
            let key = (t.eq.low_db, t.eq.mid_db, t.eq.high_db, sr);
            if t.eq_key != key {
                t.filters = [Biquad::shelf(true, 200.0, t.eq.low_db, sr), Biquad::peak(1000.0, t.eq.mid_db, 0.8, sr), Biquad::shelf(false, 5000.0, t.eq.high_db, sr)];
                t.eq_key = key;
            }
        }
        for m in self.meters.iter_mut() {
            *m = [m[0] * 0.85, m[1] * 0.85];
        }
        self.master_meter = [self.master_meter[0] * 0.85, self.master_meter[1] * 0.85];
        let end = pos + step * frames as f64;
        let (lo, hi) = (pos.min(end), pos.max(end));
        let active: Vec<usize> = self.segs.iter().enumerate().filter(|(_, s)| s.start < hi + 1.0 && s.start + s.len > lo - 1.0).map(|(i, _)| i).collect();
        let mut track_buf = vec![[0f32; 2]; self.tracks.len()];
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
                let srcpos = if s.reverse { s.src_off + (s.len - rel) * s.speed } else { s.src_off + rel * s.speed };
                let idx = srcpos as i64;
                let n = s.buf.frames() as i64;
                if idx < 0 || idx >= n {
                    continue;
                }
                let mut l = s.buf.samples[idx as usize * 2] as f32 / 32768.0;
                let mut r = s.buf.samples[idx as usize * 2 + 1] as f32 / 32768.0;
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
                let pl = (1.0 - s.pan).min(1.0);
                let pr = (1.0 + s.pan).min(1.0);
                track_buf[s.track][0] += l * g * pl;
                track_buf[s.track][1] += r * g * pr;
            }
            let mut ml = 0.0;
            let mut mr = 0.0;
            for (ti, tm) in self.tracks.iter_mut().enumerate() {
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
                let audible = !tm.mute && (!any_solo || tm.solo) && tm.routed;
                let pl = (1.0 - tm.pan).min(1.0);
                let pr = (1.0 + tm.pan).min(1.0);
                l *= tm.gain * pl;
                r *= tm.gain * pr;
                if let Some(m) = self.meters.get_mut(ti) {
                    m[0] = m[0].max(l.abs());
                    m[1] = m[1].max(r.abs());
                }
                if audible {
                    ml += l;
                    mr += r;
                }
            }
            ml *= self.master_gain;
            mr *= self.master_gain;
            if self.mono {
                let m = (ml + mr) * 0.5;
                ml = m;
                mr = m;
            }
            self.master_meter[0] = self.master_meter[0].max(ml.abs());
            self.master_meter[1] = self.master_meter[1].max(mr.abs());
            self.loudness_acc += ((ml * ml + mr * mr) / 2.0) as f64;
            self.loudness_n += 1.0;
            out[i * 2] = ml;
            out[i * 2 + 1] = mr;
        }
    }

    /// approximate integrated loudness (unweighted, LUFS-like)
    pub fn loudness(&self) -> f32 {
        if self.loudness_n < 1.0 {
            return -70.0;
        }
        let ms = self.loudness_acc / self.loudness_n;
        (-0.691 + 10.0 * ms.max(1e-10).log10()) as f32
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
    let mut mixer = Mixer::from_timeline(p, tl, cache);
    let spf = SR as f64 / p.fps();
    let start = from_frame as f64 * spf;
    let total = ((to_frame - from_frame) as f64 * spf) as usize;
    let mut out = Vec::with_capacity(total * 2);
    let mut buf = vec![0f32; 4096 * 2];
    let mut done = 0usize;
    while done < total {
        if cancel() {
            break;
        }
        let n = (total - done).min(4096);
        mixer.render(start + done as f64, 1.0, &mut buf[..n * 2], SR as f32);
        for v in &buf[..n * 2] {
            out.push((v.clamp(-1.0, 1.0) * 32767.0) as i16);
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
