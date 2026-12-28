//! Media tools: clone (verified copy of camera cards) and proxy generation.
use crate::app::*;
use crate::model::*;
use egui::{vec2, Color32, Context, RichText};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct ToolProgress {
    pub done: u64,
    pub total: u64,
    pub stage: String,
    pub file: String,
    pub finished: bool,
    pub error: Option<String>,
    pub report: String,
    pub started: Option<std::time::Instant>,
}

pub struct ToolJob {
    pub progress: Arc<Mutex<ToolProgress>>,
    pub cancel: Arc<AtomicBool>,
}

pub struct CloneUi {
    pub src: String,
    pub dests: Vec<String>,
    pub verify: bool,
    pub job: Option<ToolJob>,
}

/// 64-bit FNV-1a, streaming
#[derive(Clone, Copy)]
struct Fnv(u64);
impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf29ce484222325)
    }
    fn update(&mut self, b: &[u8]) {
        let mut h = self.0;
        for x in b {
            h ^= *x as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        self.0 = h;
    }
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        v.sort();
        for p in v {
            if p.is_dir() {
                walk_files(&p, out);
            } else {
                out.push(p);
            }
        }
    }
}

fn hash_file(p: &Path, pr: &Mutex<ToolProgress>, cancel: &AtomicBool) -> Result<u64, String> {
    let mut f = std::fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut h = Fnv::new();
    let mut buf = vec![0u8; 4 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Abgebrochen".into());
        }
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        pr.lock().unwrap().done += n as u64;
    }
    Ok(h.0)
}

fn run_clone(src: PathBuf, dests: Vec<PathBuf>, verify: bool, pr: &Mutex<ToolProgress>, cancel: &AtomicBool) -> Result<(), String> {
    let mut files = vec![];
    walk_files(&src, &mut files);
    if files.is_empty() {
        return Err("Im Quellordner sind keine Dateien".into());
    }
    let bytes: u64 = files.iter().map(|f| f.metadata().map(|m| m.len()).unwrap_or(0)).sum();
    // read once + write to every destination, then read every copy again to verify
    let total = bytes + if verify { bytes * dests.len() as u64 } else { 0 };
    {
        let mut p = pr.lock().unwrap();
        p.total = total.max(1);
        p.stage = "Kopieren".into();
    }
    let base = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Klon".into());
    let mut report = format!("Klonbericht – {}\r\nQuelle: {}\r\n{} Dateien, {:.2} GB\r\n\r\n", now_string(), src.display(), files.len(), bytes as f64 / 1e9);
    let mut hashes = vec![];
    for f in &files {
        let rel = f.strip_prefix(&src).unwrap_or(f).to_path_buf();
        pr.lock().unwrap().file = rel.to_string_lossy().to_string();
        let mut outs = vec![];
        for d in &dests {
            let target = d.join(&base).join(&rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("Ordner {} nicht anlegbar: {e}", parent.display()))?;
            }
            outs.push(std::io::BufWriter::with_capacity(4 << 20, std::fs::File::create(&target).map_err(|e| format!("{}: {e}", target.display()))?));
        }
        let mut inp = std::fs::File::open(f).map_err(|e| format!("{}: {e}", f.display()))?;
        let mut h = Fnv::new();
        let mut buf = vec![0u8; 4 << 20];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Abgebrochen – die Kopie ist unvollständig".into());
            }
            let n = inp.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            for o in outs.iter_mut() {
                o.write_all(&buf[..n]).map_err(|e| format!("Schreiben fehlgeschlagen (Platte voll?): {e}"))?;
            }
            pr.lock().unwrap().done += n as u64;
        }
        for o in outs.iter_mut() {
            o.flush().map_err(|e| e.to_string())?;
        }
        hashes.push((rel, h.0));
    }
    if verify {
        pr.lock().unwrap().stage = "Prüfen".into();
        for d in &dests {
            for (rel, want) in &hashes {
                pr.lock().unwrap().file = rel.to_string_lossy().to_string();
                let got = hash_file(&d.join(&base).join(rel), pr, cancel)?;
                if got != *want {
                    return Err(format!("Prüfsumme stimmt nicht: {} in {}", rel.display(), d.display()));
                }
            }
        }
    }
    for (rel, h) in &hashes {
        report += &format!("{:016x}  {}\r\n", h, rel.display());
    }
    report += if verify { "\r\nAlle Kopien geprüft: identisch.\r\n" } else { "\r\nOhne Prüfung kopiert.\r\n" };
    for d in &dests {
        let _ = std::fs::write(d.join(&base).join("Klonbericht.txt"), &report);
    }
    pr.lock().unwrap().report = format!("{} Dateien ({:.2} GB) nach {} Ziel(en) kopiert{}", files.len(), bytes as f64 / 1e9, dests.len(), if verify { " und geprüft" } else { "" });
    Ok(())
}

pub fn start_clone(src: PathBuf, dests: Vec<PathBuf>, verify: bool) -> ToolJob {
    let progress = Arc::new(Mutex::new(ToolProgress { stage: "Vorbereiten".into(), started: Some(std::time::Instant::now()), ..Default::default() }));
    let cancel = Arc::new(AtomicBool::new(false));
    let (pr, cn) = (progress.clone(), cancel.clone());
    std::thread::spawn(move || {
        let r = run_clone(src, dests, verify, &pr, &cn);
        let mut p = pr.lock().unwrap();
        p.finished = true;
        if let Err(e) = r {
            p.error = Some(e);
        }
    });
    ToolJob { progress, cancel }
}

/// proxies: (media id, source, target path)
pub fn start_proxies(items: Vec<(Id, MediaItem, String)>, done_tx: std::sync::mpsc::Sender<(Id, String)>) -> ToolJob {
    let total_ms: u64 = items.iter().map(|i| (i.1.duration * 1000.0) as u64).sum();
    let progress = Arc::new(Mutex::new(ToolProgress { stage: "Arbeitskopien".into(), total: total_ms.max(1), started: Some(std::time::Instant::now()), ..Default::default() }));
    let cancel = Arc::new(AtomicBool::new(false));
    let (pr, cn) = (progress.clone(), cancel.clone());
    std::thread::spawn(move || {
        let mut base = 0u64;
        let n = items.len();
        for (k, (id, m, dst)) in items.into_iter().enumerate() {
            let (src, dur) = (m.path.clone(), m.duration);
            if cn.load(Ordering::Relaxed) {
                break;
            }
            pr.lock().unwrap().file = format!("{} ({}/{n})", Path::new(&src).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), k + 1);
            if let Some(parent) = Path::new(&dst).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let tmp = format!("{dst}.part.mp4");
            let i = crate::media::Input::picture(&m, 540, 0.0, dur);
            let child = crate::media::ffmpeg_cmd("ffmpeg")
                .args(["-y", "-v", "error", "-nostdin"])
                .args(&i.args)
                .args(["-map", "0:v:0", "-vf", &format!("scale=-2:540{}", i.tag), "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-g", "10", "-pix_fmt", "yuv420p", "-an", "-progress", "pipe:1", &tmp])
                .stdin(i.stdin())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn();
            let mut child = match child {
                Ok(c) => c,
                Err(e) => {
                    let mut p = pr.lock().unwrap();
                    p.error = Some(format!("FFmpeg nicht startbar: {e}"));
                    p.finished = true;
                    return;
                }
            };
            i.send(&mut child);
            if let Some(out) = child.stdout.take() {
                use std::io::BufRead;
                for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                    if cn.load(Ordering::Relaxed) {
                        let _ = child.kill();
                        break;
                    }
                    if let Some(v) = line.strip_prefix("out_time_ms=") {
                        if let Ok(us) = v.trim().parse::<u64>() {
                            pr.lock().unwrap().done = base + (us / 1000).min((dur * 1000.0) as u64);
                        }
                    }
                }
            }
            let ok = child.wait().map(|s| s.success()).unwrap_or(false);
            base += (dur * 1000.0) as u64;
            pr.lock().unwrap().done = base;
            if ok && !cn.load(Ordering::Relaxed) && std::fs::rename(&tmp, &dst).is_ok() {
                let _ = done_tx.send((id, dst));
            } else {
                let _ = std::fs::remove_file(&tmp);
                if !cn.load(Ordering::Relaxed) {
                    pr.lock().unwrap().error = Some(format!("Arbeitskopie für {} fehlgeschlagen", Path::new(&src).display()));
                }
            }
        }
        let mut p = pr.lock().unwrap();
        if cn.load(Ordering::Relaxed) {
            p.error = Some("Abgebrochen".into());
        }
        p.finished = true;
    });
    ToolJob { progress, cancel }
}

fn eta(p: &ToolProgress) -> String {
    let Some(st) = p.started else { return String::new() };
    let f = p.done as f64 / p.total.max(1) as f64;
    let el = st.elapsed().as_secs_f64();
    if f < 0.02 || el < 1.0 {
        return "Restzeit wird berechnet …".into();
    }
    let rest = el / f - el;
    format!("noch ca. {}:{:02} min", (rest / 60.0) as u64, rest as u64 % 60)
}

pub fn progress_ui(ui: &mut egui::Ui, job: &ToolJob, unit_bytes: bool) -> bool {
    let p = job.progress.lock().unwrap();
    let f = p.done as f32 / p.total.max(1) as f32;
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new());
        ui.label(RichText::new(format!("{} … {:.0} %", p.stage, f * 100.0)).strong());
    });
    ui.add(egui::ProgressBar::new(f).desired_width(ui.available_width()));
    if unit_bytes {
        ui.label(RichText::new(format!("{:.2} / {:.2} GB · {}", p.done as f64 / 1e9, p.total as f64 / 1e9, eta(&p))).size(11.0).color(TXT_DIM));
    } else {
        ui.label(RichText::new(eta(&p)).size(11.0).color(TXT_DIM));
    }
    ui.label(RichText::new(&p.file).size(11.0).color(TXT_DIM));
    drop(p);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    let stop = ui.button("Abbrechen").clicked();
    if stop {
        job.cancel.store(true, Ordering::Relaxed);
    }
    stop
}

impl App {
    pub fn open_clone(&mut self) {
        if self.clone_ui.is_none() {
            self.clone_ui = Some(CloneUi { src: String::new(), dests: vec![String::new()], verify: true, job: None });
        }
    }

    pub fn clone_window(&mut self, ctx: &Context) {
        let Some(mut cu) = self.clone_ui.take() else { return };
        let mut open = true;
        let mut finished_msg = None;
        egui::Window::new("Medien klonen").collapsible(false).resizable(true).default_width(520.0).open(&mut open).show(ctx, |ui| {
            ui.label(RichText::new("Kopiert eine Kamerakarte oder einen Ordner gleichzeitig auf ein oder mehrere Ziele und prüft jede Kopie Bit für Bit.").size(11.5).color(TXT_DIM));
            ui.add_space(4.0);
            let busy = cu.job.is_some();
            ui.add_enabled_ui(!busy, |ui| {
                egui::Grid::new("clonegrid").num_columns(3).show(ui, |ui| {
                    ui.label("Quelle");
                    ui.add(egui::TextEdit::singleline(&mut cu.src).desired_width(320.0).hint_text("z. B. die Speicherkarte E:\\"));
                    if ui.button("Wählen …").clicked() {
                        if let Some(p) = crate::dlg::file().set_title("Quelle wählen").pick_folder() {
                            cu.src = p.to_string_lossy().to_string();
                        }
                    }
                    ui.end_row();
                    let mut remove = None;
                    let n = cu.dests.len();
                    for (i, d) in cu.dests.iter_mut().enumerate() {
                        ui.label(format!("Ziel {}", i + 1));
                        ui.add(egui::TextEdit::singleline(d).desired_width(320.0).hint_text("Ordner auf der Arbeits- oder Sicherungsplatte"));
                        ui.horizontal(|ui| {
                            if ui.button("Wählen …").clicked() {
                                if let Some(p) = crate::dlg::file().set_title("Ziel wählen").pick_folder() {
                                    *d = p.to_string_lossy().to_string();
                                }
                            }
                            if n > 1 && ui.small_button("✖").clicked() {
                                remove = Some(i);
                            }
                        });
                        ui.end_row();
                    }
                    if let Some(i) = remove {
                        cu.dests.remove(i);
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("+ Weiteres Ziel").clicked() {
                        cu.dests.push(String::new());
                    }
                    ui.checkbox(&mut cu.verify, "Kopien prüfen (Prüfsumme)");
                });
            });
            ui.separator();
            if let Some(job) = &cu.job {
                let fin = job.progress.lock().unwrap().finished;
                if fin {
                    let p = job.progress.lock().unwrap();
                    finished_msg = Some(match &p.error {
                        Some(e) => Err(e.clone()),
                        None => Ok(p.report.clone()),
                    });
                } else {
                    progress_ui(ui, job, true);
                }
            } else {
                let src_ok = !cu.src.trim().is_empty() && Path::new(cu.src.trim()).is_dir();
                let dests: Vec<&String> = cu.dests.iter().filter(|d| !d.trim().is_empty()).collect();
                if !src_ok && !cu.src.trim().is_empty() {
                    ui.colored_label(Color32::from_rgb(230, 120, 90), "Quellordner nicht gefunden");
                }
                let r = ui.add_enabled(src_ok && !dests.is_empty(), egui::Button::new(RichText::new("▶ Klonen starten").strong()).min_size(vec2(160.0, 28.0)));
                if r.clicked() {
                    let src = PathBuf::from(cu.src.trim());
                    let ds: Vec<PathBuf> = dests.iter().map(|d| PathBuf::from(d.trim())).collect();
                    if ds.iter().any(|d| d.starts_with(&src)) {
                        self.notify("Ein Ziel liegt im Quellordner – bitte ein anderes Ziel wählen");
                    } else {
                        cu.job = Some(start_clone(src, ds, cu.verify));
                        self.notify("Klonen gestartet");
                    }
                }
            }
        });
        if let Some(m) = finished_msg {
            cu.job = None;
            match m {
                Ok(r) => {
                    self.notify(format!("Klonen fertig: {r}"));
                    self.dialog = Some(Dialog::Message { title: "Klonen fertig".into(), text: format!("{r}.\nIn jedem Ziel liegt ein „Klonbericht.txt“ mit allen Prüfsummen.") });
                }
                Err(e) => {
                    self.dialog = Some(Dialog::Message { title: "Klonen fehlgeschlagen".into(), text: e });
                }
            }
        }
        if !open {
            if let Some(j) = &cu.job {
                j.cancel.store(true, Ordering::Relaxed);
                self.notify("Klonen abgebrochen");
            }
            return;
        }
        self.clone_ui = Some(cu);
    }

    /// generate proxies for the selected (or all) video media
    pub fn create_proxies(&mut self, all: bool) {
        if self.proxy_job.is_some() {
            self.notify("Erzeugen der Arbeitskopien läuft bereits – Fortschritt unten rechts");
            return;
        }
        let dir = data_dir().join("Proxies");
        let items: Vec<(Id, MediaItem, String)> = self
            .project
            .media
            .iter()
            .filter(|m| m.kind == MediaKind::Video && !m.path.is_empty() && (all || self.sel_media.contains(&m.id)))
            .filter(|m| m.proxy.as_ref().is_none_or(|p| !Path::new(p).exists()))
            .map(|m| {
                let stem = Path::new(&m.path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "clip".into());
                let mut h = Fnv::new();
                h.update(m.path.as_bytes());
                if let Some(r) = &m.ext.raw {
                    h.update(format!("{r:?}").as_bytes());
                }
                (m.id, m.clone(), dir.join(format!("{stem}_{:08x}_proxy.mp4", h.0 as u32)).to_string_lossy().to_string())
            })
            .collect();
        if items.is_empty() {
            self.notify(if all { "Alle Videos haben schon Arbeitskopien" } else { "Bitte Videoclips im Media Pool auswählen (oder „für alle“ wählen)" });
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let n = items.len();
        self.proxy_job = Some((start_proxies(items, tx), rx));
        self.notify(format!("Arbeitskopien für {n} Clip(s) werden erzeugt …"));
    }

    pub fn poll_proxies(&mut self) {
        let Some((job, rx)) = &self.proxy_job else { return };
        let mut got = vec![];
        while let Ok(x) = rx.try_recv() {
            got.push(x);
        }
        let (fin, err) = {
            let p = job.progress.lock().unwrap();
            (p.finished, p.error.clone())
        };
        let n = got.len();
        for (id, path) in got {
            if let Some(m) = self.project.media_mut(id) {
                m.proxy = Some(path);
            }
        }
        if n > 0 {
            self.dirty = true;
        }
        if fin {
            self.proxy_job = None;
            self.busy = None;
            self.notify(match err {
                Some(e) => format!("Arbeitskopien: {e}"),
                None => "Arbeitskopien fertig – Wiedergabe nutzt sie automatisch".into(),
            });
        } else {
            let p = job.progress.lock().unwrap();
            self.busy = Some((format!("Arbeitskopie {:.0} % – {}", p.done as f32 * 100.0 / p.total.max(1) as f32, p.file), std::time::Instant::now()));
        }
    }

    /// small floating progress window while proxies are generated (with "Abbrechen")
    pub fn proxy_window(&mut self, ctx: &Context) {
        let Some((job, _)) = &self.proxy_job else { return };
        let mut stop = false;
        egui::Window::new("Arbeitskopien werden erzeugt").collapsible(true).resizable(false).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-12.0, -60.0)).default_width(320.0).show(ctx, |ui| {
            stop = progress_ui(ui, job, false);
        });
        if stop {
            self.notify("Erzeugen der Arbeitskopien wird abgebrochen …");
        }
    }

    pub fn delete_proxies(&mut self) {
        let mut n = 0;
        for m in self.project.media.iter_mut().filter(|m| self.sel_media.contains(&m.id) || self.sel_media.is_empty()) {
            if let Some(p) = m.proxy.take() {
                let _ = std::fs::remove_file(&p);
                n += 1;
            }
        }
        self.dirty = true;
        self.notify(format!("{n} Arbeitskopie(n) gelöscht"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clone_and_verify() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("shots");
        let src = root.join("test");
        if !src.is_dir() {
            return;
        }
        let d1 = root.join("klon_a");
        let d2 = root.join("klon_b");
        let pr = Mutex::new(ToolProgress::default());
        let cancel = AtomicBool::new(false);
        run_clone(src.clone(), vec![d1.clone(), d2.clone()], true, &pr, &cancel).unwrap();
        let p = pr.lock().unwrap();
        assert_eq!(p.done, p.total);
        assert!(d1.join("test").join("Klonbericht.txt").exists());
        assert_eq!(std::fs::read(src.join("cam1.mp4")).unwrap(), std::fs::read(d2.join("test").join("cam1.mp4")).unwrap());
    }
}

#[cfg(test)]
mod proxy_tests {
    use super::*;
    #[test]
    fn makes_proxy() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("shots");
        let src = root.join("test").join("cam1.mp4");
        if !src.exists() {
            return;
        }
        let dst = root.join("proxy_test").join("cam1_proxy.mp4");
        let (tx, rx) = std::sync::mpsc::channel();
        let job = start_proxies(vec![(1, crate::media::probe(&src.to_string_lossy()).unwrap(), dst.to_string_lossy().to_string())], tx);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if job.progress.lock().unwrap().finished {
                break;
            }
        }
        assert!(job.progress.lock().unwrap().error.is_none());
        assert_eq!(rx.try_recv().unwrap().0, 1);
        let m = crate::media::probe(&dst.to_string_lossy()).unwrap();
        assert_eq!(m.height, 540);
    }
}
