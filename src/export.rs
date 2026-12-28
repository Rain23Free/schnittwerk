//! Render jobs: composite every frame and pipe it to FFmpeg; mix audio offline.
use crate::audio::mix_offline;
use crate::media::{ffmpeg_cmd, write_wav, AudioCache};
use crate::model::*;
use crate::render::{ExportSources, RenderOpts, Renderer};
use std::io::Write;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default, Clone)]
pub struct Progress {
    pub frac: f32,
    pub stage: String,
    pub done: bool,
    pub error: Option<String>,
    pub output: String,
    pub frames_done: i64,
    pub frames_total: i64,
    pub started: Option<std::time::Instant>,
}

pub struct RunningJob {
    pub job_id: Id,
    pub progress: Arc<Mutex<Progress>>,
    pub cancel: Arc<AtomicBool>,
}

/// number for temporary files: two exports at the same time must not share one
fn unique() -> u32 {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}
pub fn output_path(s: &RenderSettings) -> String {
    let dir = std::path::Path::new(&s.location);
    let name = if s.file_name.trim().is_empty() { "Ausgabe" } else { s.file_name.trim() };
    let safe: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    match s.format {
        RenderFormat::PngSequence | RenderFormat::TiffSequence => dir.join(&safe).join(format!("{}_%06d.{}", safe, s.format.ext())).to_string_lossy().to_string(),
        _ => dir.join(format!("{}.{}", safe, s.format.ext())).to_string_lossy().to_string(),
    }
}

pub fn start_job(project: Project, job: RenderJob, cache: Arc<AudioCache>) -> RunningJob {
    let progress = Arc::new(Mutex::new(Progress { stage: "Vorbereiten …".into(), started: Some(std::time::Instant::now()), ..Default::default() }));
    let cancel = Arc::new(AtomicBool::new(false));
    let pr = progress.clone();
    let cn = cancel.clone();
    let job_id = job.id;
    std::thread::spawn(move || {
        let r = run(&project, &job, &cache, &pr, &cn);
        let mut p = pr.lock().unwrap();
        p.done = true;
        if let Err(e) = r {
            p.error = Some(e);
        } else {
            p.frac = 1.0;
        }
    });
    RunningJob { job_id, progress, cancel }
}

fn run(project: &Project, job: &RenderJob, cache: &AudioCache, pr: &Mutex<Progress>, cancel: &AtomicBool) -> Result<(), String> {
    let s = &job.settings;
    let tl = project.timelines.iter().find(|t| t.id == job.timeline).ok_or("Timeline nicht gefunden")?;
    let fps = project.fps();
    if s.export_video {
        for c in tl.video.iter().filter(|t| t.enabled).flat_map(|t| &t.clips).filter(|c| c.enabled) {
            for (k, n) in c.grade.nodes.iter().enumerate().filter(|(_, n)| n.enabled && n.x.ai.enabled && !c.grade.bypass) {
                let (a, b) = (crate::render::mask_index(project, c, c.start), crate::render::mask_index(project, c, c.end() - 1));
                if !crate::ai_mask::covered(&n.x.ai, c.media, (a.min(b), a.max(b))) {
                    return Err(format!("Clip „{}“, Node {}: Die KI-Maske ist nicht (ganz) berechnet. Bitte auf der Farbseite unter „KI-Maske“ neu berechnen oder ausschalten", c.name, k + 1));
                }
            }
        }
    }
    let (from, to) = if let Some(r) = s.range {
        r
    } else if s.range_in_out {
        (tl.mark_in.unwrap_or(0), tl.mark_out.unwrap_or(tl.end()))
    } else {
        (0, tl.end())
    };
    if to <= from {
        return Err("Die Timeline ist leer – nichts zu rendern".into());
    }
    let out = output_path(s);
    if let Some(parent) = std::path::Path::new(&out).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Zielordner nicht anlegbar: {e}"))?;
    }
    pr.lock().unwrap().output = out.clone();
    if s.export_srt && !tl.subtitles.is_empty() {
        let srt = std::path::Path::new(&out).with_extension("srt");
        std::fs::write(&srt, subtitles_to_srt(&tl.subtitles, fps, from, to)).map_err(|e| format!("Untertiteldatei nicht schreibbar: {e}"))?;
    }
    let want_audio = s.export_audio && s.format.has_audio();
    let want_video = s.export_video && s.format.has_video();
    // --- audio
    let mut wav_path = None;
    if want_audio {
        pr.lock().unwrap().stage = "Ton wird gemischt …".into();
        crate::audio::load_all(project, tl, cache, 0);
        crate::vst::take_errors();
        let samples = mix_offline(project, tl, cache, from, to, &|| cancel.load(Ordering::Relaxed));
        if let Some(e) = crate::vst::take_errors().first() {
            return Err(e.clone());
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Abgebrochen".into());
        }
        let wp = std::env::temp_dir().join(format!("schnittwerk_mix_{}_{}.wav", std::process::id(), unique()));
        write_wav(&wp.to_string_lossy(), &samples, crate::media::SR).map_err(|e| e.to_string())?;
        if s.loudness_target < 0.0 {
            pr.lock().unwrap().stage = format!("Lautheit wird auf {:.0} LUFS gebracht …", s.loudness_target);
            let np = wp.with_extension("norm.wav");
            let r = loudnorm(&wp, &np, s.loudness_target);
            let _ = std::fs::remove_file(&wp);
            r?;
            wav_path = Some(np);
        } else {
            wav_path = Some(wp);
        }
    }
    let r = if want_video { video(project, tl, s, (from, to), &out, wav_path.as_deref(), pr, cancel) } else { audio_only(s, &out, wav_path.as_deref(), pr) };
    if let Some(wp) = wav_path {
        let _ = std::fs::remove_file(wp);
    }
    r
}

fn audio_only(s: &RenderSettings, out: &str, wav: Option<&std::path::Path>, pr: &Mutex<Progress>) -> Result<(), String> {
    let wp = wav.ok_or("Weder Bild noch Ton ausgewählt")?;
    pr.lock().unwrap().stage = "Audiodatei wird geschrieben …".into();
    let mut cmd = ffmpeg_cmd("ffmpeg");
    cmd.args(["-y", "-v", "error", "-nostdin", "-i"]).arg(wp);
    match s.format {
        RenderFormat::Mp3Audio => cmd.args(["-c:a", "libmp3lame", "-b:a", &format!("{}k", s.audio_bitrate)]),
        RenderFormat::AacAudio => cmd.args(["-c:a", "aac", "-b:a", &format!("{}k", s.audio_bitrate)]),
        RenderFormat::FlacAudio => cmd.args(["-c:a", "flac"]),
        _ => cmd.args(["-c:a", "pcm_s24le"]),
    };
    let o = cmd.arg(out).stdin(Stdio::null()).output().map_err(|e| format!("FFmpeg nicht gefunden: {e}"))?;
    if !o.status.success() {
        return Err(format!("FFmpeg konnte die Audiodatei nicht schreiben: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("")));
    }
    Ok(())
}

/// frame rate as FFmpeg argument (29.97 is really 30000/1001)
pub fn fps_arg(fps: f64) -> String {
    let n = (fps * 1.001).round();
    if (fps - fps.round()).abs() > 0.005 && (fps * 1.001 - n).abs() < 0.02 {
        return format!("{}/1001", n as i64 * 1000);
    }
    format!("{fps}")
}

/// can the graphics card encode this codec? (tested once)
pub fn nvenc(codec: &'static str) -> bool {
    static C: std::sync::OnceLock<Mutex<std::collections::HashMap<&'static str, bool>>> = std::sync::OnceLock::new();
    let mut m = C.get_or_init(Default::default).lock().unwrap();
    *m.entry(codec).or_insert_with(|| {
        ffmpeg_cmd("ffmpeg")
            .args(["-v", "quiet", "-nostdin", "-f", "lavfi", "-i", "color=black:s=320x240:r=25:d=0.2", "-c:v", codec, "-f", "null", "-"])
            .stdin(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

/// (FFmpeg arguments, 16 bit pipe, alpha)
fn codec_args(s: &RenderSettings, hdr: u8, nits: u32) -> (Vec<String>, bool, bool) {
    let q = s.quality.clamp(1, 100) as f32 / 100.0;
    // quality 100 = hi, 1 = lo
    let crf = |lo: f32, hi: f32| format!("{}", (hi + (lo - hi) * (1.0 - q)).round() as i32);
    let kb = format!("{}k", s.bitrate_kbps);
    let v = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let rate = |mut a: Vec<String>, flag: &str, c: String| {
        if s.use_bitrate {
            a.extend(["-b:v".into(), kb.clone()]);
        } else {
            a.extend([flag.to_string(), c]);
            if flag != "-crf" {
                a.extend(["-b:v".into(), "0".into()]);
            }
        }
        a
    };
    let nv = |c: &'static str| s.hardware && nvenc(c);
    use RenderFormat as F;
    match s.format {
        F::Mp4H264 | F::MkvH264 if nv("h264_nvenc") => (rate(v(&["-c:v", "h264_nvenc", "-pix_fmt", "yuv420p", "-preset", "p5", "-rc", "vbr"]), "-cq", crf(34.0, 14.0)), false, false),
        F::Mp4H264 | F::MkvH264 => (rate(v(&["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "medium"]), "-crf", crf(32.0, 14.0)), false, false),
        F::Mp4H265 if nv("hevc_nvenc") => (rate(v(&["-c:v", "hevc_nvenc", "-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-preset", "p5", "-rc", "vbr"]), "-cq", crf(36.0, 16.0)), false, false),
        F::Mp4H265 => (rate(v(&["-c:v", "libx265", "-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-preset", "medium", "-x265-params", "log-level=error"]), "-crf", crf(34.0, 16.0)), false, false),
        // the card's encoder cannot write the HDR10 data about the brightest point
        F::Mp4H265Ten if hdr > 0 => {
            let x = if hdr == 1 {
                format!("log-level=error:hdr10=1:repeat-headers=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:range=limited:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L({},1):max-cll={nits},0", nits * 10000)
            } else {
                "log-level=error:repeat-headers=1:colorprim=bt2020:transfer=arib-std-b67:colormatrix=bt2020nc:range=limited".into()
            };
            (rate(v(&["-c:v", "libx265", "-pix_fmt", "yuv420p10le", "-tag:v", "hvc1", "-preset", "medium", "-x265-params", &x]), "-crf", crf(34.0, 14.0)), true, false)
        }
        F::MkvAv1 if hdr == 1 => (rate(v(&["-c:v", "libsvtav1", "-pix_fmt", "yuv420p10le", "-preset", "7", "-svtav1-params", &format!("enable-stat-report=0:mastering-display=G(0.17,0.797)B(0.131,0.046)R(0.708,0.292)WP(0.3127,0.329)L({nits},0.0001):content-light={nits},0")]), "-crf", crf(50.0, 18.0)), true, false),
        F::Mp4H265Ten if nv("hevc_nvenc") => (rate(v(&["-c:v", "hevc_nvenc", "-pix_fmt", "p010le", "-profile:v", "main10", "-tag:v", "hvc1", "-preset", "p5", "-rc", "vbr"]), "-cq", crf(36.0, 16.0)), true, false),
        F::Mp4H265Ten => (rate(v(&["-c:v", "libx265", "-pix_fmt", "yuv420p10le", "-tag:v", "hvc1", "-preset", "medium", "-x265-params", "log-level=error"]), "-crf", crf(34.0, 16.0)), true, false),
        F::MkvAv1 if nv("av1_nvenc") => (rate(v(&["-c:v", "av1_nvenc", "-pix_fmt", "p010le", "-preset", "p5", "-rc", "vbr"]), "-cq", crf(45.0, 20.0)), true, false),
        F::MkvAv1 => (rate(v(&["-c:v", "libsvtav1", "-pix_fmt", "yuv420p10le", "-preset", "7", "-svtav1-params", "enable-stat-report=0"]), "-crf", crf(50.0, 18.0)), true, false),
        F::WebmVp9 => {
            let mut a = v(&["-c:v", "libvpx-vp9", "-pix_fmt", "yuv420p", "-row-mt", "1", "-deadline", "good", "-cpu-used", "4"]);
            if s.use_bitrate {
                a.extend(["-b:v".into(), kb.clone()]);
            } else {
                a.extend(["-crf".into(), crf(50.0, 15.0), "-b:v".into(), "0".into()]);
            }
            (a, false, false)
        }
        F::MovProResProxy => (v(&["-c:v", "prores_ks", "-profile:v", "0", "-vendor", "apl0", "-pix_fmt", "yuv422p10le"]), true, false),
        F::MovProResLt => (v(&["-c:v", "prores_ks", "-profile:v", "1", "-vendor", "apl0", "-pix_fmt", "yuv422p10le"]), true, false),
        F::MovProRes422 => (v(&["-c:v", "prores_ks", "-profile:v", "2", "-vendor", "apl0", "-pix_fmt", "yuv422p10le"]), true, false),
        F::MovProRes => (v(&["-c:v", "prores_ks", "-profile:v", "3", "-vendor", "apl0", "-pix_fmt", "yuv422p10le"]), true, false),
        F::MovProRes4444 => (v(&["-c:v", "prores_ks", "-profile:v", "4", "-vendor", "apl0", "-pix_fmt", "yuva444p10le"]), true, true),
        F::MovDnxhr => (v(&["-c:v", "dnxhd", "-profile:v", "dnxhr_hq", "-pix_fmt", "yuv422p"]), false, false),
        F::MovDnxhrHqx => (v(&["-c:v", "dnxhd", "-profile:v", "dnxhr_hqx", "-pix_fmt", "yuv422p10le"]), true, false),
        F::PngSequence => (v(&["-c:v", "png", "-pix_fmt", "rgb24"]), false, false),
        F::TiffSequence => (v(&["-c:v", "tiff", "-pix_fmt", "rgb48le"]), true, false),
        _ => (vec![], false, false),
    }
}

/// timeline markers as an FFmpeg metadata file with chapters
fn chapters(tl: &Timeline, fps: f64, from: i64, to: i64) -> Option<String> {
    let mut ms: Vec<(i64, String)> = tl.markers.iter().filter(|m| m.frame >= from && m.frame < to).map(|m| (m.frame - from, m.name.clone())).collect();
    if ms.is_empty() {
        return None;
    }
    ms.sort();
    if ms[0].0 > 0 {
        ms.insert(0, (0, "Anfang".into()));
    }
    let ms_of = |f: i64| (f as f64 / fps * 1000.0).round() as i64;
    let mut o = String::from(";FFMETADATA1\n");
    for (i, (f, n)) in ms.iter().enumerate() {
        let e = ms.get(i + 1).map(|x| x.0).unwrap_or(to - from);
        let n: String = if n.trim().is_empty() { format!("Kapitel {}", i + 1) } else { n.clone() };
        let n: String = n.chars().flat_map(|c| if "=;#\\".contains(c) { vec!['\\', c] } else if c == '\n' { vec![' '] } else { vec![c] }).collect();
        o += &format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={n}\n", ms_of(*f), ms_of(e));
    }
    Some(o)
}

#[allow(clippy::too_many_arguments)]
fn video(project: &Project, tl: &Timeline, s: &RenderSettings, (from, to): (i64, i64), out: &str, wav: Option<&std::path::Path>, pr: &Mutex<Progress>, cancel: &AtomicBool) -> Result<(), String> {
    let fps = project.fps();
    let (w, h) = ((s.width as usize).max(2) / 2 * 2, (s.height as usize).max(2) / 2 * 2);
    let still = matches!(s.format, RenderFormat::PngSequence | RenderFormat::TiffSequence | RenderFormat::Gif);
    let hdr = if s.format.can_hdr() { project.settings.hdr() } else { 0 };
    let (codec, deep, alpha) = codec_args(s, hdr, project.settings.hdr_nits);
    let mut cmd = ffmpeg_cmd("ffmpeg");
    cmd.args(["-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", if deep { "rgba64le" } else { "rgba" }, "-s", &format!("{w}x{h}"), "-r", &fps_arg(fps), "-i", "-"]);
    let mut n = 1;
    if let Some(wp) = wav {
        cmd.arg("-i").arg(wp);
        n += 1;
    }
    let mut meta = None;
    if s.chapters && !still {
        if let Some(t) = chapters(tl, fps, from, to) {
            let p = std::env::temp_dir().join(format!("schnittwerk_kapitel_{}_{}.txt", std::process::id(), unique()));
            std::fs::write(&p, t).map_err(|e| e.to_string())?;
            cmd.args(["-f", "ffmetadata", "-i"]).arg(&p).args(["-map_metadata", &n.to_string(), "-map_chapters", &n.to_string()]);
            meta = Some(p);
        }
    }
    cmd.args(["-map", "0:v:0"]);
    if wav.is_some() {
        cmd.args(["-map", "1:a:0"]);
    }
    if s.format == RenderFormat::Gif {
        cmd.args(["-vf", "split[a][b];[a]palettegen[p];[b][p]paletteuse"]);
    } else if !still {
        // the pictures are BT.709: convert with the right matrix and say so in the file
        let (vf, m, p, t) = match hdr {
            0 => ("bt709", "bt709", "bt709", "bt709"),
            1 => ("bt2020", "bt2020nc", "bt2020", "smpte2084"),
            _ => ("bt2020", "bt2020nc", "bt2020", "arib-std-b67"),
        };
        // the pictures arrive without a tag: set it, otherwise some encoders write the wrong one
        cmd.args(["-vf", &format!("scale=out_color_matrix={vf}:out_range=limited:flags=bicubic+accurate_rnd+full_chroma_int,setparams=colorspace={m}:color_primaries={p}:color_trc={t}:range=tv")]);
        cmd.args(["-colorspace", m, "-color_primaries", p, "-color_trc", t, "-color_range", "tv"]);
    }
    cmd.args(&codec);
    if wav.is_some() {
        match s.format {
            f if f.ext() == "mov" => cmd.args(["-c:a", "pcm_s24le"]),
            RenderFormat::WebmVp9 => cmd.args(["-c:a", "libopus", "-b:a", &format!("{}k", s.audio_bitrate.min(256))]),
            _ => cmd.args(["-c:a", "aac", "-b:a", &format!("{}k", s.audio_bitrate)]),
        };
        cmd.args(["-shortest"]);
    }
    if s.format.ext() == "mp4" {
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.arg(out);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg konnte nicht gestartet werden: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("Keine Verbindung zu FFmpeg")?;
    // read messages all the time, otherwise a full pipe stops FFmpeg
    let mut err_pipe = child.stderr.take().ok_or("Keine Verbindung zu FFmpeg")?;
    let err_reader = std::thread::spawn(move || {
        let mut t = String::new();
        let _ = std::io::Read::read_to_string(&mut err_pipe, &mut t);
        t
    });
    let opts = RenderOpts { subtitles: s.burn_subtitles, burn_timecode: s.burn_timecode, burn_clipname: s.burn_clipname, alpha, sdr: hdr == 0, ..Default::default() };
    let total = to - from;
    {
        let mut p = pr.lock().unwrap();
        p.frames_total = total;
        p.stage = "Bilder werden gerechnet …".into();
    }
    // several renderers work on alternating blocks of frames; memory for waiting pictures is limited
    let workers = std::thread::available_parallelism().map(|n| n.get() / 6).unwrap_or(1).clamp(1, 4);
    let bytes = w * h * if deep { 8 } else { 4 };
    let block = ((900 << 20) / (workers * bytes)).clamp(2, 24) as i64;
    crate::gpu::wait_ready();
    crate::ofx::take_errors();
    let stop = AtomicBool::new(false);
    let mut failed: Option<String> = None;
    std::thread::scope(|sc| {
        let mut rx = vec![];
        for k in 0..workers as i64 {
            let (tx, r) = std::sync::mpsc::sync_channel::<Vec<u8>>(block as usize);
            rx.push(r);
            let (opts, stop) = (opts.clone(), &stop);
            sc.spawn(move || {
                crate::ofx::set_slot(k as usize);
                let renderer = Renderer::new(project, w, h, opts);
                let mut srcs = ExportSources::new(w, h);
                let mut b = from + k * block;
                while b < to {
                    for f in b..(b + block).min(to) {
                        if stop.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                            return;
                        }
                        if tx.send(renderer.render_bytes(tl, f, &mut srcs, deep)).is_err() {
                            return;
                        }
                    }
                    b += block * workers as i64;
                }
            });
        }
        for f in from..to {
            let k = ((f - from) / block) as usize % workers;
            let img = loop {
                if cancel.load(Ordering::Relaxed) {
                    failed = Some("Abgebrochen".into());
                    break None;
                }
                match rx[k].recv_timeout(std::time::Duration::from_millis(200)) {
                    Ok(i) => break Some(i),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => {
                        failed = Some(format!("Bild {f} konnte nicht berechnet werden"));
                        break None;
                    }
                }
            };
            let Some(img) = img else { break };
            if let Some(e) = crate::ofx::take_errors().first() {
                failed = Some(format!("{e} – der Film wäre ohne diesen Effekt"));
                break;
            }
            if stdin.write_all(&img).is_err() {
                failed = Some("FFmpeg hat die Verbindung beendet".into());
                break;
            }
            let mut p = pr.lock().unwrap();
            p.frames_done = f - from + 1;
            p.frac = (f - from + 1) as f32 / total as f32;
        }
        stop.store(true, Ordering::Relaxed);
        drop(rx);
    });
    crate::ofx::close_exports();
    drop(stdin);
    let cancelled = cancel.load(Ordering::Relaxed);
    if cancelled {
        let _ = child.kill();
    }
    let st = child.wait().map_err(|e| e.to_string())?;
    let err = err_reader.join().unwrap_or_default();
    if let Some(m) = meta {
        let _ = std::fs::remove_file(m);
    }
    if cancelled {
        return Err("Abgebrochen".into());
    }
    if !st.success() {
        let l = err.lines().filter(|l| !l.trim().is_empty()).next_back().unwrap_or("unbekannt").to_string();
        return Err(format!("FFmpeg-Fehler: {l}"));
    }
    match failed {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// two-pass EBU R128 loudness normalisation of a WAV file
fn loudnorm(src: &std::path::Path, dst: &std::path::Path, target: f32) -> Result<(), String> {
    let base = format!("loudnorm=I={target}:TP=-1.0:LRA=11");
    let out = ffmpeg_cmd("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(src)
        .args(["-af", &format!("{base}:print_format=json"), "-f", "null", "-"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("FFmpeg nicht gefunden: {e}"))?;
    let txt = String::from_utf8_lossy(&out.stderr);
    let get = |k: &str| -> Option<String> {
        let i = txt.rfind(&format!("\"{k}\""))?;
        let rest = &txt[i + k.len() + 2..];
        let a = rest.find('"')? + 1;
        let b = rest[a..].find('"')? + a;
        Some(rest[a..b].to_string())
    };
    let (Some(ii), Some(tp), Some(lra), Some(th), Some(off)) = (get("input_i"), get("input_tp"), get("input_lra"), get("input_thresh"), get("target_offset")) else {
        return Err("Lautheitsmessung fehlgeschlagen".into());
    };
    if ii.contains("inf") {
        // silence: nothing to normalise
        std::fs::copy(src, dst).map_err(|e| e.to_string())?;
        return Ok(());
    }
    let f = format!("{base}:measured_I={ii}:measured_TP={tp}:measured_LRA={lra}:measured_thresh={th}:offset={off}:linear=true");
    let st = ffmpeg_cmd("ffmpeg")
        .args(["-y", "-v", "error", "-nostdin", "-i"])
        .arg(src)
        .args(["-af", &f, "-ar", "48000", "-c:a", "pcm_s16le"])
        .arg(dst)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !st.success() {
        return Err("Lautheits-Normalisierung fehlgeschlagen".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn loudnorm_hits_target() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("shots").join("test");
        let src = root.join("ton.wav");
        if !src.exists() {
            return;
        }
        let dst = root.join("ton_norm.wav");
        super::loudnorm(&src, &dst, -16.0).unwrap();
        let out = crate::media::ffmpeg_cmd("ffmpeg").args(["-hide_banner", "-nostdin", "-i"]).arg(&dst).args(["-af", "ebur128", "-f", "null", "-"]).output().unwrap();
        let t = String::from_utf8_lossy(&out.stderr);
        let i = t.rfind("I:").unwrap();
        let v: f32 = t[i + 2..].split_whitespace().next().unwrap().parse().unwrap();
        assert!((v + 16.0).abs() < 1.0, "LUFS {v}");
    }
}
