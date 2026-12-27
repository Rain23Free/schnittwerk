//! Media access through the system's FFmpeg: probing, frame decoding (streaming,
//! one worker per clip), thumbnails and audio decoding.
use crate::model::{Id, MediaItem, MediaKind};
use std::collections::HashMap;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

impl Frame {
    pub fn new(w: usize, h: usize) -> Self {
        Frame { w, h, rgba: vec![0; w * h * 4] }
    }
}

pub fn ffmpeg_cmd(name: &str) -> Command {
    let mut c = Command::new(name);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c
}

pub fn ffmpeg_available() -> bool {
    ffmpeg_cmd("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub const VIDEO_EXT: &[&str] = &[
    "mp4", "mov", "mxf", "mkv", "avi", "m4v", "mts", "m2ts", "webm", "wmv", "mpg", "mpeg", "3gp", "braw", "r3d", "dv",
];
pub const AUDIO_EXT: &[&str] = &["wav", "mp3", "aac", "m4a", "flac", "ogg", "aif", "aiff", "wma", "opus"];
pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff", "bmp", "gif", "webp", "exr", "dpx"];

pub fn ext_of(path: &str) -> String {
    std::path::Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn is_media_file(path: &str) -> bool {
    let e = ext_of(path);
    VIDEO_EXT.contains(&e.as_str()) || AUDIO_EXT.contains(&e.as_str()) || IMAGE_EXT.contains(&e.as_str())
}

/// Probe a file and fill a MediaItem (id/bin set by caller)
pub fn probe(path: &str) -> Result<MediaItem, String> {
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.into());
    let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let ext = ext_of(path);
    let mut m = MediaItem {
        id: 0,
        name,
        path: path.into(),
        kind: MediaKind::Video,
        bin: 1,
        duration: 0.0,
        fps: 25.0,
        width: 0,
        height: 0,
        has_video: false,
        has_audio: false,
        audio_channels: 0,
        sample_rate: 0,
        codec: String::new(),
        audio_codec: String::new(),
        file_size,
        color: Default::default(),
        generator: None,
        title: None,
        mark_in: None,
        mark_out: None,
        markers: vec![],
        scene: String::new(),
        take: String::new(),
        comments: String::new(),
        keywords: String::new(),
        flagged: false,
        rating: 0,
        offline: false,
        ext: Default::default(),
        compound_timeline: None,
        multicam: false,
        proxy: None,
    };
    if IMAGE_EXT.contains(&ext.as_str()) && ext != "exr" && ext != "dpx" {
        if let Ok((w, h)) = image::image_dimensions(path) {
            m.kind = MediaKind::Image;
            m.width = w;
            m.height = h;
            m.has_video = true;
            m.duration = 5.0;
            m.codec = ext.to_uppercase();
            return Ok(m);
        }
    }
    let out = ffmpeg_cmd("ffprobe")
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", path])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("FFprobe nicht gefunden: {e}"))?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("Unlesbar: {e}"))?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    for s in &streams {
        let ct = s["codec_type"].as_str().unwrap_or("");
        if ct == "video" && !m.has_video {
            let disp = s["disposition"]["attached_pic"].as_i64().unwrap_or(0);
            if disp == 1 {
                continue;
            }
            m.has_video = true;
            m.width = s["width"].as_u64().unwrap_or(0) as u32;
            m.height = s["height"].as_u64().unwrap_or(0) as u32;
            m.codec = s["codec_name"].as_str().unwrap_or("").to_string();
            let fr = s["avg_frame_rate"].as_str().or(s["r_frame_rate"].as_str()).unwrap_or("25/1");
            let mut parts = fr.split('/');
            let a: f64 = parts.next().and_then(|x| x.parse().ok()).unwrap_or(25.0);
            let b: f64 = parts.next().and_then(|x| x.parse().ok()).unwrap_or(1.0);
            if b > 0.0 && a > 0.0 {
                m.fps = a / b;
            }
            if let Some(d) = s["duration"].as_str().and_then(|d| d.parse::<f64>().ok()) {
                m.duration = d;
            }
        } else if ct == "audio" && !m.has_audio {
            m.has_audio = true;
            m.audio_channels = s["channels"].as_u64().unwrap_or(2) as u32;
            m.sample_rate = s["sample_rate"].as_str().and_then(|x| x.parse().ok()).unwrap_or(48000);
            m.audio_codec = s["codec_name"].as_str().unwrap_or("").to_string();
            if m.duration == 0.0 {
                if let Some(d) = s["duration"].as_str().and_then(|d| d.parse::<f64>().ok()) {
                    m.duration = d;
                }
            }
        }
    }
    if let Some(d) = v["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()) {
        if d > 0.0 {
            m.duration = d;
        }
    }
    if !m.has_video && !m.has_audio {
        return Err("Keine Bild- oder Tonspur gefunden".into());
    }
    if !m.has_video {
        m.kind = MediaKind::Audio;
        m.fps = 25.0;
    } else if m.duration <= 0.0 || IMAGE_EXT.contains(&ext.as_str()) {
        m.kind = MediaKind::Image;
        m.duration = 5.0;
    }
    Ok(m)
}

pub fn load_image(path: &str, max_w: usize) -> Option<Frame> {
    let img = image::open(path).ok()?;
    let img = if img.width() as usize > max_w {
        let h = (img.height() as f64 * max_w as f64 / img.width() as f64).round() as u32;
        img.resize_exact(max_w as u32, h.max(1), image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some(Frame { w: rgba.width() as usize, h: rgba.height() as usize, rgba: rgba.into_raw() })
}

/// Compute an even decode size that fits (src_w, src_h) inside max_w x max_h
pub fn fit_size(src_w: u32, src_h: u32, max_w: usize, max_h: usize) -> (usize, usize) {
    if src_w == 0 || src_h == 0 {
        return (max_w.max(2), max_h.max(2));
    }
    let s = (max_w as f64 / src_w as f64).min(max_h as f64 / src_h as f64).min(1.0);
    let w = ((src_w as f64 * s) as usize / 2 * 2).max(2);
    let h = ((src_h as f64 * s) as usize / 2 * 2).max(2);
    (w, h)
}

/// Sequential decoder that keeps an ffmpeg process open and only restarts on seeks.
pub struct StreamDecoder {
    pub path: String,
    pub w: usize,
    pub h: usize,
    pub fps: f64,
    child: Option<Child>,
    next_t: f64,
    last: Option<(f64, Arc<Frame>)>,
}

impl StreamDecoder {
    pub fn new(path: &str, w: usize, h: usize, fps: f64) -> Self {
        StreamDecoder { path: path.into(), w, h, fps: if fps > 0.0 { fps } else { 25.0 }, child: None, next_t: 0.0, last: None }
    }
    fn start(&mut self, t: f64) {
        self.stop();
        let t = t.max(0.0);
        let child = ffmpeg_cmd("ffmpeg")
            .args(["-v", "quiet", "-nostdin", "-ss", &format!("{:.4}", t), "-i", &self.path, "-an", "-sn", "-dn", "-vf"])
            .arg(format!("scale={}:{}:flags=bilinear", self.w, self.h))
            .args(["-pix_fmt", "rgba", "-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        self.child = child;
        self.next_t = t;
    }
    pub fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn read_one(&mut self) -> Option<Arc<Frame>> {
        let size = self.w * self.h * 4;
        let child = self.child.as_mut()?;
        let out = child.stdout.as_mut()?;
        let mut buf = vec![0u8; size];
        if out.read_exact(&mut buf).is_err() {
            self.stop();
            return None;
        }
        let f = Arc::new(Frame { w: self.w, h: self.h, rgba: buf });
        let t = self.next_t;
        self.next_t += 1.0 / self.fps;
        self.last = Some((t, f.clone()));
        Some(f)
    }
    /// Get the frame showing time t (seconds in source)
    pub fn frame_at(&mut self, t: f64) -> Option<Arc<Frame>> {
        let fd = 1.0 / self.fps;
        if let Some((lt, f)) = &self.last {
            if (t - lt) >= -fd * 0.5 && (t - lt) < fd * 0.5 {
                return Some(f.clone());
            }
        }
        let ahead = t - self.next_t;
        if self.child.is_none() || ahead < -fd * 0.5 || ahead > 2.0 {
            self.start(t);
        }
        let mut guard = 0;
        loop {
            let f = self.read_one();
            match f {
                None => {
                    return self.last.as_ref().map(|l| l.1.clone());
                }
                Some(f) => {
                    let lt = self.next_t - fd;
                    if t - lt < fd * 0.5 {
                        return Some(f);
                    }
                }
            }
            guard += 1;
            if guard > 200 {
                return self.last.as_ref().map(|l| l.1.clone());
            }
        }
    }
    /// read the next frame in sequence (for prefetch), returns its time
    pub fn prefetch_next(&mut self) -> Option<(f64, Arc<Frame>)> {
        self.child.as_ref()?;
        let t = self.next_t;
        self.read_one().map(|f| (t, f))
    }
}

impl Drop for StreamDecoder {
    fn drop(&mut self) {
        self.stop();
    }
}

// ------------------------------------------------------------------ Frame service for viewers

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StreamKey {
    pub owner: Id,
    pub media: Id,
    pub w: usize,
}

struct WorkerShared {
    request: Mutex<Option<f64>>,
    cv: Condvar,
    frames: Mutex<Vec<(i64, Arc<Frame>)>>,
    alive: Mutex<Instant>,
    quit: Mutex<bool>,
}

pub struct FrameService {
    workers: Mutex<HashMap<StreamKey, Arc<WorkerShared>>>,
    images: Mutex<HashMap<Id, Option<Arc<Frame>>>>,
    pub ffmpeg_ok: bool,
}

impl FrameService {
    pub fn new() -> Arc<Self> {
        Arc::new(FrameService {
            workers: Mutex::new(HashMap::new()),
            images: Mutex::new(HashMap::new()),
            ffmpeg_ok: ffmpeg_available(),
        })
    }

    pub fn image(&self, m: &MediaItem) -> Option<Arc<Frame>> {
        let mut map = self.images.lock().unwrap();
        if let Some(f) = map.get(&m.id) {
            return f.clone();
        }
        let f = load_image(&m.path, 3840).map(Arc::new);
        map.insert(m.id, f.clone());
        f
    }

    /// Non-blocking: returns the closest available frame and asks the worker for the exact one.
    pub fn frame(&self, key: StreamKey, m: &MediaItem, t: f64, max_h: usize) -> (Option<Arc<Frame>>, bool) {
        let fps = if m.fps > 0.0 { m.fps } else { 25.0 };
        let idx = (t * fps + 1e-6).floor() as i64;
        let shared = {
            let mut w = self.workers.lock().unwrap();
            w.entry(key)
                .or_insert_with(|| {
                    let s = Arc::new(WorkerShared {
                        request: Mutex::new(None),
                        cv: Condvar::new(),
                        frames: Mutex::new(Vec::new()),
                        alive: Mutex::new(Instant::now()),
                        quit: Mutex::new(false),
                    });
                    let (dw, dh) = fit_size(m.width, m.height, key.w, max_h);
                    spawn_worker(s.clone(), m.path.clone(), dw, dh, fps);
                    s
                })
                .clone()
        };
        *shared.alive.lock().unwrap() = Instant::now();
        let frames = shared.frames.lock().unwrap();
        let exact = frames.iter().find(|(i, _)| *i == idx).map(|(_, f)| f.clone());
        if let Some(f) = exact {
            // still prefetch ahead
            drop(frames);
            let mut r = shared.request.lock().unwrap();
            if r.is_none() {
                *r = Some(-(t + 1.0 / fps)); // negative = prefetch hint
                shared.cv.notify_one();
            }
            return (Some(f), true);
        }
        let nearest = frames
            .iter()
            .min_by_key(|(i, _)| (i - idx).abs())
            .map(|(_, f)| f.clone());
        drop(frames);
        *shared.request.lock().unwrap() = Some(t);
        shared.cv.notify_one();
        (nearest, false)
    }

    /// stop workers not used for a while
    pub fn gc(&self) {
        let mut w = self.workers.lock().unwrap();
        w.retain(|_, s| {
            let keep = s.alive.lock().unwrap().elapsed() < Duration::from_secs(20);
            if !keep {
                *s.quit.lock().unwrap() = true;
                s.cv.notify_one();
            }
            keep
        });
    }

    pub fn forget_image(&self, id: Id) {
        self.images.lock().unwrap().remove(&id);
    }
}

fn spawn_worker(s: Arc<WorkerShared>, path: String, w: usize, h: usize, fps: f64) {
    std::thread::spawn(move || {
        let mut dec = StreamDecoder::new(&path, w, h, fps);
        let mut prefetched = 0usize;
        loop {
            let req = {
                let mut r = s.request.lock().unwrap();
                if r.is_none() {
                    // idle: prefetch some frames ahead if stream is open
                    if prefetched < 12 {
                        drop(r);
                        if *s.quit.lock().unwrap() {
                            return;
                        }
                        if let Some((t, f)) = dec.prefetch_next() {
                            let idx = (t * fps + 1e-6).round() as i64;
                            push_frame(&s, idx, f);
                            prefetched += 1;
                            continue;
                        }
                        r = s.request.lock().unwrap();
                    }
                    let (r2, _) = s.cv.wait_timeout(r, Duration::from_millis(500)).unwrap();
                    r = r2;
                }
                if *s.quit.lock().unwrap() {
                    return;
                }
                r.take()
            };
            let Some(t) = req else { continue };
            if t < 0.0 {
                // prefetch hint: allow more read-ahead
                prefetched = 0;
                continue;
            }
            prefetched = 0;
            if let Some(f) = dec.frame_at(t) {
                let idx = (t * fps + 1e-6).floor() as i64;
                push_frame(&s, idx, f);
            }
        }
    });
}

fn push_frame(s: &WorkerShared, idx: i64, f: Arc<Frame>) {
    let mut fr = s.frames.lock().unwrap();
    if fr.iter().any(|(i, _)| *i == idx) {
        return;
    }
    fr.push((idx, f));
    if fr.len() > 40 {
        // drop the frame farthest from the newest
        let newest = idx;
        if let Some(pos) = fr.iter().enumerate().max_by_key(|(_, (i, _))| (i - newest).abs()).map(|(p, _)| p) {
            fr.remove(pos);
        }
    }
}

// ------------------------------------------------------------------ Thumbnails

pub struct ThumbService {
    pub thumbs: Mutex<HashMap<Id, Option<Arc<Frame>>>>,
    pending: Mutex<Vec<(Id, MediaItem)>>,
    cv: Condvar,
}

impl ThumbService {
    pub fn new() -> Arc<Self> {
        let s = Arc::new(ThumbService { thumbs: Mutex::new(HashMap::new()), pending: Mutex::new(vec![]), cv: Condvar::new() });
        for _ in 0..2 {
            let s2 = s.clone();
            std::thread::spawn(move || loop {
                let job = {
                    let mut p = s2.pending.lock().unwrap();
                    while p.is_empty() {
                        p = s2.cv.wait(p).unwrap();
                    }
                    p.remove(0)
                };
                let f = make_thumb(&job.1);
                s2.thumbs.lock().unwrap().insert(job.0, f.map(Arc::new));
            });
        }
        s
    }
    pub fn get(&self, m: &MediaItem) -> Option<Arc<Frame>> {
        let mut t = self.thumbs.lock().unwrap();
        if let Some(f) = t.get(&m.id) {
            return f.clone();
        }
        if matches!(m.kind, MediaKind::Video | MediaKind::Image) {
            t.insert(m.id, None);
            self.pending.lock().unwrap().push((m.id, m.clone()));
            self.cv.notify_one();
        }
        None
    }
    pub fn set(&self, id: Id, f: Frame) {
        self.thumbs.lock().unwrap().insert(id, Some(Arc::new(f)));
    }
}

fn make_thumb(m: &MediaItem) -> Option<Frame> {
    match m.kind {
        MediaKind::Image => load_image(&m.path, 192),
        MediaKind::Video => {
            let (w, h) = fit_size(m.width, m.height, 192, 108);
            let mut d = StreamDecoder::new(&m.path, w, h, m.fps);
            let t = (m.duration * 0.1).min(5.0);
            d.frame_at(t).map(|f| (*f).clone())
        }
        _ => None,
    }
}

// ------------------------------------------------------------------ Audio

pub const SR: u32 = 48000;

pub struct AudioBuf {
    /// interleaved stereo i16 @ 48 kHz
    pub samples: Vec<i16>,
    /// peaks per 480 samples (100 per second): max abs of both channels 0..1
    pub peaks: Vec<f32>,
}

impl AudioBuf {
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }
}

pub struct AudioCache {
    pub bufs: Mutex<HashMap<Id, Option<Arc<AudioBuf>>>>,
    pending: Mutex<Vec<(Id, String)>>,
    cv: Condvar,
}

impl AudioCache {
    pub fn new() -> Arc<Self> {
        let s = Arc::new(AudioCache { bufs: Mutex::new(HashMap::new()), pending: Mutex::new(vec![]), cv: Condvar::new() });
        for _ in 0..2 {
            let s2 = s.clone();
            std::thread::spawn(move || loop {
                let job = {
                    let mut p = s2.pending.lock().unwrap();
                    while p.is_empty() {
                        p = s2.cv.wait(p).unwrap();
                    }
                    p.remove(0)
                };
                let b = decode_audio(&job.1);
                s2.bufs.lock().unwrap().insert(job.0, b.map(Arc::new));
            });
        }
        s
    }
    pub fn get(&self, m: &MediaItem) -> Option<Arc<AudioBuf>> {
        if !m.has_audio {
            return None;
        }
        let mut b = self.bufs.lock().unwrap();
        if let Some(x) = b.get(&m.id) {
            return x.clone();
        }
        b.insert(m.id, None);
        self.pending.lock().unwrap().push((m.id, m.path.clone()));
        self.cv.notify_one();
        None
    }
    pub fn insert(&self, id: Id, buf: AudioBuf) {
        self.bufs.lock().unwrap().insert(id, Some(Arc::new(buf)));
    }
    pub fn is_loading(&self) -> usize {
        self.pending.lock().unwrap().len()
    }
}

pub fn decode_audio(path: &str) -> Option<AudioBuf> {
    let out = ffmpeg_cmd("ffmpeg")
        .args(["-v", "quiet", "-nostdin", "-i", path, "-vn", "-ac", "2", "-ar", "48000", "-f", "s16le", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let samples: Vec<i16> = out.stdout.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
    if samples.is_empty() {
        return None;
    }
    Some(make_audio_buf(samples))
}

pub fn make_audio_buf(samples: Vec<i16>) -> AudioBuf {
    let peaks = samples
        .chunks(960)
        .map(|c| c.iter().map(|s| (*s as i32).unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0)
        .collect();
    AudioBuf { samples, peaks }
}

pub fn write_wav(path: &str, samples: &[i16], sr: u32) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let data_len = (samples.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&sr.to_le_bytes())?;
    f.write_all(&(sr * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    f.write_all(&bytes)?;
    Ok(())
}
