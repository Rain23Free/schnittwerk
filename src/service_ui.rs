//! Windows for updates and error reports.
use crate::app::*;
use crate::update::{State, Updater};
use eframe::egui::{self, vec2, Color32, Context, RichText, Ui};
use std::sync::{Arc, Mutex};

const BTN: Color32 = Color32::from_rgb(62, 64, 70);
const ORANGE: Color32 = Color32::from_rgb(240, 180, 90);

#[derive(Default)]
pub struct Service {
    pub show_update: bool,
    pub show_report: bool,
    pub show_ffmpeg: bool,
    /// offered at the start by the program itself: waits for the other windows of the start
    pub ffmpeg_later: bool,
    pub ffmpeg: crate::ffmpeg_get::Getter,
    ffmpeg_told: bool,
    pub updater: Updater,
    asked_at_start: bool,
    /// what is known about the last run if it ended badly
    pub crash: Option<String>,
    pub crash_hint: bool,
    pub story: String,
    gpu_said: bool,
    system: Option<Arc<Mutex<Option<String>>>>,
    /// what the last click in the report window did
    done: String,
}
impl Service {
    /// The windows of the start come one after another, never on top of each other. What was asked
    /// for with a click comes at once; the hint about the last run then waits.
    fn next(&mut self, works: bool) {
        if self.show_ffmpeg || works {
            self.ffmpeg_later = false;
        } else if self.ffmpeg_later && !self.crash_hint && !self.show_report && !self.show_update {
            (self.ffmpeg_later, self.show_ffmpeg) = (false, true);
        }
    }
    fn hint_now(&self) -> bool {
        self.crash_hint && !self.show_ffmpeg && !self.show_update
    }
}
fn pill(t: &str, c: Color32) -> egui::Button<'static> {
    let ink = if c == BTN { Color32::WHITE } else { Color32::BLACK };
    egui::Button::new(RichText::new(t.to_string()).color(ink)).fill(c).corner_radius(6).min_size(vec2(90.0, 26.0))
}

impl App {
    fn exporting(&self) -> bool {
        self.jobs.iter().any(|j| !j.progress.lock().unwrap().done)
    }
    pub fn open_update(&mut self) {
        self.x.service.show_update = true;
        if !matches!(self.x.service.updater.get(), State::Found(_) | State::Ready(..)) {
            self.x.service.updater.ask(false);
        }
    }
    pub fn open_report(&mut self) {
        let s = &mut self.x.service;
        s.show_report = true;
        s.crash_hint = false;
        s.done.clear();
        let out = Arc::new(Mutex::new(None));
        s.system = Some(out.clone());
        std::thread::spawn(move || {
            let t = crate::report::system();
            *out.lock().unwrap() = Some(t);
        });
    }
    /// small button in the header when there is something new
    pub fn update_badge(&mut self, ui: &mut Ui) {
        let text = match self.x.service.updater.get() {
            State::Found(r) => format!("Neu: Version {}", r.version),
            State::Loading(r, n, _) => format!("Update lädt {:.0} %", n as f32 / r.size.max(1) as f32 * 100.0),
            State::Ready(..) => "Update bereit".to_string(),
            _ => return,
        };
        if ui.add(pill(&text, ACCENT)).on_hover_text("Zeigt, was neu ist. Installiert wird erst nach Ihrem Klick.").clicked() {
            self.x.service.show_update = true;
        }
    }
    pub fn ui_service(&mut self, ctx: &Context) {
        if !self.x.service.asked_at_start && ctx.input(|i| i.time) > 6.0 {
            self.x.service.asked_at_start = true;
            if self.prefs.x.update_check && self.screenshot.is_none() && !crate::dlg::headless() {
                self.x.service.updater.ask(true);
            }
        }
        if self.x.service.updater.busy() || self.x.service.ffmpeg.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if crate::gpu::failed() && !self.x.service.gpu_said {
            self.x.service.gpu_said = true;
            self.tex_keys.clear();
            self.notify(crate::gpu::status());
        }
        self.x.service.next(crate::ffmpeg_get::works());
        self.ui_update(ctx);
        self.ui_report(ctx);
        self.ui_ffmpeg(ctx);
        if self.x.service.hint_now() {
            let (mut look, mut away) = (false, false);
            egui::Window::new("Schnittwerk wurde zuletzt nicht normal beendet").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
                ui.set_width(440.0);
                ui.label("War das ein Absturz, hilft ein Fehlerbericht, die Ursache zu finden. Sie sehen ihn vorher ganz und entscheiden dann.");
                ui.label(RichText::new("Nach einem Stromausfall oder erzwungenem Beenden ist kein Bericht nötig.").small().color(TXT_DIM));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    look = ui.add(pill("Bericht ansehen …", ACCENT)).clicked();
                    away = ui.add(pill("Nicht nötig", BTN)).clicked();
                });
            });
            if look {
                self.open_report();
            }
            if away {
                self.x.service.crash_hint = false;
                self.x.service.crash = None;
            }
        }
    }

    fn ui_ffmpeg(&mut self, ctx: &Context) {
        use crate::ffmpeg_get::State;
        let state = self.x.service.ffmpeg.get();
        if state == State::Ready && !self.x.service.ffmpeg_told {
            self.x.service.ffmpeg_told = true;
            self.frames.forget_all();
            self.audio_cache.retry();
            self.tex_keys.clear();
            self.notify("FFmpeg ist eingerichtet – Videos lassen sich jetzt lesen und ausgeben");
        }
        if !self.x.service.show_ffmpeg {
            return;
        }
        let (mut open, mut start, mut stop, mut close, mut page) = (true, false, false, false, false);
        egui::Window::new("FFmpeg einrichten").open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_width(480.0);
            match &state {
                State::Idle | State::Failed(_) => {
                    if let State::Failed(e) = &state {
                        ui.label(RichText::new("Das hat nicht geklappt").size(16.0).color(Color32::from_rgb(240, 130, 130)));
                        ui.label(e);
                    } else {
                        ui.label(RichText::new("Zum Lesen und Ausgeben von Videos fehlt noch FFmpeg.").size(16.0));
                        ui.label("Bilder, Titel und Generatoren funktionieren schon.");
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(crate::ffmpeg_get::ABOUT).color(TXT_DIM));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        start = ui.add(pill(if state == State::Idle { "Laden und einrichten" } else { "Noch einmal" }, ACCENT)).clicked();
                        page = ui.add(pill("Selbst installieren …", BTN)).on_hover_text("Öffnet https://ffmpeg.org/download.html. Danach Schnittwerk neu starten.").clicked();
                        close = ui.add(pill("Später", BTN)).clicked();
                    });
                }
                State::Work(t, share, since) => {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new());
                        ui.label(t);
                    });
                    if let Some(k) = share {
                        ui.add(egui::ProgressBar::new(*k).show_percentage());
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("läuft seit {} s – Sie können weiterarbeiten", since.elapsed().as_secs())).color(TXT_DIM));
                        let asked = self.x.service.ffmpeg.stopping();
                        stop = ui.add_enabled(!asked, pill(if asked { "Bricht ab …" } else { "Abbrechen" }, BTN)).clicked();
                    });
                }
                State::Ready => {
                    ui.colored_label(Color32::from_rgb(110, 210, 140), "✔ FFmpeg ist eingerichtet. Videos lassen sich jetzt lesen und ausgeben.");
                    ui.add_space(6.0);
                    close = ui.add(pill("Schließen", ACCENT)).clicked();
                }
            }
        });
        if start {
            self.x.service.ffmpeg_told = false;
            self.x.service.ffmpeg.start();
        }
        if stop {
            self.x.service.ffmpeg.cancel();
        }
        if page {
            crate::report::open_page("https://ffmpeg.org/download.html");
        }
        if !open || close {
            self.x.service.show_ffmpeg = false;
            if self.x.service.ffmpeg.busy() {
                self.notify("FFmpeg wird im Hintergrund weiter eingerichtet");
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(if self.x.service.ffmpeg.busy() { 50 } else { 300 }));
    }

    fn ui_update(&mut self, ctx: &Context) {
        if !self.x.service.show_update {
            return;
        }
        let state = self.x.service.updater.get();
        let live = self.exporting();
        let (mut open, mut later) = (true, false);
        let (mut again, mut load, mut stop, mut go, mut page) = (false, None, false, None, false);
        let mut auto = self.prefs.x.update_check;
        egui::Window::new("Updates").open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(format!("Dieses Programm: Version {}", env!("CARGO_PKG_VERSION")));
            ui.add_space(6.0);
            let news = |ui: &mut Ui, r: &crate::update::Release| {
                ui.label(RichText::new(format!("Version {} ist da", r.version)).size(18.0).strong().color(ACCENT));
                if !r.notes.trim().is_empty() {
                    egui::ScrollArea::vertical().max_height(180.0).auto_shrink([false, true]).show(ui, |ui| ui.label(r.notes.trim()));
                }
                ui.add_space(6.0);
            };
            match &state {
                State::Idle | State::Asking => {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new());
                        ui.label("Fragt bei GitHub nach der neuesten Version …");
                    });
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }
                State::Newest => {
                    ui.colored_label(Color32::from_rgb(110, 210, 140), "✔ Das ist die neueste Version.");
                    again = ui.add(pill("Noch einmal prüfen", BTN)).clicked();
                }
                State::Found(r) => {
                    news(ui, r);
                    ui.horizontal(|ui| {
                        if r.url.is_empty() {
                            page = ui.add(pill("Download-Seite öffnen", ACCENT)).clicked();
                        } else if ui.add(pill(&format!("Herunterladen ({:.0} MB)", r.size as f64 / 1e6), ACCENT)).clicked() {
                            load = Some(r.clone());
                        }
                        if ui.add(pill("Später", BTN)).clicked() {
                            later = true;
                        }
                    });
                }
                State::Loading(r, n, since) => {
                    news(ui, r);
                    let secs = since.elapsed().as_secs_f64().max(0.1);
                    let speed = *n as f64 / secs;
                    let left = if *n > 0 { format!(" · noch etwa {:.0} s", (r.size.saturating_sub(*n)) as f64 / speed) } else { String::new() };
                    ui.add(egui::ProgressBar::new(*n as f32 / r.size.max(1) as f32).show_percentage());
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new());
                        ui.label(format!("{:.1} von {:.1} MB · {:.1} MB/s{left}", *n as f64 / 1e6, r.size as f64 / 1e6, speed / 1e6));
                        stop = ui.add(pill("Abbrechen", BTN)).clicked();
                    });
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }
                State::Ready(r, file) => {
                    news(ui, r);
                    ui.label("Geladen und geprüft. Zum Installieren wird Schnittwerk beendet und danach von selbst wieder geöffnet. Das Projekt wird vorher gesichert.");
                    ui.add_space(4.0);
                    if live {
                        ui.colored_label(ORANGE, "Ein Export läuft noch. Installiert wird erst, wenn er fertig ist.");
                    }
                    ui.horizontal(|ui| {
                        if ui.add(pill("Jetzt installieren", if live { BTN } else { ACCENT })).clicked() {
                            go = Some(file.clone());
                        }
                        if ui.add(pill("Später", BTN)).clicked() {
                            later = true;
                        }
                    });
                }
                State::Failed(e) => {
                    ui.colored_label(Color32::from_rgb(240, 130, 130), e);
                    ui.horizontal(|ui| {
                        again = ui.add(pill("Noch einmal", ACCENT)).clicked();
                        page = ui.add(pill("Download-Seite öffnen", BTN)).clicked();
                    });
                }
            }
            ui.add_space(8.0);
            ui.separator();
            ui.checkbox(&mut auto, "Beim Start nachsehen, ob es eine neue Version gibt").on_hover_text("Fragt nur bei GitHub nach. Es werden keine Angaben über Sie oder Ihre Projekte gesendet.");
        });
        if auto != self.prefs.x.update_check {
            self.prefs.x.update_check = auto;
            self.save_prefs();
        }
        if again {
            self.x.service.updater.ask(false);
        }
        if let Some(r) = load {
            self.x.service.updater.load(r);
        }
        if stop {
            self.x.service.updater.cancel();
        }
        if page {
            crate::report::open_page(crate::update::PAGE);
            self.notify("Die Download-Seite öffnet sich im Browser");
        }
        if let Some(file) = go {
            if live {
                self.notify("Ein Export läuft noch – installiert wird erst, wenn er fertig oder abgebrochen ist");
            } else {
                self.install_update(ctx, &file);
            }
        }
        if !open || later {
            self.x.service.show_update = false;
        }
    }

    fn install_update(&mut self, ctx: &Context, file: &std::path::Path) {
        if self.dirty && self.x.team.is_none() {
            self.save_project();
            if self.dirty {
                self.notify("Das Projekt ließ sich nicht sichern, deshalb wurde nichts installiert");
                return;
            }
        }
        match std::process::Command::new(file).arg("--update").spawn() {
            Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.notify(format!("Das Setup ließ sich nicht starten: {e}. Es liegt hier: {}", file.display())),
        }
    }

    fn ui_report(&mut self, ctx: &Context) {
        if !self.x.service.show_report {
            return;
        }
        let system = self.x.service.system.as_ref().and_then(|d| d.lock().unwrap().clone());
        let mut text = crate::report::text(&self.x.service.story, system.as_deref(), self.x.service.crash.as_deref());
        let mut open = true;
        let mut close = false;
        let mut save = false;
        egui::Window::new("Fehler melden").open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.label("Was ist passiert? Was haben Sie davor gemacht?");
            ui.add(egui::TextEdit::multiline(&mut self.x.service.story).desired_rows(3).desired_width(f32::INFINITY).hint_text("z. B. Beim Klick auf „Export starten“ blieb das Fenster stehen."));
            ui.add_space(6.0);
            ui.label(RichText::new("Das steht im Bericht").strong());
            ui.label(RichText::new("Enthält: Version, Angaben zum Rechner, letzte Meldungen, Fehlerprotokoll. Enthält nicht: Namen, Ordner, Adressen, Kennwörter, Projekte, Bilder oder Ton. Entfernte Stellen sind als [Pfad], [Adresse] usw. zu sehen.").small().color(TXT_DIM));
            egui::ScrollArea::vertical().id_salt("bericht").max_height(230.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut text.as_str()).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
            });
            if system.is_none() {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new());
                    ui.label("Rechner wird untersucht …");
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(system.is_some(), pill("Bei GitHub senden …", ACCENT)).on_hover_text("Kopiert den Bericht und öffnet im Browser die Seite für Fehlerberichte. Dort einfügen und absenden.").on_disabled_hover_text("Gleich bereit – der Rechner wird noch untersucht").clicked() {
                    ctx.copy_text(std::mem::take(&mut text));
                    crate::report::open_page(&crate::report::issue_url(&self.x.service.story));
                    self.x.service.done = "Der Browser öffnet sich. Dort in das Textfeld klicken, Strg+V drücken und absenden.".into();
                }
                if ui.add(pill("Kopieren", BTN)).clicked() {
                    ctx.copy_text(text.clone());
                    self.x.service.done = "✔ Der Bericht liegt in der Zwischenablage.".into();
                }
                save = ui.add(pill("Als Datei speichern …", BTN)).clicked();
                close = ui.add(pill("Schließen", BTN)).clicked();
            });
            if self.x.service.done.is_empty() {
                ui.label(RichText::new("Berichte bei GitHub sind öffentlich lesbar; zum Absenden ist dort ein kostenloses Konto nötig.").small().color(TXT_DIM));
            } else {
                ui.colored_label(Color32::from_rgb(110, 210, 140), &self.x.service.done);
            }
        });
        if let Some(p) = if save { crate::dlg::file().add_filter("Text", &["txt"]).set_file_name("Schnittwerk-Fehlerbericht.txt").save_file() } else { None } {
            self.x.service.done = match std::fs::write(&p, text.replace('\n', "\r\n")) {
                Ok(()) => format!("✔ Gespeichert: {}", p.display()),
                Err(e) => format!("Speichern ging nicht: {e}. Bitte einen anderen Ordner wählen."),
            };
        }
        if !open || close {
            self.x.service.show_report = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// hint and FFmpeg window at once are the same place on the screen
    fn step(s: &mut Service, works: bool) -> (bool, bool) {
        s.next(works);
        (s.hint_now(), s.show_ffmpeg)
    }

    #[test]
    fn windows_of_the_start_one_after_another() {
        let start = || Service { crash_hint: true, ffmpeg_later: true, ..Default::default() };
        // "Nicht nötig": FFmpeg follows, and once closed it stays closed
        let mut s = start();
        assert_eq!(step(&mut s, false), (true, false));
        s.crash_hint = false;
        assert_eq!(step(&mut s, false), (false, true));
        s.show_ffmpeg = false;
        assert_eq!(step(&mut s, false), (false, false));
        // "Bericht ansehen": only after the report
        let mut s = start();
        (s.crash_hint, s.show_report) = (false, true);
        assert_eq!(step(&mut s, false), (false, false));
        s.show_report = false;
        assert_eq!(step(&mut s, false), (false, true));
        // asked for with a click: at once, the hint comes back afterwards
        let mut s = start();
        s.show_ffmpeg = true;
        assert_eq!(step(&mut s, false), (false, true));
        s.show_ffmpeg = false;
        assert_eq!(step(&mut s, false), (true, false));
        s.crash_hint = false;
        assert_eq!(step(&mut s, false), (false, false));
        // nothing to offer when it is there by now, no waiting without a hint
        let mut s = start();
        s.crash_hint = false;
        assert_eq!(step(&mut s, true), (false, false));
        let mut s = Service { ffmpeg_later: true, ..Default::default() };
        assert_eq!(step(&mut s, false), (false, true));
    }
    fn place(o: &egui::FullOutput, text: &str) -> Option<egui::Pos2> {
        fn look(s: &egui::Shape, text: &str) -> Option<egui::Pos2> {
            match s {
                egui::Shape::Vec(v) => v.iter().find_map(|s| look(s, text)),
                egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
                _ => None,
            }
        }
        o.shapes.iter().find_map(|s| look(&s.shape, text))
    }

    #[test]
    fn hint_buttons_react_and_ffmpeg_follows() {
        const HINT: &str = "Schnittwerk wurde zuletzt nicht normal beendet";
        for (button, report) in [("Nicht nötig", false), ("Bericht ansehen …", true)] {
            let mut r = crate::selftest::rig("starthinweis");
            let s = &mut r.app.x.service;
            (s.crash_hint, s.show_ffmpeg, s.ffmpeg_later) = (true, false, false);
            r.frame(vec![]);
            r.frame(vec![]);
            let o = r.frame(vec![]);
            assert!(place(&o, HINT).is_some());
            let p = place(&o, button).unwrap();
            r.click(p, egui::PointerButton::Primary, Default::default());
            r.frame(vec![]);
            let o = r.frame(vec![]);
            assert!(place(&o, HINT).is_none(), "{button}: Hinweis noch da");
            assert_eq!(r.app.x.service.show_report, report, "{button}");
            assert!(!r.app.x.service.crash_hint);
        }
    }
}
