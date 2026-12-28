//! Audio (Ton) page with mixer, and Deliver (Ausgabe) page.
use crate::actions::Action;
use crate::app::*;
use crate::model::*;
use crate::timeline_ui::TlCfg;
use crate::widgets::*;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};

pub const PRESETS: [(&str, RenderFormat, u32, u32, u8); 8] = [
    ("Benutzerdefiniert", RenderFormat::Mp4H264, 0, 0, 0),
    ("H.264 Master", RenderFormat::Mp4H264, 0, 0, 95),
    ("H.265 Master", RenderFormat::Mp4H265, 0, 0, 95),
    ("YouTube 1080p", RenderFormat::Mp4H264, 1920, 1080, 80),
    ("YouTube 4K", RenderFormat::Mp4H264, 3840, 2160, 80),
    ("Vimeo 720p", RenderFormat::Mp4H264, 1280, 720, 75),
    ("ProRes Master", RenderFormat::MovProRes, 0, 0, 100),
    ("Nur Audio (WAV)", RenderFormat::WavAudio, 0, 0, 0),
];

impl App {
    /// Quick export: render the current timeline with a preset straight away
    pub fn quick_export(&mut self, preset: usize, loud: bool) {
        let (n, f, w, h, q) = PRESETS[preset.clamp(1, PRESETS.len() - 1)];
        let name = self.tl().name.clone();
        let Some(path) = crate::dlg::file().set_title("Schnell ausgeben – Datei speichern").add_filter(f.name(), &[f.ext()]).set_file_name(format!("{name}.{}", f.ext())).save_file() else {
            self.notify("Schnell ausgeben abgebrochen");
            return;
        };
        let ps = self.project.settings.clone();
        let mut r = self.project.render.clone();
        r.preset = n.into();
        r.format = f;
        r.width = if w == 0 { ps.width } else { w };
        r.height = if h == 0 { ps.height } else { h };
        if q > 0 {
            r.quality = q;
        }
        r.use_bitrate = false;
        r.export_video = f.has_video();
        r.export_audio = f.has_audio();
        r.fps = ps.fps;
        r.range = None;
        r.range_in_out = false;
        r.individual_clips = false;
        r.loudness_target = if loud { -14.0 } else { 0.0 };
        r.file_name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or(name);
        r.location = path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let id = self.project.id();
        let tl = self.project.current_timeline;
        self.project.jobs.push(RenderJob { id, timeline: tl, settings: r, status: JobStatus::Queued, progress: 0.0, message: "Wartet".into(), output: String::new() });
        self.render_all = true;
        self.start_next_job();
        self.notify(format!("Schnell ausgeben „{n}“ gestartet"));
    }

    /// floating render progress with "Abbrechen" on pages other than Ausgabe
    pub fn render_window(&mut self, ctx: &egui::Context) {
        if self.page == Page::Deliver || self.jobs.is_empty() {
            return;
        }
        let (frac, stage, eta) = {
            let pr = self.jobs[0].progress.lock().unwrap();
            let eta = pr.started.map(|st| {
                let el = st.elapsed().as_secs_f32();
                if pr.frac > 0.02 {
                    let rest = el / pr.frac - el;
                    format!("noch ca. {}:{:02} min", (rest / 60.0) as u32, rest as u32 % 60)
                } else {
                    "Restzeit wird berechnet …".into()
                }
            });
            (pr.frac, pr.stage.clone(), eta.unwrap_or_default())
        };
        let mut stop = false;
        let mut goto = false;
        egui::Window::new("Rendern läuft").collapsible(true).resizable(false).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-12.0, -340.0)).default_width(300.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new());
                ui.label(RichText::new(format!("{stage} {:.0} %", frac * 100.0)).strong());
            });
            ui.add(egui::ProgressBar::new(frac).desired_width(ui.available_width()));
            ui.label(RichText::new(eta).size(11.0).color(TXT_DIM));
            ui.horizontal(|ui| {
                stop = ui.button("Abbrechen").clicked();
                goto = ui.button("Zur Ausgabe-Seite").clicked();
            });
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(150));
        if stop {
            for j in &self.jobs {
                j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            self.render_all = false;
            self.notify("Rendern wird abgebrochen …");
        }
        if goto {
            self.page = Page::Deliver;
        }
    }

    pub fn page_audio(&mut self, ui: &mut Ui) {
        // meters bar on top
        egui::TopBottomPanel::top("audio_meters").exact_height(86.0).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
            let (meters, master, loud) = {
                let s = self.engine.shared.lock().unwrap();
                (s.mixer.meters.clone(), s.mixer.master_meter, s.mixer.loud.clone())
            };
            ui.horizontal(|ui| {
                let n = self.tl().audio.len();
                for i in 0..n {
                    let m = meters.get(i).cloned().unwrap_or([0.0, 0.0]);
                    ui.vertical(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(22.0, 62.0), Sense::hover());
                        meter(ui.painter(), r, m[0], m[1]);
                        ui.label(RichText::new(format!("A{}", i + 1)).size(9.0).color(TXT_DIM));
                    });
                }
                ui.separator();
                ui.vertical(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(30.0, 62.0), Sense::hover());
                    meter(ui.painter(), r, master[0], master[1]);
                    ui.label(RichText::new("Bus 1").size(9.0).color(TXT_DIM));
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.label(RichText::new("Lautheit").size(11.0).color(TXT_DIM));
                    ui.label(RichText::new(format!("{:.1} LUFS", loud.integrated())).size(16.0).color(TXT)).on_hover_text(format!("Gesamt seit „Zurücksetzen“ (EBU R128)\nMomentan (400 ms): {:.1} LUFS\nKurzzeit (3 s): {:.1} LUFS", loud.momentary(), loud.short_term()));
                    ui.label(RichText::new(format!("Spitze {:.1} dBFS", crate::audio::gain_to_db(master[0].max(master[1])).max(-60.0))).size(11.0).color(TXT_DIM));
                    if ui.small_button("Zurücksetzen").clicked() {
                        let mut s = self.engine.shared.lock().unwrap();
                        s.mixer.loud.reset();
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    let rec = self.recorder.is_some();
                    let col = if rec { Color32::from_rgb(240, 60, 60) } else { TXT };
                    if ui.add(egui::Button::new(RichText::new(if rec { "■ Aufnahme stoppen" } else { "● Aufnehmen" }).color(col))).on_hover_text("Nimmt vom Standard-Eingang auf die scharf geschaltete Spur (R) auf").clicked() {
                        self.queue.push(Action::ToggleRecord);
                    }
                    ui.label(RichText::new(format!("Ausgabe: {}", self.engine.device_name)).size(10.0).color(TXT_DIM));
                    if !self.engine.ok {
                        ui.label(RichText::new("Kein Tonausgang aktiv").size(10.0).color(Color32::from_rgb(230, 120, 90)));
                    }
                });
            });
        });
        if self.show_mixer_audio {
            egui::SidePanel::right("audio_mixer").resizable(true).default_width(((self.tl().audio.len() + 1) as f32 * 100.0 + 24.0).min(700.0)).width_range(120.0..=1000.0).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
                self.mixer_strips(ui, false);
            });
        }
        if self.show_pool {
            egui::SidePanel::left("audio_pool").resizable(true).default_width(260.0).width_range(80.0..=(260.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
                self.media_pool(ui, true);
            });
        }
        if self.show_inspector_audio {
            egui::SidePanel::right("audio_insp").resizable(true).default_width(260.0).width_range(80.0..=(260.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(6)).show_inside(ui, |ui| {
                self.inspector_tab = 1;
                self.inspector(ui);
            });
        }
        egui::TopBottomPanel::bottom("audio_transport").exact_height(32.0).frame(egui::Frame::new().fill(BG1).inner_margin(4)).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.allocate_ui(vec2(420.0, 24.0), |ui| self.transport(ui, false));
                self.edit_toolbar_compact(ui);
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG1)).show_inside(ui, |ui| {
            self.timeline_ui(ui, &TlCfg { id: "audio_tl", video: false, audio: true, header_w: 200.0, scale_h: 1.0, fit: false, edit: true, big_wave: true });
        });
    }

    fn edit_toolbar_compact(&mut self, ui: &mut Ui) {
        ui.separator();
        for (t, icon, tip) in [(Tool::Select, "⬉", "Auswahl"), (Tool::Trim, "⇹", "Ripple-Trimm"), (Tool::Blade, "✂", "Klinge")] {
            let on = self.tool == t;
            if ui.add(egui::Button::new(RichText::new(icon).color(if on { ACCENT } else { TXT })).selected(on)).on_hover_text(tip).clicked() {
                self.tool = t;
            }
        }
        if ui.button("+ Audiospur").clicked() {
            self.queue.push(Action::AddAudioTrack);
        }
        if ui.button("Normalisieren …").clicked() {
            self.queue.push(Action::NormalizeAudio);
        }
    }

    /// channel strips: EQ, dynamics, pan, fader, mute/solo
    pub fn mixer_strips(&mut self, ui: &mut Ui, compact: bool) {
        panel_title(ui, "Mischpult");
        let (meters, master) = {
            let s = self.engine.shared.lock().unwrap();
            (s.mixer.meters.clone(), s.mixer.master_meter)
        };
        let n = self.tl().audio.len();
        let mut changed = false;
        let fader_h = (ui.available_height() - if compact { 90.0 } else { 300.0 }).max(110.0);
        egui::ScrollArea::horizontal().id_salt(("mixer", compact)).show(ui, |ui| {
            ui.horizontal(|ui| {
                for i in 0..n {
                    let m = meters.get(i).cloned().unwrap_or([0.0, 0.0]);
                    let sel = self.audio_sel_track == i;
                    egui::Frame::new().fill(if sel { BG3 } else { BG2 }).corner_radius(3.0).inner_margin(4).show(ui, |ui| {
                        ui.set_width(if compact { 56.0 } else { 86.0 });
                        ui.vertical(|ui| {
                            let tl = self.project.timeline_mut().unwrap();
                            let t = &mut tl.audio[i];
                            ui.label(RichText::new(format!("A{} {}", i + 1, if compact { "" } else { &t.name })).size(10.5));
                            if !compact {
                                ui.horizontal(|ui| {
                                    changed |= ui.toggle_value(&mut t.eq.enabled, RichText::new("EQ").size(10.0)).changed();
                                    changed |= ui.toggle_value(&mut t.dynamics.enabled, RichText::new("Dyn").size(10.0)).changed();
                                });
                                if t.eq.enabled {
                                    ui.horizontal(|ui| {
                                        changed |= knob(ui, "Tief", &mut t.eq.low_db, -18.0, 18.0, 0.0, " dB");
                                        changed |= knob(ui, "Mitte", &mut t.eq.mid_db, -18.0, 18.0, 0.0, " dB");
                                    });
                                    changed |= knob(ui, "Hoch", &mut t.eq.high_db, -18.0, 18.0, 0.0, " dB");
                                }
                                if t.dynamics.enabled {
                                    ui.horizontal(|ui| {
                                        changed |= knob(ui, "Schwelle", &mut t.dynamics.threshold_db, -60.0, 0.0, -18.0, " dB");
                                        changed |= knob(ui, "Ratio", &mut t.dynamics.ratio, 1.0, 20.0, 3.0, ":1");
                                    });
                                    changed |= knob(ui, "Make-up", &mut t.dynamics.makeup_db, 0.0, 24.0, 0.0, " dB");
                                }
                            }
                            if !compact {
                                let on = !t.ext.fx.is_off();
                                if ui.button(RichText::new(if on { "● Kanalzug" } else { "Kanalzug" }).size(10.0).color(if on { ACCENT } else { TXT })).on_hover_text("Klangregelung, Rauschtor, Zischlaute, Begrenzer, Absenken, Hall und Echo").clicked() {
                                    self.x.strip = if self.x.strip == Some(i) { None } else { Some(i) };
                                }
                            }
                            changed |= knob(ui, "Pan", &mut t.pan, -1.0, 1.0, 0.0, "");
                            changed |= fader(ui, egui::Id::new(("fader", i)), &mut t.volume_db, fader_h, (m[0], m[1]));
                            ui.label(RichText::new(if t.volume_db <= -95.0 { "-∞".to_string() } else { format!("{:+.1}", t.volume_db) }).size(10.0).monospace());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                { let col = if t.mute { Color32::from_rgb(240, 90, 80) } else { TXT }; changed |= ui.toggle_value(&mut t.mute, RichText::new("M").size(10.0).color(col)).changed(); }
                                { let col = if t.solo { Color32::from_rgb(240, 210, 60) } else { TXT }; changed |= ui.toggle_value(&mut t.solo, RichText::new("S").size(10.0).color(col)).changed(); }
                                if !compact {
                                    { let col = if t.armed { Color32::from_rgb(240, 60, 60) } else { TXT }; changed |= ui.toggle_value(&mut t.armed, RichText::new("R").size(10.0).color(col)).changed(); }
                                }
                            });
                        });
                    });
                    if ui.rect_contains_pointer(ui.min_rect()) && ui.input(|i| i.pointer.primary_clicked()) {
                        self.audio_sel_track = i;
                    }
                }
                // master
                egui::Frame::new().fill(Color32::from_rgb(46, 40, 36)).corner_radius(3.0).inner_margin(4).show(ui, |ui| {
                    ui.set_width(if compact { 56.0 } else { 86.0 });
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Bus 1").size(10.5).strong());
                        if !compact {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Summe").size(9.5).color(TXT_DIM));
                            let on = !self.tl().ext.master_fx.is_off();
                            if ui.button(RichText::new(if on { "● Kanalzug" } else { "Kanalzug" }).size(10.0).color(if on { ACCENT } else { TXT })).on_hover_text("Effekte und Lautheit der Summe").clicked() {
                                self.queue.push(Action::MasterStrip);
                            }
                        }
                        let tl = self.tlm();
                        changed |= fader(ui, egui::Id::new("masterfader"), &mut tl.master_db, fader_h + if compact { 36.0 } else { 40.0 }, (master[0], master[1]));
                        ui.label(RichText::new(format!("{:+.1}", tl.master_db)).size(10.0).monospace());
                    });
                });
            });
        });
        if changed {
            self.label("Mischpult");
            let tl = self.tl().clone();
            self.engine.shared.lock().unwrap().mixer.update_params(&tl);
        }
    }

    // ================================================================ DELIVER
    pub fn page_deliver(&mut self, ui: &mut Ui) {
        let total_h = ui.available_height();
        self.bottom_split(ui, "deliver_tl", 0.30, 150.0, BG1, |this, ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Renderbereich:").size(11.0).color(TXT_DIM));
                let r = &mut this.project.render;
                ui.selectable_value(&mut r.range_in_out, false, "Gesamte Timeline");
                ui.selectable_value(&mut r.range_in_out, true, "In/Out-Bereich");
                if r.range_in_out {
                    let tl = this.project.timeline().unwrap();
                    let fps = this.project.settings.fps;
                    ui.label(RichText::new(format!("{} – {}", fmt_tc(tl.mark_in.unwrap_or(0), fps), fmt_tc(tl.mark_out.unwrap_or(tl.end()), fps))).monospace().size(11.0));
                }
            });
            this.timeline_ui(ui, &TlCfg { id: "deliver_tl", video: true, audio: true, header_w: 110.0, scale_h: 0.6, fit: true, edit: false, big_wave: false });
        });
        egui::SidePanel::left("deliver_settings").resizable(true).default_width(380.0).width_range(80.0..=(380.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(6)).show_inside(ui, |ui| {
            self.render_settings(ui);
        });
        egui::SidePanel::right("deliver_queue").resizable(true).default_width(360.0).width_range(80.0..=(360.0f32 * 2.0).max(500.0)).frame(egui::Frame::new().fill(BG1).inner_margin(6)).show_inside(ui, |ui| {
            self.render_queue(ui);
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG0).inner_margin(4)).show_inside(ui, |ui| {
            self.timeline_viewer_panel(ui, "deliver_view");
        });
    }

    fn render_settings(&mut self, ui: &mut Ui) {
        panel_title(ui, "Render-Einstellungen");
        // presets
        ui.horizontal_wrapped(|ui| {
            for (n, f, w, h, q) in PRESETS {
                let on = self.project.render.preset == n;
                if ui.selectable_label(on, RichText::new(n).size(11.0)).clicked() {
                    let s = self.project.settings.clone();
                    let r = &mut self.project.render;
                    r.preset = n.into();
                    if n != "Benutzerdefiniert" {
                        r.format = f;
                        r.width = if w == 0 { s.width } else { w };
                        r.height = if h == 0 { s.height } else { h };
                        if q > 0 {
                            r.quality = q;
                        }
                        r.use_bitrate = false;
                        r.export_video = f.has_video();
                        r.export_audio = f.has_audio();
                    }
                    r.fps = s.fps;
                }
            }
        });
        ui.separator();
        let tlname = self.tl().name.clone();
        let fps = self.fps();
        let pw = self.project.settings.width;
        let ph = self.project.settings.height;
        let mut add_job = false;
        egui::ScrollArea::vertical().id_salt("rset").show(ui, |ui| {
            let r = &mut self.project.render;
            egui::Grid::new("rgrid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Dateiname");
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut r.file_name);
                    if ui.small_button("= Timeline").on_hover_text("Name der Timeline verwenden").clicked() {
                        r.file_name = tlname.clone();
                    }
                });
                ui.end_row();
                ui.label("Speicherort");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut r.location).desired_width(180.0));
                    if ui.button("Durchsuchen").clicked() {
                        if let Some(d) = crate::dlg::file().set_directory(&r.location).pick_folder() {
                            r.location = d.to_string_lossy().to_string();
                        }
                    }
                });
                ui.end_row();
            });
            ui.horizontal(|ui| {
                for (i, t) in ["Video", "Audio", "Datei"].iter().enumerate() {
                    ui.selectable_value(&mut self.deliver_tab, i, *t);
                }
            });
            ui.separator();
            let r = &mut self.project.render;
            match self.deliver_tab {
                0 => {
                    ui.checkbox(&mut r.export_video, "Video exportieren");
                    egui::Grid::new("rvid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        ui.label("Format / Codec");
                        egui::ComboBox::from_id_salt("rfmt").selected_text(r.format.name()).width(220.0).show_ui(ui, |ui| {
                            for f in RenderFormat::ALL {
                                if ui.selectable_value(&mut r.format, f, f.name()).changed() {
                                    r.preset = "Benutzerdefiniert".into();
                                }
                            }
                        });
                        ui.end_row();
                        ui.label("Auflösung");
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("rres").selected_text(format!("{}×{}", r.width, r.height)).show_ui(ui, |ui| {
                                for (w, h, n) in [(pw, ph, "Wie Timeline"), (1280, 720, "720p HD"), (1920, 1080, "1080p HD"), (2560, 1440, "1440p"), (3840, 2160, "UHD 4K"), (4096, 2160, "DCI 4K"), (1080, 1920, "Hochkant 1080×1920"), (1080, 1080, "Quadrat 1080")] {
                                    if ui.selectable_label(r.width == w && r.height == h, format!("{n} ({w}×{h})")).clicked() {
                                        r.width = w;
                                        r.height = h;
                                    }
                                }
                            });
                            ui.add(egui::DragValue::new(&mut r.width).range(16..=8192));
                            ui.label("×");
                            ui.add(egui::DragValue::new(&mut r.height).range(16..=8192));
                        });
                        ui.end_row();
                        ui.label("Bildrate");
                        ui.label(format!("{} fps (aus Projekteinstellungen)", fps));
                        ui.end_row();
                        r.fps = fps;
                        ui.label("Qualität");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut r.use_bitrate, false, "Automatisch");
                            ui.radio_value(&mut r.use_bitrate, true, "Bitrate");
                        });
                        ui.end_row();
                        if r.use_bitrate {
                            ui.label("Bitrate");
                            ui.add(egui::DragValue::new(&mut r.bitrate_kbps).range(500..=400000).suffix(" kbit/s").speed(100));
                            ui.end_row();
                        } else {
                            ui.label("Stufe");
                            let ql = r.quality;
                            ui.add(egui::Slider::new(&mut r.quality, 1..=100).text(match ql {
                                0..=40 => "niedrig",
                                41..=70 => "mittel",
                                71..=90 => "hoch",
                                _ => "beste",
                            }));
                            ui.end_row();
                        }
                    });
                    if matches!(r.format, RenderFormat::MovProRes | RenderFormat::MovProRes422 | RenderFormat::MovProResLt | RenderFormat::MovProResProxy | RenderFormat::MovProRes4444 | RenderFormat::MovDnxhr | RenderFormat::MovDnxhrHqx | RenderFormat::PngSequence | RenderFormat::TiffSequence | RenderFormat::Gif) {
                        ui.label(RichText::new("Dieser Codec hat feste Qualität (Bitrate wird ignoriert).").size(11.0).color(TXT_DIM));
                    }
                    if matches!(r.format, RenderFormat::Mp4H264 | RenderFormat::MkvH264 | RenderFormat::Mp4H265 | RenderFormat::Mp4H265Ten | RenderFormat::MkvAv1) {
                        ui.checkbox(&mut r.hardware, "Mit der Grafikkarte kodieren (NVIDIA)").on_hover_text("Meist schneller, bei gleicher Größe etwas weniger fein. Ohne passende Karte rechnet automatisch der Prozessor");
                    }
                    if r.format == RenderFormat::MovProRes4444 {
                        ui.label(RichText::new("Leere Stellen der Timeline bleiben durchsichtig.").size(11.0).color(TXT_DIM));
                    }
                }
                1 => {
                    ui.add_enabled(r.format.has_audio(), egui::Checkbox::new(&mut r.export_audio, "Audio exportieren"));
                    egui::Grid::new("raud").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        ui.label("Codec");
                        ui.label(match r.format {
                            f if f.ext() == "mov" || f == RenderFormat::WavAudio => "Linear PCM 24 Bit",
                            RenderFormat::FlacAudio => "FLAC (verlustfrei)",
                            RenderFormat::WebmVp9 => "Opus",
                            f if !f.has_audio() => "kein Ton in diesem Format",
                            RenderFormat::Mp3Audio => "MP3",
                            _ => "AAC",
                        });
                        ui.end_row();
                        ui.label("Abtastrate");
                        ui.label("48000 Hz");
                        ui.end_row();
                        ui.label("Kanäle");
                        ui.label("Stereo");
                        ui.end_row();
                        ui.label("Lautheit");
                        let names = [(0.0f32, "Nicht anpassen"), (-14.0, "−14 LUFS (YouTube, Streaming)"), (-16.0, "−16 LUFS (Web, Podcast)"), (-23.0, "−23 LUFS (Fernsehen, EBU R128)")];
                        let cur = names.iter().find(|n| (n.0 - r.loudness_target).abs() < 0.1).map(|n| n.1).unwrap_or("Eigener Wert");
                        egui::ComboBox::from_id_salt("loud").selected_text(cur).show_ui(ui, |ui| {
                            for (v, n) in names {
                                ui.selectable_value(&mut r.loudness_target, v, n);
                            }
                        });
                        ui.end_row();
                        ui.label("Bitrate");
                        egui::ComboBox::from_id_salt("abr").selected_text(format!("{} kbit/s", r.audio_bitrate)).show_ui(ui, |ui| {
                            for b in [128, 192, 256, 320] {
                                ui.selectable_value(&mut r.audio_bitrate, b, format!("{b} kbit/s"));
                            }
                        });
                        ui.end_row();
                    });
                }
                _ => {
                    ui.checkbox(&mut r.open_folder_after, "Zielordner nach dem Rendern öffnen");
                    ui.horizontal(|ui| {
                        ui.label("Ausgabe als");
                        ui.selectable_value(&mut r.individual_clips, false, "Eine Datei");
                        ui.selectable_value(&mut r.individual_clips, true, "Einzelne Clips");
                    });
                    section(ui, "Untertitel");
                    ui.checkbox(&mut r.burn_subtitles, "Untertitel ins Bild einbrennen");
                    ui.checkbox(&mut r.export_srt, "Untertitel als SRT-Datei neben dem Video speichern");
                    section(ui, "Kapitel");
                    ui.add_enabled(matches!(r.format.ext(), "mp4" | "mov" | "mkv" | "m4a"), egui::Checkbox::new(&mut r.chapters, "Marker der Timeline als Kapitel in die Datei schreiben")).on_disabled_hover_text("Dieses Format kennt keine Kapitel");
                    section(ui, "Einblendungen (Daten)");
                    ui.checkbox(&mut r.burn_timecode, "Timecode einblenden");
                    ui.checkbox(&mut r.burn_clipname, "Clipname einblenden");
                    ui.label(RichText::new("Praktisch für Abnahme-Versionen an Kunden.").size(11.0).color(TXT_DIM));
                    ui.label(RichText::new(format!("Ausgabe: {}", crate::export::output_path(r))).size(11.0).color(TXT_DIM));
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new("Zur Renderwarteschlange hinzufügen").strong()).min_size(vec2(220.0, 28.0))).clicked() {
                    add_job = true;
                }
            });
        });
        if add_job {
            self.add_job();
        }
    }

    fn add_job(&mut self) {
        let id = self.project.id();
        let s = self.project.render.clone();
        let tl = self.project.current_timeline;
        if s.location.trim().is_empty() {
            self.notify("Bitte einen Speicherort wählen");
            return;
        }
        if s.individual_clips {
            // one job per clip of the lowest video track that has clips
            let t = self.tl().clone();
            let (a, b) = if s.range_in_out { (t.mark_in.unwrap_or(0), t.mark_out.unwrap_or(t.end())) } else { (0, t.end()) };
            let clips: Vec<Clip> = t.video.iter().find(|tr| !tr.clips.is_empty()).map(|tr| tr.clips.iter().filter(|c| c.enabled && c.end() > a && c.start < b).cloned().collect()).unwrap_or_default();
            if clips.is_empty() {
                self.notify("Keine Clips im Renderbereich");
                return;
            }
            let n = clips.len();
            for (i, c) in clips.iter().enumerate() {
                let id = self.project.id();
                let mut cs = s.clone();
                cs.range = Some((c.start.max(a), c.end().min(b)));
                let clean: String = c.name.chars().map(|ch| if "\\/:*?\"<>|".contains(ch) { '_' } else { ch }).collect();
                cs.file_name = format!("{}_{:02}_{}", s.file_name, i + 1, clean);
                self.project.jobs.push(RenderJob { id, timeline: tl, settings: cs, status: JobStatus::Queued, progress: 0.0, message: "Wartet".into(), output: String::new() });
            }
            self.label("Renderaufträge");
            self.notify(format!("{n} Aufträge (ein Clip je Datei) zur Warteschlange hinzugefügt"));
            return;
        }
        self.project.jobs.push(RenderJob { id, timeline: tl, settings: s, status: JobStatus::Queued, progress: 0.0, message: "Wartet".into(), output: String::new() });
        self.label("Renderauftrag");
        self.notify("Auftrag zur Renderwarteschlange hinzugefügt");
    }

    fn render_queue(&mut self, ui: &mut Ui) {
        panel_title(ui, "Renderwarteschlange");
        let running = !self.jobs.is_empty();
        ui.horizontal(|ui| {
            let queued = self.project.jobs.iter().filter(|j| j.status == JobStatus::Queued).count();
            if running {
                if ui.add(egui::Button::new(RichText::new("■ Rendern stoppen").color(Color32::from_rgb(240, 100, 90))).min_size(vec2(150.0, 28.0))).clicked() {
                    for j in &self.jobs {
                        j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    self.render_all = false;
                    self.notify("Rendern wird abgebrochen …");
                }
            } else if ui.add_enabled(queued > 0, egui::Button::new(RichText::new(format!("▶ Alle rendern ({queued})")).strong()).min_size(vec2(150.0, 28.0))).clicked() {
                self.render_all = true;
                self.start_next_job();
                self.notify("Rendern gestartet");
            }
            if ui.add_enabled(!running, egui::Button::new("Erledigte entfernen")).clicked() {
                self.project.jobs.retain(|j| j.status == JobStatus::Queued || j.status == JobStatus::Rendering);
                self.label("Warteschlange");
            }
        });
        if !crate::ffmpeg_get::works() {
            ui.label(RichText::new("Zum Ausgeben fehlt noch FFmpeg.").color(Color32::from_rgb(230, 120, 90)));
            if ui.button("FFmpeg einrichten …").clicked() {
                self.x.service.show_ffmpeg = true;
            }
        }
        ui.separator();
        let jobs = self.project.jobs.clone();
        let fps = self.fps();
        egui::ScrollArea::vertical().id_salt("queue").show(ui, |ui| {
            for (i, j) in jobs.iter().enumerate() {
                let tlname = self.project.timelines.iter().find(|t| t.id == j.timeline).map(|t| t.name.clone()).unwrap_or("?".into());
                egui::Frame::new().fill(BG2).corner_radius(3.0).inner_margin(6).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Auftrag {}", i + 1)).strong());
                        ui.label(RichText::new(&tlname).color(TXT_DIM));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if j.status != JobStatus::Rendering && ui.small_button("🗑").on_hover_text("Auftrag löschen").clicked() {
                                self.project.jobs.retain(|x| x.id != j.id);
                                self.label("Auftrag löschen");
                            }
                            if matches!(j.status, JobStatus::Failed | JobStatus::Cancelled | JobStatus::Done) && ui.small_button("↻").on_hover_text("Erneut in die Warteschlange").clicked() {
                                if let Some(x) = self.project.jobs.iter_mut().find(|x| x.id == j.id) {
                                    x.status = JobStatus::Queued;
                                    x.progress = 0.0;
                                    x.message = "Wartet".into();
                                }
                            }
                            if j.status == JobStatus::Queued && !running && ui.small_button("▶").on_hover_text("Nur diesen rendern").clicked() {
                                // move it first
                                if let Some(pos) = self.project.jobs.iter().position(|x| x.id == j.id) {
                                    let job = self.project.jobs.remove(pos);
                                    self.project.jobs.insert(0, job);
                                }
                                self.render_all = false;
                                self.start_next_job();
                            }
                        });
                    });
                    ui.label(RichText::new(format!("{} · {}×{} · {}", j.settings.format.name(), j.settings.width, j.settings.height, crate::export::output_path(&j.settings))).size(10.5).color(TXT_DIM));
                    let (status, col) = match j.status {
                        JobStatus::Queued => ("Wartet", TXT_DIM),
                        JobStatus::Rendering => ("Rendert …", ACCENT),
                        JobStatus::Done => ("Fertig", Color32::from_rgb(110, 200, 120)),
                        JobStatus::Failed => ("Fehler", Color32::from_rgb(230, 90, 80)),
                        JobStatus::Cancelled => ("Abgebrochen", Color32::from_rgb(200, 160, 80)),
                    };
                    if j.status == JobStatus::Rendering {
                        let pr = self.jobs.iter().find(|r| r.job_id == j.id).map(|r| r.progress.lock().unwrap().clone());
                        if let Some(pr) = pr {
                            let eta = pr.started.map(|s| s.elapsed().as_secs_f32()).filter(|_| pr.frac > 0.02).map(|el| el / pr.frac - el);
                            ui.add(egui::ProgressBar::new(pr.frac).show_percentage().animate(true));
                            ui.label(RichText::new(format!(
                                "{} {} / {} Bilder{}",
                                pr.stage,
                                pr.frames_done,
                                pr.frames_total,
                                eta.map(|e| format!(" · noch ca. {:.0} s", e)).unwrap_or_default()
                            ))
                            .size(10.5));
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(status).color(col));
                            if !j.message.is_empty() && j.message != status {
                                ui.label(RichText::new(&j.message).size(10.5).color(TXT_DIM));
                            }
                        });
                        if j.status == JobStatus::Done {
                            ui.horizontal(|ui| {
                                if ui.small_button("Ordner öffnen").clicked() {
                                    if let Some(d) = std::path::Path::new(&j.output).parent() {
                                        let _ = !crate::dlg::headless() && std::process::Command::new("explorer").arg(d).spawn().is_ok();
                                    }
                                }
                                if !j.output.contains('%') && ui.small_button("Datei importieren").clicked() {
                                    self.import_files(vec![std::path::PathBuf::from(&j.output)]);
                                }
                            });
                        }
                    }
                });
                ui.add_space(4.0);
            }
            if jobs.is_empty() {
                ui.label(RichText::new("Keine Aufträge. Links einstellen und „Zur Renderwarteschlange hinzufügen“.").color(TXT_DIM));
            }
        });
        let _ = fps;
        let _ = (pos2(0.0, 0.0), Rect::NOTHING, Stroke::NONE, Align2::LEFT_TOP, FontId::default());
    }
}
