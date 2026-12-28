//! Media access through the system's FFmpeg: probing, frame decoding (streaming,
//! one worker per clip), thumbnails and audio decoding.
use crate::model::{MediaExt, RawDev, Id, MediaItem, MediaKind};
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
    /// 16 bit version for material with more than 8 bits (empty = none)
    pub deep: Vec<u16>,
}

/// 16 to 8 bit, large pictures on several threads
fn narrow(deep: &[u16]) -> Vec<u8> {
    let mut out = vec![0u8; deep.len()];
    let per = deep.len().div_ceil(8).max(100_000);
    std::thread::scope(|s| {
        for (o, i) in out.chunks_mut(per).zip(deep.chunks(per)) {
            s.spawn(move || o.iter_mut().zip(i).for_each(|(o, v)| *o = ((*v as u32 * 255 + 32767) / 65535) as u8));
        }
    });
    out
}

impl Frame {
    pub fn new(w: usize, h: usize) -> Self {
        Frame { w, h, rgba: vec![0; w * h * 4], deep: vec![] }
    }
    pub fn of16(w: usize, h: usize, deep: Vec<u16>) -> Self {
        let rgba = narrow(&deep);
        Frame { w, h, rgba, deep }
    }
    fn from16(w: usize, h: usize, bytes: &[u8]) -> Self {
        let deep: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let rgba = narrow(&deep);
        Frame { w, h, rgba, deep }
    }
}

/// how the colours of a file are stored
#[derive(Clone, Debug, Default)]
pub struct ColorTags {
    /// swscale name of the YUV matrix ("" for RGB material)
    pub matrix: &'static str,
    pub full: bool,
    pub deep: bool,
}

/// colour matrix, range and bit depth of a file. Untagged material follows the usual
/// convention: HD and larger is BT.709, SD is BT.601.
pub fn color_tags(path: &str) -> ColorTags {
    static C: std::sync::OnceLock<Mutex<HashMap<String, ColorTags>>> = std::sync::OnceLock::new();
    let c = C.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(t) = c.lock().unwrap().get(path) {
        return t.clone();
    }
    let out = ffmpeg_cmd("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=height,color_space,color_range,pix_fmt", "-of", "json", path])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let v: serde_json::Value = out.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or_default();
    let s = &v["streams"][0];
    let t = tags_of(s["color_space"].as_str().unwrap_or(""), s["color_range"].as_str().unwrap_or(""), s["pix_fmt"].as_str().unwrap_or(""), s["height"].as_u64().unwrap_or(1080));
    if !s.is_null() {
        c.lock().unwrap().insert(path.to_string(), t.clone());
    }
    t
}

fn tags_of(space: &str, range: &str, pix: &str, height: u64) -> ColorTags {
    let rgb = pix.starts_with("rgb") || pix.starts_with("bgr") || pix.starts_with("gbr") || pix.starts_with("argb") || pix.starts_with("abgr") || pix.starts_with("pal") || pix.starts_with("gray") || pix.starts_with("0rgb");
    let matrix = if rgb {
        ""
    } else {
        match space {
            "bt709" => "bt709",
            "bt2020nc" | "bt2020c" => "bt2020",
            "smpte170m" | "bt470bg" | "fcc" => "smpte170m",
            "smpte240m" => "smpte240m",
            _ if height >= 720 => "bt709",
            _ => "smpte170m",
        }
    };
    let deep = ["10", "12", "14", "16", "f32", "p010", "p210", "48", "64"].iter().any(|d| pix.contains(d)) && !pix.starts_with("yuv410") && !pix.contains("nv16") && pix != "nv12" && pix != "nv21";
    ColorTags { matrix, full: range == "pc" || pix.starts_with("yuvj"), deep }
}

pub fn ffmpeg_cmd(name: &str) -> Command {
    hidden(&if name.starts_with("ff") { crate::ffmpeg_get::path(name) } else { name.into() })
}
/// a program without a window of its own
pub fn hidden(name: &std::path::Path) -> Command {
    #[allow(unused_mut)]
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
pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff", "bmp", "gif", "webp", "exr", "dpx", "dng"];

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
    if ext == "dng" {
        let h = crate::dng::head(path).map_err(|e| format!("{}: {e}", m.name))?;
        m.ext.raw = Some(RawDev::default());
        (m.width, m.height, m.has_video) = (h.w, h.h, true);
        m.codec = if h.camera.is_empty() { "RAW (DNG)".into() } else { format!("RAW (DNG) · {}", h.camera) };
        let seq = if h.fps.is_some() { crate::dng::sequence(path).len() } else { 1 };
        if let (Some(f), true) = (h.fps, seq > 1) {
            m.fps = f;
            m.duration = seq as f64 / f;
            m.name = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['_', '-', '.', ' ']).to_string()).filter(|s| !s.is_empty()).unwrap_or(m.name);
        } else {
            m.kind = MediaKind::Image;
            m.duration = 5.0;
        }
        return Ok(m);
    }
    if ext == "braw" {
        let i = crate::braw::Clip::open(path).map_err(|e| format!("{}: {e}", m.name))?.info();
        if i.w == 0 || i.h == 0 || i.count == 0 || i.fps <= 0.0 {
            return Err(format!("{}: enthält kein Bild", m.name));
        }
        m.ext.raw = Some(RawDev::default());
        (m.width, m.height, m.has_video, m.fps, m.duration) = (i.w, i.h, true, i.fps, i.count as f64 / i.fps);
        m.codec = if i.camera.is_empty() { "Blackmagic RAW".into() } else { format!("Blackmagic RAW · {}", i.camera) };
        if i.channels > 0 {
            (m.has_audio, m.audio_channels, m.sample_rate, m.audio_codec) = (true, i.channels, i.rate, "pcm".into());
        }
        return Ok(m);
    }
    if ext == "r3d" {
        return Err(format!("{}: REDCODE RAW lässt sich nur mit der Software von RED lesen. Bitte dort (REDCINE-X PRO, kostenlos) oder in DaVinci Resolve als ProRes oder CinemaDNG ausgeben.", m.name));
    }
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

/// picture of a medium; sensor data is developed with its settings
pub fn load_image_of(m: &MediaItem, max_w: usize) -> Option<Frame> {
    match &m.ext.raw {
        Some(r) => {
            let d = crate::dng::read(&m.path).ok()?;
            let (w, h) = (m.width.max(1) as usize, m.height.max(1) as usize);
            let (tw, th) = if w > max_w { (max_w, (h * max_w / w).max(1)) } else { (w, h) };
            Some(d.develop(r, tw, th))
        }
        None => load_image(&m.path, max_w),
    }
}
pub fn load_image(path: &str, max_w: usize) -> Option<Frame> {
    if ext_of(path) == "dng" {
        // finished picture for the photo page
        let h = crate::dng::head(path).ok()?;
        let m = MediaItem { path: path.into(), width: h.w, height: h.h, ext: MediaExt { raw: Some(RawDev::default()), ..Default::default() }, ..MediaItem::blank("", MediaKind::Image) };
        let mut f = load_image_of(&m, max_w)?;
        let t = crate::colorspace::Transform::input(9)?;
        for p in f.deep.chunks_exact_mut(4) {
            let c = t.apply([p[0], p[1], p[2]].map(|v| v as f32 / 65535.0));
            for k in 0..3 {
                p[k] = (c[k].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
            }
        }
        return Some(Frame::of16(f.w, f.h, f.deep));
    }
    let Ok(img) = image::open(path) else { return load_image_ffmpeg(path, max_w) };
    let img = if img.width() as usize > max_w {
        let h = (img.height() as f64 * max_w as f64 / img.width() as f64).round() as u32;
        img.resize_exact(max_w as u32, h.max(1), image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some(Frame { w: rgba.width() as usize, h: rgba.height() as usize, rgba: rgba.into_raw(), deep: vec![] })
}

/// pictures the image library cannot read (EXR, DPX, WebP …): FFmpeg, 16 bit
fn load_image_ffmpeg(path: &str, max_w: usize) -> Option<Frame> {
    let out = ffmpeg_cmd("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0", path])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let t = String::from_utf8_lossy(&out.stdout).trim().trim_end_matches(',').to_string();
    let (w, h) = t.split_once(',')?;
    let (w, h): (usize, usize) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    let (dw, dh) = if w > max_w { (max_w, (h * max_w / w).max(1)) } else { (w, h) };
    // EXR holds linear light
    let trc: &[&str] = if ext_of(path) == "exr" { &["-apply_trc", "iec61966_2_1"] } else { &[] };
    let out = ffmpeg_cmd("ffmpeg")
        .args(["-v", "quiet", "-nostdin"])
        .args(trc)
        .args(["-i", path, "-frames:v", "1", "-vf", &format!("scale={dw}:{dh}:flags=area"), "-pix_fmt", "rgba64le", "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if out.stdout.len() < dw * dh * 8 {
        return None;
    }
    Some(Frame::from16(dw, dh, &out.stdout[..dw * dh * 8]))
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

/// what to decode and how
#[derive(Clone, Debug)]
pub struct DecodeSpec {
    pub path: String,
    pub w: usize,
    pub h: usize,
    pub fps: f64,
    /// 0 = from the file, 1 = BT.601, 2 = BT.709, 3 = BT.2020
    pub matrix: u8,
    pub full_range: bool,
    /// 16 bit frames if the file has more than 8 bits
    pub deep: bool,
    pub raw: Option<RawDev>,
}
impl DecodeSpec {
    pub fn new(m: &MediaItem, w: usize, h: usize) -> Self {
        DecodeSpec { path: m.path.clone(), w, h, fps: if m.fps > 0.0 { m.fps } else { 25.0 }, matrix: m.ext.matrix, full_range: m.ext.full_range, deep: false, raw: m.ext.raw.clone() }
    }
}

/// Sequential decoder that keeps an ffmpeg process open and only restarts on seeks.
/// Frames are numbered at a constant rate, also for files with a variable frame rate.
pub struct StreamDecoder {
    pub spec: DecodeSpec,
    child: Option<Child>,
    deep: bool,
    /// number of the frame the process delivers next
    next: i64,
    recent: std::collections::VecDeque<(i64, Arc<Frame>)>,
    keep: usize,
    /// pictures of a RAW recording
    files: Vec<std::path::PathBuf>,
    braw: Option<crate::braw::Clip>,
    /// number of pictures of a RAW recording, 0 = not looked yet
    count: i64,
}

impl StreamDecoder {
    pub fn new(spec: DecodeSpec) -> Self {
        StreamDecoder { spec, child: None, deep: false, next: 0, recent: Default::default(), keep: 4, files: vec![], braw: None, count: 0 }
    }
    fn start(&mut self, i: i64) {
        self.stop();
        let i = i.max(0);
        let s = &self.spec;
        let tags = color_tags(&s.path);
        let matrix = match s.matrix {
            1 => "smpte170m",
            2 => "bt709",
            3 => "bt2020",
            _ => tags.matrix,
        };
        self.deep = s.deep && tags.deep;
        let mut vf = format!("fps={},scale={}:{}:flags=bilinear+accurate_rnd+full_chroma_int", s.fps, s.w, s.h);
        if !matrix.is_empty() && !tags.matrix.is_empty() {
            vf += &format!(":in_color_matrix={matrix}:in_range={}", if s.full_range || tags.full { "full" } else { "limited" });
        }
        // a quarter frame early, so that rounding never skips the wanted frame
        let t = ((i as f64 - 0.25) / s.fps).max(0.0);
        let mut c = ffmpeg_cmd("ffmpeg");
        c.args(["-v", "quiet", "-nostdin"]);
        if i > 0 {
            c.args(["-ss", &format!("{t:.6}")]);
        }
        let child = c
            .args(["-i", &s.path, "-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &vf])
            .args(["-pix_fmt", if self.deep { "rgba64le" } else { "rgba" }, "-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        self.child = child;
        self.next = i;
    }
    pub fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn read_one(&mut self) -> Option<(i64, Arc<Frame>)> {
        let (w, h) = (self.spec.w, self.spec.h);
        let size = w * h * if self.deep { 8 } else { 4 };
        let child = self.child.as_mut()?;
        let out = child.stdout.as_mut()?;
        let mut buf = vec![0u8; size];
        if out.read_exact(&mut buf).is_err() {
            self.stop();
            return None;
        }
        let f = Arc::new(if self.deep { Frame::from16(w, h, &buf) } else { Frame { w, h, rgba: buf, deep: vec![] } });
        let i = self.next;
        self.next += 1;
        self.recent.push_back((i, f.clone()));
        while self.recent.len() > self.keep {
            self.recent.pop_front();
        }
        Some((i, f))
    }
    /// number of the frame that shows time t (seconds in source)
    pub fn index(&self, t: f64) -> i64 {
        (t * self.spec.fps + 1e-3).floor().max(0.0) as i64
    }
    /// Get the frame showing time t (seconds in source)
    /// develops picture `i` of a RAW recording
    fn raw_at(&mut self, i: i64) -> Option<(i64, Arc<Frame>)> {
        let r = self.spec.raw.clone()?;
        if self.count == 0 {
            if ext_of(&self.spec.path) == "braw" {
                self.braw = crate::braw::Clip::open(&self.spec.path).ok();
                self.count = self.braw.as_ref().map_or(0, |b| b.info().count as i64);
            } else {
                self.files = crate::dng::sequence(&self.spec.path);
                self.count = self.files.len() as i64;
            }
            if self.count == 0 {
                return None;
            }
        }
        let i = i.clamp(0, self.count - 1);
        if let Some(f) = self.recent.iter().find(|f| f.0 == i) {
            return Some(f.clone());
        }
        // damaged picture: the one before stays
        let (w, h) = (self.spec.w, self.spec.h);
        let new = match &mut self.braw {
            Some(b) => b.frame(i as u64, &r, w, h),
            None => crate::dng::read(&self.files[i as usize].to_string_lossy()).ok().map(|d| d.develop(&r, w, h)),
        };
        let f = match new {
            Some(f) => Arc::new(f),
            None => self.recent.back()?.1.clone(),
        };
        self.recent.push_back((i, f.clone()));
        while self.recent.len() > 4 {
            self.recent.pop_front();
        }
        self.next = i + 1;
        Some((i, f))
    }
    pub fn frame_at(&mut self, t: f64) -> Option<Arc<Frame>> {
        let want = self.index(t);
        if self.spec.raw.is_some() {
            return self.raw_at(want).map(|f| f.1);
        }
        if let Some((_, f)) = self.recent.iter().find(|(i, _)| *i == want) {
            return Some(f.clone());
        }
        if self.child.is_none() || want < self.next || (want - self.next) as f64 > 2.0 * self.spec.fps {
            // going backwards: read a whole block, the frames before it are needed next
            let back = self.recent.front().is_some_and(|(i, _)| want < *i && *i - want < 4);
            self.keep = if back { 14 } else { 4 };
            self.recent.clear();
            self.start(if back { want - 11 } else { want });
        }
        loop {
            match self.read_one() {
                Some((i, f)) if i >= want => return Some(f),
                Some(_) => {}
                // end of the file: hold the last picture
                None => {
                    if self.recent.is_empty() && want > 0 {
                        self.start(want.saturating_sub(self.spec.fps.ceil() as i64));
                        while self.read_one().is_some() {}
                    }
                    return self.recent.back().map(|l| l.1.clone());
                }
            }
        }
    }
    /// read the next frame in sequence (for prefetch), returns its number
    pub fn prefetch_next(&mut self) -> Option<(i64, Arc<Frame>)> {
        if self.spec.raw.is_some() {
            if self.next >= self.count {
                return None;
            }
            return self.raw_at(self.next);
        }
        self.child.as_ref()?;
        self.read_one()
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
}

impl FrameService {
    pub fn new() -> Arc<Self> {
        crate::ffmpeg_get::look();
        Arc::new(FrameService {
            workers: Mutex::new(HashMap::new()),
            images: Mutex::new(HashMap::new()),
        })
    }

    pub fn image(&self, m: &MediaItem) -> Option<Arc<Frame>> {
        let mut map = self.images.lock().unwrap();
        if let Some(f) = map.get(&m.id) {
            return f.clone();
        }
        let f = load_image_of(m, 3840).map(Arc::new);
        map.insert(m.id, f.clone());
        f
    }

    /// Non-blocking: returns the closest available frame and asks the worker for the exact one.
    pub fn frame(&self, key: StreamKey, m: &MediaItem, t: f64, max_h: usize) -> (Option<Arc<Frame>>, bool) {
        let fps = if m.fps > 0.0 { m.fps } else { 25.0 };
        let idx = (t * fps + 1e-3).floor() as i64;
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
                    let mut spec = DecodeSpec::new(m, dw, dh);
                    spec.deep = dw <= 1280;
                    spawn_worker(s.clone(), spec);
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

    /// drop decoders and pictures of a medium (colour settings or file changed)
    pub fn forget(&self, id: Id) {
        self.workers.lock().unwrap().retain(|k, s| {
            let keep = k.media & !(1 << 40) != id;
            if !keep {
                *s.quit.lock().unwrap() = true;
                s.cv.notify_one();
            }
            keep
        });
        self.forget_image(id);
    }

    /// after FFmpeg has been installed: everything is tried once more
    pub fn forget_all(&self) {
        self.workers.lock().unwrap().drain().for_each(|(_, s)| {
            *s.quit.lock().unwrap() = true;
            s.cv.notify_one();
        });
        self.images.lock().unwrap().clear();
    }

    pub fn forget_image(&self, id: Id) {
        self.images.lock().unwrap().remove(&id);
    }
}

fn spawn_worker(s: Arc<WorkerShared>, spec: DecodeSpec) {
    std::thread::spawn(move || {
        let mut dec = StreamDecoder::new(spec);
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
                        if let Some((idx, f)) = dec.prefetch_next() {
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
                push_frame(&s, dec.index(t), f);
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
    let bytes = |f: &Frame| f.rgba.len() + f.deep.len() * 2;
    while fr.len() > 40 || (fr.len() > 14 && fr.iter().map(|(_, f)| bytes(f)).sum::<usize>() > 400 << 20) {
        // drop the frame farthest from the newest
        let newest = idx;
        if let Some(pos) = fr.iter().enumerate().max_by_key(|(_, (i, _))| (i - newest).abs()).map(|(p, _)| p) {
            fr.remove(pos);
        } else {
            break;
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
        MediaKind::Image => load_image_of(m, 192),
        MediaKind::Video => {
            let (w, h) = fit_size(m.width, m.height, 192, 108);
            let mut d = StreamDecoder::new(DecodeSpec::new(m, w, h));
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
    /// computed sounds (stretched clips, nested timelines) by content
    derived: Mutex<HashMap<u64, (u64, Option<Arc<AudioBuf>>)>>,
    clock: std::sync::atomic::AtomicU64,
    busy: Mutex<std::collections::HashSet<Id>>,
    me: std::sync::Weak<AudioCache>,
}

/// computes a derived sound in the background
pub type DeriveJob = Box<dyn FnOnce(&AudioCache) -> AudioBuf + Send>;

impl AudioCache {
    fn tick(&self) -> u64 {
        self.clock.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }
    pub fn derived(&self, key: u64) -> Option<Arc<AudioBuf>> {
        let t = self.tick();
        let mut d = self.derived.lock().unwrap();
        let e = d.get_mut(&key)?;
        e.0 = t;
        e.1.clone()
    }
    pub fn insert_derived(&self, key: u64, b: Arc<AudioBuf>) {
        let t = self.tick();
        let mut d = self.derived.lock().unwrap();
        d.insert(key, (t, Some(b)));
        // at most about 1 GB, the longest unused go first
        while d.values().filter_map(|v| v.1.as_ref()).map(|b| b.samples.len() * 2).sum::<usize>() > 1 << 30 {
            let Some(k) = d.iter().filter(|(k, v)| v.1.is_some() && **k != key).min_by_key(|(_, v)| v.0).map(|(k, _)| *k) else { break };
            d.remove(&k);
        }
    }
    /// compute in the background unless it is already being computed
    pub fn derive(&self, key: u64, job: DeriveJob) {
        let t = self.tick();
        if self.derived.lock().unwrap().insert(key, (t, None)).is_some() {
            return;
        }
        let Some(me) = self.me.upgrade() else { return };
        std::thread::spawn(move || {
            let b = Arc::new(job(&me));
            me.insert_derived(key, b);
        });
    }
    /// number of finished sounds (changes when something new is ready)
    pub fn ready_count(&self) -> usize {
        self.bufs.lock().unwrap().values().filter(|v| v.is_some()).count() + self.derived.lock().unwrap().values().filter(|v| v.1.is_some()).count()
    }
    /// file was read, but holds no usable sound
    pub fn failed(&self, id: Id) -> bool {
        self.bufs.lock().unwrap().get(&id).is_some_and(|b| b.is_none()) && !self.busy.lock().unwrap().contains(&id)
    }
    pub fn set(&self, id: Id, b: Arc<AudioBuf>) {
        self.bufs.lock().unwrap().insert(id, Some(b));
    }
    pub fn new() -> Arc<Self> {
        let s = Arc::new_cyclic(|me| AudioCache {
            bufs: Mutex::new(HashMap::new()),
            pending: Mutex::new(vec![]),
            cv: Condvar::new(),
            derived: Default::default(),
            clock: Default::default(),
            busy: Default::default(),
            me: me.clone(),
        });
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
                s2.busy.lock().unwrap().remove(&job.0);
            });
        }
        s
    }
    pub fn get(&self, m: &MediaItem) -> Option<Arc<AudioBuf>> {
        if !m.has_audio {
            return None;
        }
        if m.kind == MediaKind::Compound {
            // filled by audio::compound_buf
            return self.bufs.lock().unwrap().get(&m.id).cloned().flatten();
        }
        let mut b = self.bufs.lock().unwrap();
        if let Some(x) = b.get(&m.id) {
            return x.clone();
        }
        b.insert(m.id, None);
        self.busy.lock().unwrap().insert(m.id);
        self.pending.lock().unwrap().push((m.id, m.path.clone()));
        self.cv.notify_one();
        None
    }
    /// files that could not be read are tried once more
    pub fn retry(&self) {
        let busy = self.busy.lock().unwrap();
        self.bufs.lock().unwrap().retain(|k, v| v.is_some() || busy.contains(k));
    }
    pub fn insert(&self, id: Id, buf: AudioBuf) {
        self.bufs.lock().unwrap().insert(id, Some(Arc::new(buf)));
    }
    pub fn is_loading(&self) -> usize {
        self.busy.lock().unwrap().len() + self.derived.lock().unwrap().values().filter(|v| v.1.is_none()).count()
    }
}

/// colour temperature the camera was set to
pub fn shot_kelvin(path: &str) -> Option<f64> {
    if ext_of(path) == "braw" {
        crate::braw::Clip::open(path).ok()?.shot_kelvin()
    } else {
        crate::dng::read(path).ok().map(|d| d.shot_kelvin())
    }
}

const RGB_TAG: &str = ",scale=out_color_matrix=bt709:out_range=limited,setparams=colorspace=bt709";
/// what FFmpeg reads for a medium: the file itself, or developed pictures and sound of a RAW recording
pub struct Input {
    pub args: Vec<String>,
    /// tells the encoder which colour matrix the picture has (after the other filters)
    pub tag: String,
    feed: Option<Box<dyn FnOnce(std::process::ChildStdin) + Send>>,
}
impl Input {
    pub fn picture(m: &MediaItem, max_h: usize, from: f64, to: f64) -> Input {
        let s = |x: &str| x.to_string();
        if m.ext.raw.is_none() || m.kind != MediaKind::Video {
            let mut args = vec![];
            if from > 0.0 || to < m.duration {
                args.extend([s("-ss"), format!("{from:.3}"), s("-to"), format!("{to:.3}")]);
            }
            args.extend([s("-i"), m.path.clone()]);
            let x = color_tags(&m.path).matrix;
            // colours without a matrix (RGB) get the usual one
            let tag = if x.is_empty() { RGB_TAG.into() } else { format!(",setparams=colorspace={}", if x == "bt2020" { "bt2020nc" } else { x }) };
            return Input { args, tag, feed: None };
        }
        let (w, h) = fit_size(m.width, m.height, usize::MAX / 4, max_h);
        let mut d = StreamDecoder::new(DecodeSpec::new(m, w, h));
        let args = vec![s("-f"), s("rawvideo"), s("-pix_fmt"), s("rgba64le"), s("-s"), format!("{w}x{h}"), s("-r"), format!("{:.6}", d.spec.fps), s("-i"), s("-")];
        let (a, b) = (d.index(from), ((to.min(m.duration) * d.spec.fps).round() as i64));
        let feed = Box::new(move |mut out: std::process::ChildStdin| {
            use std::io::Write;
            for i in a..b {
                let Some((_, f)) = d.raw_at(i) else { return };
                if out.write_all(bytemuck::cast_slice(&f.deep)).is_err() {
                    return;
                }
            }
        });
        Input { args, tag: RGB_TAG.into(), feed: Some(feed) }
    }
    pub fn sound(m: &MediaItem) -> Input {
        let s = |x: &str| x.to_string();
        if ext_of(&m.path) != "braw" {
            return Input { args: vec![s("-i"), m.path.clone()], tag: String::new(), feed: None };
        }
        let p = m.path.clone();
        let feed = Box::new(move |mut out: std::process::ChildStdin| {
            use std::io::Write;
            if let Some(b) = decode_audio(&p) {
                let _ = out.write_all(bytemuck::cast_slice(&b.samples));
            }
        });
        Input { args: ["-f", "s16le", "-ac", "2", "-ar", "48000", "-i", "-"].map(s).to_vec(), tag: String::new(), feed: Some(feed) }
    }
    pub fn stdin(&self) -> Stdio {
        if self.feed.is_some() { Stdio::piped() } else { Stdio::null() }
    }
    /// starts sending; ends by itself when FFmpeg ends
    pub fn send(self, c: &mut Child) {
        if let (Some(f), Some(i)) = (self.feed, c.stdin.take()) {
            std::thread::spawn(move || f(i));
        }
    }
}

pub fn decode_audio(path: &str) -> Option<AudioBuf> {
    if ext_of(path) == "braw" {
        return crate::braw::Clip::open(path).ok()?.sound().filter(|s| !s.is_empty()).map(make_audio_buf);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    /// numbered frames: brightness = frame number * 4
    fn clip(name: &str, vf: &str, enc: &[&str]) -> Option<String> {
        if !ffmpeg_available() {
            return None;
        }
        let dir = std::env::temp_dir().join("schnittwerk_tests");
        std::fs::create_dir_all(&dir).ok()?;
        let p = dir.join(name).to_string_lossy().to_string();
        let st = ffmpeg_cmd("ffmpeg").args(["-y", "-v", "error", "-nostdin", "-f", "lavfi", "-i", vf]).args(enc).arg(&p).status().ok()?;
        st.success().then_some(p)
    }
    fn item(p: &str) -> MediaItem {
        probe(p).unwrap()
    }
    #[test]
    fn every_frame_is_hit_exactly() {
        for (n, r) in [("n25.mkv", "25"), ("n2997.mkv", "30000/1001")] {
            let Some(p) = clip(n, &format!("color=black:s=64x64:r={r}:d=2,geq=lum='16+N*4':cb=128:cr=128"), &["-c:v", "ffv1"]) else { return };
            let m = item(&p);
            let mut d = StreamDecoder::new(DecodeSpec::new(&m, 64, 64));
            for i in [0i64, 1, 2, 7, 30, 31, 12, 13, 48, 5] {
                let f = d.frame_at(i as f64 / m.fps).unwrap();
                let want = (i as f32 * 4.0 / 219.0 * 255.0).round();
                assert!((f.rgba[0] as f32 - want).abs() <= 1.5, "{n} Bild {i}: {} statt {want}", f.rgba[0]);
            }
        }
    }
    #[test]
    fn colours_survive_decoding() {
        // the same colour, stored with different matrices
        for (n, m, h) in [("c709.mkv", "bt709", 720), ("c601.mkv", "smpte170m", 480), ("c2020.mkv", "bt2020", 720)] {
            let vf = format!("color=0xC83228:s=640x{h}:r=25:d=0.4,format=gbrp,scale=out_color_matrix={m}:out_range=tv,format=yuv444p10le");
            let sp = if m == "bt2020" { "bt2020nc" } else { m };
            let Some(p) = clip(n, &vf, &["-c:v", "ffv1", "-colorspace", sp, "-color_range", "tv"]) else { return };
            let it = item(&p);
            let mut s = DecodeSpec::new(&it, 64, 48);
            s.deep = true;
            let f = StreamDecoder::new(s).frame_at(0.0).unwrap();
            assert!(!f.deep.is_empty(), "10 Bit muss erkannt werden");
            for (a, b) in f.rgba[..3].iter().zip([0xC8, 0x32, 0x28]) {
                assert!((*a as i32 - b).abs() <= 1, "{n}: {:?}", &f.rgba[..3]);
            }
        }
    }
    #[test]
    fn variable_frame_rate_keeps_time() {
        // first second 10 fps, then 30 fps
        let Some(p) = clip("vfr.mkv", "color=black:s=64x64:r=30:d=2,geq=lum='16+N*3':cb=128:cr=128,select='if(lt(t,1),not(mod(n,3)),1)'", &["-fps_mode", "vfr", "-c:v", "ffv1"]) else { return };
        let mut m = item(&p);
        m.fps = 30.0;
        let mut d = StreamDecoder::new(DecodeSpec::new(&m, 64, 64));
        let f = d.frame_at(1.5).unwrap();
        let n = f.rgba[0] as f32 / 255.0 * 219.0 / 3.0;
        assert!((n - 45.0).abs() < 1.6, "Bild {n} statt 45");
    }
}
