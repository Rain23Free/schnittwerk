//! Clip processing through FFmpeg: video stabilisation and audio noise reduction.
//! The result becomes a new media item; the selected clips are switched to it.
use crate::app::*;
use crate::model::*;
use crate::tools::{ToolJob, ToolProgress};
use egui::{vec2, Context};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ProcKind {
    Stabilize,
    Denoise,
}
impl ProcKind {
    pub fn name(self) -> &'static str {
        match self {
            ProcKind::Stabilize => "Stabilisieren",
            ProcKind::Denoise => "Ton entrauschen",
        }
    }
}

pub struct ProcJob {
    pub job: ToolJob,
    pub kind: ProcKind,
    /// media id → clip ids that should switch to the result
    pub clips: Vec<(Id, Vec<Id>)>,
    pub rx: std::sync::mpsc::Receiver<(Id, String)>,
}

fn run_pass(inp: crate::media::Input, args: &[String], cwd: &Path, dur: f64, base: f64, weight: f64, pr: &Mutex<ToolProgress>, cancel: &AtomicBool) -> Result<(), String> {
    let mut child = crate::media::ffmpeg_cmd("ffmpeg")
        .args(["-y", "-v", "error", "-nostdin"])
        .args(&inp.args)
        .args(args)
        .current_dir(cwd)
        .stdin(inp.stdin())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("FFmpeg nicht startbar: {e}"))?;
    inp.send(&mut child);
    if let Some(out) = child.stdout.take() {
        use std::io::BufRead;
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                return Err("Abgebrochen".into());
            }
            if let Some(v) = line.strip_prefix("out_time_ms=") {
                if let Ok(us) = v.trim().parse::<f64>() {
                    let f = (us / 1e6 / dur.max(0.1)).clamp(0.0, 1.0);
                    pr.lock().unwrap().done = ((base + f * weight) * 1000.0) as u64;
                }
            }
        }
    }
    let st = child.wait().map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Abgebrochen".into());
    }
    if !st.success() {
        return Err("FFmpeg hat einen Fehler gemeldet".into());
    }
    Ok(())
}

fn process_one(kind: ProcKind, m: &MediaItem, dst: &Path, dur: f64, strength: f32, base: f64, pr: &Mutex<ToolProgress>, cancel: &AtomicBool) -> Result<(), String> {
    let dir = dst.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = dst.file_name().unwrap().to_string_lossy().to_string();
    let tmp = format!("{name}.part.{}", dst.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default());
    let s = |x: &str| x.to_string();
    let film = || crate::media::Input::picture(m, usize::MAX / 4, 0.0, m.duration);
    match kind {
        ProcKind::Stabilize => {
            let trf = format!("{name}.trf");
            let shak = (3.0 + strength * 7.0).round() as i32;
            let smooth = (5.0 + strength * 40.0).round() as i32;
            pr.lock().unwrap().stage = "Bewegung wird analysiert".into();
            let a1 = vec![s("-vf"), format!("vidstabdetect=shakiness={shak}:accuracy=12:result={trf}"), s("-f"), s("null"), s("-progress"), s("pipe:1"), s("-")];
            run_pass(film(), &a1, dir, dur, base, dur * 0.5, pr, cancel)?;
            pr.lock().unwrap().stage = "Bild wird stabilisiert".into();
            let a2 = vec![
                s("-vf"),
                format!("vidstabtransform=input={trf}:smoothing={smooth}:zoom=0:optzoom=1,unsharp=5:5:0.6:3:3:0.3{}", film().tag),
                s("-c:v"),
                s("libx264"),
                s("-preset"),
                s("medium"),
                s("-crf"),
                s("15"),
                s("-pix_fmt"),
                // the wide log picture of a RAW recording needs finer steps
                s(if m.ext.raw.is_some() { "yuv420p10le" } else { "yuv420p" }),
                s("-c:a"),
                s("aac"),
                s("-b:a"),
                s("320k"),
                s("-progress"),
                s("pipe:1"),
                tmp.clone(),
            ];
            let r = run_pass(film(), &a2, dir, dur, base + dur * 0.5, dur * 0.5, pr, cancel);
            let _ = std::fs::remove_file(dir.join(&trf));
            r?;
        }
        ProcKind::Denoise => {
            pr.lock().unwrap().stage = "Rauschen wird entfernt".into();
            let nr = (6.0 + strength * 24.0).round() as i32;
            let a = vec![s("-vn"), s("-af"), format!("highpass=f=70,afftdn=nr={nr}:nf=-35:tn=1"), s("-ac"), s("2"), s("-ar"), s("48000"), s("-c:a"), s("pcm_s16le"), s("-progress"), s("pipe:1"), tmp.clone()];
            run_pass(crate::media::Input::sound(m), &a, dir, dur, base, dur, pr, cancel)?;
        }
    }
    std::fs::rename(dir.join(&tmp), dst).map_err(|e| e.to_string())?;
    Ok(())
}

impl App {
    /// process the media of the selected timeline clips
    pub fn start_process(&mut self, kind: ProcKind, strength: f32) {
        if self.proc_job.is_some() {
            self.notify("Eine Verarbeitung läuft bereits – Fortschritt unten rechts");
            return;
        }
        let tl = self.tl().clone();
        let want_track = match kind {
            ProcKind::Stabilize => TrackKind::Video,
            ProcKind::Denoise => TrackKind::Audio,
        };
        let mut groups: Vec<(Id, Vec<Id>)> = vec![];
        for c in tl.all_clips().filter(|c| self.sel.contains(&c.id)) {
            // video clip selected for denoise: use its linked audio clips
            let mut cands = vec![c.clone()];
            if tl.find_clip(c.id).map(|x| x.0) != Some(want_track) {
                cands = tl.all_clips().filter(|o| c.link.is_some() && o.link == c.link && tl.find_clip(o.id).map(|x| x.0) == Some(want_track)).cloned().collect();
            }
            for cc in cands {
                let Some(m) = self.project.media(cc.media) else { continue };
                let ok = match kind {
                    ProcKind::Stabilize => m.kind == MediaKind::Video,
                    ProcKind::Denoise => m.has_audio && !m.path.is_empty(),
                };
                if !ok {
                    continue;
                }
                match groups.iter_mut().find(|g| g.0 == m.id) {
                    Some(g) => {
                        if !g.1.contains(&cc.id) {
                            g.1.push(cc.id)
                        }
                    }
                    None => groups.push((m.id, vec![cc.id])),
                }
            }
        }
        if groups.is_empty() {
            self.notify(match kind {
                ProcKind::Stabilize => "Bitte einen Videoclip (Datei) in der Timeline auswählen",
                ProcKind::Denoise => "Bitte einen Clip mit Ton in der Timeline auswählen",
            });
            return;
        }
        let dir = data_dir().join("Verarbeitet");
        let items: Vec<(Id, MediaItem, PathBuf, f64)> = groups
            .iter()
            .filter_map(|(mid, _)| self.project.media(*mid))
            .map(|m| {
                let stem = Path::new(&m.path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "clip".into());
                let (suffix, ext) = match kind {
                    ProcKind::Stabilize => ("stabil", "mp4"),
                    ProcKind::Denoise => ("entrauscht", "wav"),
                };
                let n = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0) % 100000) as u32;
                (m.id, m.clone(), dir.join(format!("{stem}_{suffix}_{n:05}.{ext}")), m.duration)
            })
            .collect();
        let total: f64 = items.iter().map(|i| i.3).sum();
        let progress = Arc::new(Mutex::new(ToolProgress { stage: kind.name().into(), total: (total * 1000.0).max(1.0) as u64, started: Some(std::time::Instant::now()), ..Default::default() }));
        let cancel = Arc::new(AtomicBool::new(false));
        let (pr, cn) = (progress.clone(), cancel.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut base = 0.0;
            let n = items.len();
            for (k, (mid, m, dst, dur)) in items.into_iter().enumerate() {
                pr.lock().unwrap().file = format!("{} ({}/{n})", Path::new(&m.path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), k + 1);
                match process_one(kind, &m, &dst, dur, strength, base, &pr, &cn) {
                    Ok(()) => {
                        let _ = tx.send((mid, dst.to_string_lossy().to_string()));
                    }
                    Err(e) => {
                        let mut p = pr.lock().unwrap();
                        p.error = Some(e);
                        p.finished = true;
                        return;
                    }
                }
                base += dur;
            }
            pr.lock().unwrap().finished = true;
        });
        self.proc_job = Some(ProcJob { job: ToolJob { progress, cancel }, kind, clips: groups, rx });
        self.notify(format!("{} gestartet …", kind.name()));
    }

    pub fn poll_process(&mut self) {
        let Some(pj) = &self.proc_job else { return };
        let mut got = vec![];
        while let Ok(x) = pj.rx.try_recv() {
            got.push(x);
        }
        let kind = pj.kind;
        let groups = pj.clips.clone();
        for (mid, path) in got {
            match crate::media::probe(&path) {
                Ok(mut m) => {
                    let orig = self.project.media(mid).cloned();
                    m.id = self.project.id();
                    m.bin = orig.as_ref().map(|o| o.bin).unwrap_or(1);
                    m.name = format!("{} ({})", orig.as_ref().map(|o| o.name.as_str()).unwrap_or("Clip"), if kind == ProcKind::Stabilize { "stabilisiert" } else { "entrauscht" });
                    if let Some(o) = &orig {
                        m.color = o.color;
                        m.comments = o.comments.clone();
                        if kind == ProcKind::Stabilize {
                            // same colours as the original; RAW was developed to the wide log picture
                            m.ext.input_cs = match &o.ext.raw {
                                Some(r) if r.log => 0,
                                Some(_) => 9,
                                None => o.ext.input_cs,
                            };
                        }
                    }
                    let nid = m.id;
                    self.project.media.push(m);
                    if let Some((_, clips)) = groups.iter().find(|g| g.0 == mid) {
                        for cid in clips {
                            if let Some(c) = self.tlm().clip_mut(*cid) {
                                c.media = nid;
                                if kind == ProcKind::Stabilize {
                                    c.name += " (stabil)";
                                }
                            }
                        }
                    }
                    self.label(kind.name());
                }
                Err(e) => self.notify(format!("Ergebnis nicht lesbar: {e}")),
            }
        }
        let (fin, err) = {
            let p = self.proc_job.as_ref().unwrap().job.progress.lock().unwrap();
            (p.finished, p.error.clone())
        };
        if fin {
            self.proc_job = None;
            self.notify(match err {
                Some(e) => format!("{}: {e}", kind.name()),
                None => format!("{} fertig – die Clips nutzen jetzt die bearbeitete Datei (Original bleibt im Media Pool)", kind.name()),
            });
        }
    }

    pub fn proc_window(&mut self, ctx: &Context) {
        let Some(pj) = &self.proc_job else { return };
        let mut stop = false;
        egui::Window::new(format!("{} läuft", pj.kind.name())).collapsible(true).resizable(false).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-12.0, -200.0)).default_width(320.0).show(ctx, |ui| {
            stop = crate::tools::progress_ui(ui, &pj.job, false);
        });
        if stop {
            self.notify("Wird abgebrochen …");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stabilize_and_denoise() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("shots");
        let src = root.join("test").join("cam1.mp4");
        if !src.exists() {
            return;
        }
        let pr = Mutex::new(ToolProgress { total: 20000, ..Default::default() });
        let cancel = AtomicBool::new(false);
        let out = root.join("proc_test").join("cam1_stabil.mp4");
        let sm = crate::media::probe(&src.to_string_lossy()).unwrap();
        process_one(ProcKind::Stabilize, &sm, &out, 10.0, 0.5, 0.0, &pr, &cancel).unwrap();
        let m = crate::media::probe(&out.to_string_lossy()).unwrap();
        assert!((m.duration - 10.0).abs() < 0.2);
        let out2 = root.join("proc_test").join("cam1_entrauscht.wav");
        process_one(ProcKind::Denoise, &sm, &out2, 10.0, 0.5, 10.0, &pr, &cancel).unwrap();
        let m2 = crate::media::probe(&out2.to_string_lossy()).unwrap();
        assert!(m2.has_audio && !m2.has_video);
    }
}
