//! Render jobs: composite every frame and pipe it to FFmpeg; mix audio offline.
use crate::audio::mix_offline;
use crate::media::{decode_audio, ffmpeg_cmd, write_wav, AudioCache};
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
        for c in tl.audio.iter().flat_map(|t| t.clips.iter()) {
            if let Some(m) = project.media(c.media) {
                if m.has_audio && cache.bufs.lock().unwrap().get(&m.id).and_then(|b| b.clone()).is_none() {
                    if let Some(b) = decode_audio(&m.path) {
                        cache.insert(m.id, b);
                    }
                }
            }
        }
        let samples = mix_offline(project, tl, cache, from, to, &|| cancel.load(Ordering::Relaxed));
        if cancel.load(Ordering::Relaxed) {
            return Err("Abgebrochen".into());
        }
        let wp = std::env::temp_dir().join(format!("schnittwerk_mix_{}.wav", job.id));
        write_wav(&wp.to_string_lossy(), &samples, crate::media::SR).map_err(|e| e.to_string())?;
        if s.loudness_target < 0.0 {
            pr.lock().unwrap().stage = format!("Lautheit wird auf {:.0} LUFS gebracht …", s.loudness_target);
            let np = std::env::temp_dir().join(format!("schnittwerk_mix_{}_norm.wav", job.id));
            loudnorm(&wp, &np, s.loudness_target)?;
            let _ = std::fs::remove_file(&wp);
            wav_path = Some(np);
        } else {
            wav_path = Some(wp);
        }
    }
    if !want_video {
        let wp = wav_path.ok_or("Weder Bild noch Ton ausgewählt")?;
        pr.lock().unwrap().stage = "Audiodatei wird geschrieben …".into();
        let mut cmd = ffmpeg_cmd("ffmpeg");
        cmd.args(["-y", "-v", "error", "-i"]).arg(&wp);
        if s.format == RenderFormat::Mp3Audio {
            cmd.args(["-c:a", "libmp3lame", "-b:a", &format!("{}k", s.audio_bitrate)]);
        } else {
            cmd.args(["-c:a", "pcm_s24le"]);
        }
        let st = cmd.arg(&out).stdin(Stdio::null()).status().map_err(|e| format!("FFmpeg nicht gefunden: {e}"))?;
        let _ = std::fs::remove_file(&wp);
        if !st.success() {
            return Err("FFmpeg konnte die Audiodatei nicht schreiben".into());
        }
        return Ok(());
    }
    // --- video
    let (w, h) = ((s.width as usize).max(2) / 2 * 2, (s.height as usize).max(2) / 2 * 2);
    let mut cmd = ffmpeg_cmd("ffmpeg");
    cmd.args(["-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-r", &format!("{fps}"), "-i", "-"]);
    if let Some(wp) = &wav_path {
        cmd.arg("-i").arg(wp);
    }
    let crf = |hi: u8, lo: u8| -> String {
        let q = s.quality.clamp(1, 100) as f32 / 100.0;
        format!("{}", (lo as f32 + (hi as f32 - lo as f32) * (1.0 - q)).round() as u8)
    };
    match s.format {
        RenderFormat::Mp4H264 | RenderFormat::MkvH264 => {
            cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "medium"]);
            if s.use_bitrate {
                cmd.args(["-b:v", &format!("{}k", s.bitrate_kbps)]);
            } else {
                cmd.args(["-crf", &crf(32, 14)]);
            }
        }
        RenderFormat::Mp4H265 => {
            cmd.args(["-c:v", "libx265", "-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-preset", "medium"]);
            if s.use_bitrate {
                cmd.args(["-b:v", &format!("{}k", s.bitrate_kbps)]);
            } else {
                cmd.args(["-crf", &crf(34, 16)]);
            }
        }
        RenderFormat::MovProRes => {
            cmd.args(["-c:v", "prores_ks", "-profile:v", "3", "-pix_fmt", "yuv422p10le"]);
        }
        RenderFormat::MovDnxhr => {
            cmd.args(["-c:v", "dnxhd", "-profile:v", "dnxhr_hq", "-pix_fmt", "yuv422p"]);
        }
        RenderFormat::PngSequence => {
            cmd.args(["-c:v", "png"]);
        }
        RenderFormat::TiffSequence => {
            cmd.args(["-c:v", "tiff", "-pix_fmt", "rgb24"]);
        }
        RenderFormat::Gif => {
            cmd.args(["-vf", "split[a][b];[a]palettegen[p];[b][p]paletteuse"]);
        }
        _ => {}
    }
    if wav_path.is_some() {
        match s.format {
            RenderFormat::MovProRes | RenderFormat::MovDnxhr => {
                cmd.args(["-c:a", "pcm_s24le"]);
            }
            _ => {
                cmd.args(["-c:a", "aac", "-b:a", &format!("{}k", s.audio_bitrate)]);
            }
        }
        cmd.args(["-shortest"]);
    }
    if s.format == RenderFormat::Mp4H264 || s.format == RenderFormat::Mp4H265 {
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.arg(&out);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg konnte nicht gestartet werden: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("Keine Verbindung zu FFmpeg")?;
    let renderer = Renderer::new(project, w, h, RenderOpts { subtitles: s.burn_subtitles, burn_timecode: s.burn_timecode, burn_clipname: s.burn_clipname, ..Default::default() });
    let mut srcs = ExportSources { decoders: Default::default(), images: Default::default(), w, h };
    let total = to - from;
    {
        let mut p = pr.lock().unwrap();
        p.frames_total = total;
        p.stage = "Bilder werden gerechnet …".into();
    }
    let mut failed = None;
    for f in from..to {
        if cancel.load(Ordering::Relaxed) {
            failed = Some("Abgebrochen".to_string());
            break;
        }
        let img = renderer.render(tl, f, &mut srcs);
        let bytes = img.to_rgba8();
        if stdin.write_all(&bytes).is_err() {
            failed = Some("FFmpeg hat die Verbindung beendet".into());
            break;
        }
        let mut p = pr.lock().unwrap();
        p.frames_done = f - from + 1;
        p.frac = (f - from + 1) as f32 / total as f32;
    }
    drop(stdin);
    if failed.is_some() {
        let _ = child.kill();
    }
    let outp = child.wait_with_output().map_err(|e| e.to_string())?;
    if let Some(wp) = wav_path {
        let _ = std::fs::remove_file(wp);
    }
    if let Some(e) = failed {
        return Err(e);
    }
    if !outp.status.success() {
        let err = String::from_utf8_lossy(&outp.stderr);
        return Err(format!("FFmpeg-Fehler: {}", err.lines().last().unwrap_or("unbekannt")));
    }
    Ok(())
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
