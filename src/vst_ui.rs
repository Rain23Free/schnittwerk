//! VST3 effects in the channel strip.
use crate::app::App;
use crate::vst::{self, VstCfg};
use egui::{Color32, RichText, Ui};
use std::sync::Mutex;

type Found = (String, Result<Vec<(String, String)>, String>);
static FILES: Mutex<Option<Vec<(String, String)>>> = Mutex::new(None);
static LOOKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// file being opened since, and what is inside
static OPENING: Mutex<Option<(String, std::time::Instant)>> = Mutex::new(None);
static FOUND: Mutex<Option<Found>> = Mutex::new(None);

fn look() {
    if !LOOKING.swap(true, std::sync::atomic::Ordering::Relaxed) {
        std::thread::spawn(|| {
            let f = vst::find();
            *FILES.lock().unwrap() = Some(f);
            LOOKING.store(false, std::sync::atomic::Ordering::Relaxed);
        });
    }
}
fn open(file: &str) {
    let mut o = OPENING.lock().unwrap();
    if o.is_none() {
        *o = Some((file.into(), std::time::Instant::now()));
        let file = file.to_string();
        std::thread::spawn(move || {
            let r = vst::classes(&file);
            *FOUND.lock().unwrap() = Some((file, r));
            *OPENING.lock().unwrap() = None;
        });
    }
}
fn stem(f: &str) -> String {
    std::path::Path::new(f).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// list of effects of one strip; true = changed. Messages for the status line go to `say`.
pub fn effects(ui: &mut Ui, list: &mut Vec<VstCfg>, place: usize, say: &mut Vec<String>) -> bool {
    let mut changed = false;
    let (mut remove, mut up) = (None, None);
    for (i, c) in list.iter_mut().enumerate() {
        let h = vst::get(c.uid);
        let info = h.as_ref().map(|h| h.info()).unwrap_or_default();
        ui.horizontal(|ui| {
            changed |= ui.checkbox(&mut c.on, &c.name).changed();
            if !info.ready && info.error.is_empty() {
                ui.spinner();
                ui.label(RichText::new("startet …").size(11.0));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("🗑").on_hover_text("Effekt entfernen").clicked() {
                    remove = Some(i);
                }
                if i > 0 && ui.small_button("⬆").on_hover_text("Früher anwenden").clicked() {
                    up = Some(i);
                }
                if info.view && ui.small_button("Fenster").on_hover_text("Eigenes Fenster des Effekts öffnen").clicked() {
                    let ok = h.as_ref().is_some_and(|h| h.show(&format!("{} – Schnittwerk", c.name)));
                    say.push(if ok { format!("Fenster von „{}“ wird geöffnet", c.name) } else { format!("„{}“ läuft gerade nicht", c.name) });
                }
                if info.latency > 0 {
                    ui.label(RichText::new(format!("{:.0} ms", info.latency as f32 / 48.0)).size(10.5).color(Color32::GRAY)).on_hover_text("So viel Zeit braucht der Effekt. Die anderen Spuren warten so lange, alles bleibt gleichzeitig.");
                }
            });
        });
        if !info.error.is_empty() {
            ui.colored_label(Color32::from_rgb(235, 130, 110), &info.error);
        }
        if let (Some(h), false) = (&h, info.params.is_empty()) {
            egui::CollapsingHeader::new("Regler").id_salt(("vstparams", c.uid)).default_open(!info.view).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt(("vstscroll", c.uid)).max_height(150.0).show(ui, |ui| {
                    egui::Grid::new(("vstgrid", c.uid)).num_columns(3).show(ui, |ui| {
                        for p in &info.params {
                            ui.label(&p.name);
                            let mut v = p.value;
                            if ui.add(egui::Slider::new(&mut v, 0.0..=1.0).show_value(false)).changed() {
                                h.set_param(p.id, v);
                            }
                            ui.label(RichText::new(&p.text).size(11.0));
                            ui.end_row();
                        }
                    });
                });
            });
        }
    }
    if let Some(i) = up {
        list.swap(i, i - 1);
        changed = true;
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    let opening = OPENING.lock().unwrap().clone();
    if let Some((f, t)) = opening {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("„{}“ wird geöffnet … {} s", stem(&f), t.elapsed().as_secs()));
        });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
    } else {
        ui.menu_button("+ VST3-Effekt hinzufügen", |ui| {
            let files = FILES.lock().unwrap().clone();
            match &files {
                None => {
                    look();
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Effekte werden gesucht …");
                    });
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
                }
                Some(l) if l.is_empty() => {
                    ui.label(RichText::new(format!("Keine VST3-Effekte gefunden in\n{}", vst::folders().iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"))).size(11.0));
                }
                Some(l) => {
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for (n, f) in l {
                            if ui.button(n).on_hover_text(f).clicked() {
                                open(f);
                                ui.data_mut(|d| d.insert_temp(egui::Id::new("vst_place"), place));
                                ui.close();
                            }
                        }
                    });
                }
            }
            ui.separator();
            if ui.button("Datei wählen …").clicked() {
                ui.close();
                match crate::dlg::file().set_title("VST3-Effekt wählen").add_filter("VST3-Effekte", &["vst3"]).pick_file() {
                    Some(f) => {
                        open(&f.to_string_lossy());
                        ui.data_mut(|d| d.insert_temp(egui::Id::new("vst_place"), place));
                    }
                    None => say.push("Kein Effekt gewählt".into()),
                }
            }
            if ui.button("↻ Neu suchen").clicked() {
                *FILES.lock().unwrap() = None;
                look();
            }
        });
    }
    // opened file: one effect is taken at once, of several one is chosen
    let here = ui.data(|d| d.get_temp::<usize>(egui::Id::new("vst_place"))) == Some(place);
    let found = FOUND.lock().unwrap().clone();
    if let (true, Some((f, r))) = (here, found) {
        let mut add = |class: &str, name: &str| {
            list.push(VstCfg { uid: vst::new_uid(), file: f.clone(), class: class.into(), name: if name.is_empty() { stem(&f) } else { name.into() }, ..Default::default() });
            changed = true;
        };
        let mut done = false;
        match &r {
            Err(e) => {
                say.push(format!("„{}“: {e}", stem(&f)));
                done = true;
            }
            Ok(l) if l.len() == 1 => {
                add(&l[0].0, &l[0].1);
                done = true;
            }
            Ok(l) => {
                ui.label(format!("In „{}“ stecken mehrere Effekte:", stem(&f)));
                egui::ScrollArea::vertical().id_salt("vstmany").max_height(150.0).show(ui, |ui| {
                    for (c, n) in l {
                        if ui.button(n).clicked() {
                            add(c, n);
                            done = true;
                        }
                    }
                });
                done |= ui.button("Abbrechen").clicked();
            }
        }
        if done {
            *FOUND.lock().unwrap() = None;
        }
    }
    changed
}

impl App {
    /// starts and ends effects with the current timeline and takes over what was set in their windows
    pub fn poll_vst(&mut self) {
        let any = self.tl().audio.iter().any(|t| !t.ext.fx.vst.is_empty()) || !self.tl().ext.master_fx.vst.is_empty();
        if !any && !self.x.vst_running {
            return;
        }
        self.x.vst_running = any;
        let sig = |a: &App| a.tl().audio.iter().flat_map(|t| &t.ext.fx.vst).chain(&a.tl().ext.master_fx.vst).map(|c| (c.uid, c.state.clone())).collect::<Vec<_>>();
        let before = sig(self);
        let tl = self.tlm();
        vst::sync(tl.audio.iter_mut().flat_map(|t| t.ext.fx.vst.iter_mut()).chain(tl.ext.master_fx.vst.iter_mut()));
        let after = sig(self);
        if after != before {
            if before.iter().zip(&after).any(|(a, b)| a.0 == b.0 && a.1 != b.1) {
                self.label("VST3-Regler");
            }
            let tl = self.tl().clone();
            self.engine.shared.lock().unwrap().mixer.update_params(&tl);
        }
    }
}
