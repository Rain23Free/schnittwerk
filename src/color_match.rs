//! Automatic colour balance and shot matching (e.g. matching camera angles).
use crate::app::*;
use crate::model::*;
use crate::render::{ExportSources, RenderOpts, Renderer};

pub enum MatchKind {
    /// match `targets` to the look of `reference`
    Match { reference: Id, targets: Vec<Id> },
    /// neutralise colour casts of `targets`
    Balance { targets: Vec<Id> },
}

pub struct MatchJob {
    pub kind: MatchKind,
    /// per clip: (id, mean rgb, std-dev rgb)
    pub rx: std::sync::mpsc::Receiver<Result<Vec<(Id, [f32; 3], [f32; 3])>, String>>,
}

/// channel means and standard deviations of an image, ignoring pure black
/// (letterbox / empty canvas) pixels
pub fn stats(img: &crate::imgops::Img) -> ([f32; 3], [f32; 3]) {
    let mut s = [0f64; 3];
    let mut q = [0f64; 3];
    let mut n = 0f64;
    for p in &img.px {
        if p[0] <= 0.0 && p[1] <= 0.0 && p[2] <= 0.0 {
            continue;
        }
        for c in 0..3 {
            let v = p[c].clamp(0.0, 1.5) as f64;
            s[c] += v;
            q[c] += v * v;
        }
        n += 1.0;
    }
    if n < 1.0 {
        return ([0.5; 3], [0.2; 3]);
    }
    let mut m = [0f32; 3];
    let mut d = [0f32; 3];
    for c in 0..3 {
        let mean = s[c] / n;
        m[c] = mean as f32;
        d[c] = ((q[c] / n - mean * mean).max(1e-8)).sqrt() as f32;
    }
    (m, d)
}

impl App {
    fn start_match(&mut self, kind: MatchKind) {
        if self.match_job.is_some() {
            self.notify("Farbabgleich läuft bereits …");
            return;
        }
        let ids: Vec<Id> = match &kind {
            MatchKind::Match { reference, targets } => std::iter::once(*reference).chain(targets.iter().copied()).collect(),
            MatchKind::Balance { targets } => targets.clone(),
        };
        let project = self.project.clone();
        let ph = self.tl().playhead;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let Some(tl) = project.timeline().cloned() else {
                let _ = tx.send(Err("Keine Timeline".into()));
                return;
            };
            let (w, h) = (480usize, 270usize);
            let mut out = vec![];
            for id in ids {
                let Some(c) = tl.clip(id) else { continue };
                // the playhead frame if it is on the clip, otherwise the middle of the clip
                let f = if ph >= c.start && ph < c.end() { ph } else { c.start + c.duration / 2 };
                let r = Renderer::new(&project, w, h, RenderOpts { only_clip: Some(id), ..Default::default() });
                let mut src = ExportSources { decoders: Default::default(), images: Default::default(), w, h };
                let img = r.render(&tl, f, &mut src);
                let (m, d) = stats(&img);
                out.push((id, m, d));
            }
            let _ = tx.send(Ok(out));
        });
        self.busy = Some(("Farben werden analysiert …".into(), std::time::Instant::now()));
        self.match_job = Some(MatchJob { kind, rx });
    }

    /// "Ausgewählte Clips an diesen Clip angleichen"
    pub fn shot_match_to(&mut self, reference: Id) {
        let targets: Vec<Id> = self.sel.iter().copied().filter(|id| *id != reference && self.tl().find_clip(*id).map(|x| x.0) == Some(TrackKind::Video)).collect();
        if targets.is_empty() {
            self.notify("Erst die anzugleichenden Clips auswählen (Strg+Klick in der Clipleiste), dann Rechtsklick auf den Referenzclip");
            return;
        }
        self.start_match(MatchKind::Match { reference, targets });
    }

    pub fn auto_balance(&mut self) {
        let mut targets: Vec<Id> = self.sel.iter().copied().filter(|id| self.tl().find_clip(*id).map(|x| x.0) == Some(TrackKind::Video)).collect();
        if targets.is_empty() {
            if let Some(c) = self.color_clip() {
                targets.push(c);
            }
        }
        if targets.is_empty() {
            self.notify("Kein Clip ausgewählt");
            return;
        }
        self.start_match(MatchKind::Balance { targets });
    }

    pub fn poll_match(&mut self) {
        let Some(job) = &self.match_job else { return };
        let Ok(res) = job.rx.try_recv() else { return };
        let job = self.match_job.take().unwrap();
        self.busy = None;
        let stats = match res {
            Ok(s) => s,
            Err(e) => {
                self.notify(format!("Farbabgleich fehlgeschlagen: {e}"));
                return;
            }
        };
        let mut n = 0;
        match job.kind {
            MatchKind::Match { reference, targets } => {
                let Some(&(_, rm, rd)) = stats.iter().find(|s| s.0 == reference) else { return };
                for t in targets {
                    let Some(&(_, m, d)) = stats.iter().find(|s| s.0 == t) else { continue };
                    let mut node = GradeNode::new("Angleichung");
                    let mut gain = [1f32; 3];
                    let mut off = [0f32; 3];
                    for c in 0..3 {
                        let g = (rd[c] / d[c].max(1e-4)).clamp(0.5, 2.0);
                        gain[c] = g;
                        // v = g * (x + o)  ==  g*x + (rm - g*m)
                        off[c] = ((rm[c] - g * m[c]) / g).clamp(-0.3, 0.3);
                    }
                    node.gain = Wheel { r: gain[0], g: gain[1], b: gain[2], y: 1.0 };
                    node.offset = Wheel { r: off[0], g: off[1], b: off[2], y: 0.0 };
                    if let Some(c) = self.tlm().clip_mut(t) {
                        c.grade.nodes.push(node);
                        n += 1;
                    }
                }
                self.label("Farbe angleichen");
                self.notify(format!("{n} Clip(s) an den Referenzclip angeglichen (neuer Node „Angleichung“)"));
            }
            MatchKind::Balance { targets } => {
                for t in targets {
                    let Some(&(_, m, _)) = stats.iter().find(|s| s.0 == t) else { continue };
                    let y = 0.2126 * m[0] + 0.7152 * m[1] + 0.0722 * m[2];
                    let mut node = GradeNode::new("Auto-Balance");
                    let g = |c: f32| (y / c.max(1e-3)).clamp(0.6, 1.6);
                    node.gain = Wheel { r: g(m[0]), g: g(m[1]), b: g(m[2]), y: 1.0 };
                    if let Some(c) = self.tlm().clip_mut(t) {
                        c.grade.nodes.push(node);
                        n += 1;
                    }
                }
                self.label("Automatische Balance");
                self.notify(format!("Automatische Balance für {n} Clip(s) (neuer Node „Auto-Balance“)"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imgops::Img;
    #[test]
    fn match_brings_stats_together() {
        // reference: a warm gradient; other camera: darker and bluish
        let mut a = Img::new(64, 36);
        let mut b = Img::new(64, 36);
        for y in 0..36 {
            for x in 0..64 {
                let v = 0.1 + 0.8 * x as f32 / 63.0;
                a.px[y * 64 + x] = [v, v * 0.9, v * 0.75, 1.0];
                b.px[y * 64 + x] = [v * 0.6, v * 0.65, v * 0.8, 1.0];
            }
        }
        let (rm, rd) = stats(&a);
        let (m, d) = stats(&b);
        let mut node = GradeNode::new("Angleichung");
        let mut gain = [1f32; 3];
        let mut off = [0f32; 3];
        for c in 0..3 {
            let g = (rd[c] / d[c]).clamp(0.5, 2.0);
            gain[c] = g;
            off[c] = (rm[c] - g * m[c]) / g;
        }
        node.gain = Wheel { r: gain[0], g: gain[1], b: gain[2], y: 1.0 };
        node.offset = Wheel { r: off[0], g: off[1], b: off[2], y: 0.0 };
        let mut g = Grade::default();
        g.nodes = vec![node];
        crate::color::apply_grade(&mut b, &g, 1.0, None);
        let (m2, _) = stats(&b);
        for c in 0..3 {
            assert!((m2[c] - rm[c]).abs() < 0.02, "channel {c}: {} vs {}", m2[c], rm[c]);
        }
    }
}
