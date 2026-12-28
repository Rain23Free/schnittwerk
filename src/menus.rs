//! The menu bar, grouped by work step: project, material, cutting, picture, sound, output.
use crate::actions::Action;
use crate::app::*;
use crate::model::*;
use egui::{Color32, RichText, Ui};

/// actions that belong to the colour page (used when one key means two things)
pub fn is_color_action(a: Action) -> bool {
    use Action::*;
    matches!(
        a,
        AddSerialNode
            | AddNodeBefore
            | DeleteGradeNode
            | ToggleGradeNode
            | ResetGradeNode
            | ResetGrade
            | GrabStill
            | ApplyPrevGrade
            | ApplyPrev2Grade
            | CopyGrade
            | PasteGrade
            | BypassGrades
            | PrevClip
            | NextClip
            | AutoBalance
            | ToggleMatte
            | PreviewMemory
            | OriginalMemory
            | PrinterLights
            | RemoteGrading
    )
}

const ANGLES: [Action; 9] = [Action::Angle1, Action::Angle2, Action::Angle3, Action::Angle4, Action::Angle5, Action::Angle6, Action::Angle7, Action::Angle8, Action::Angle9];
const SWITCH: [Action; 9] = [
    Action::SwitchAngle1,
    Action::SwitchAngle2,
    Action::SwitchAngle3,
    Action::SwitchAngle4,
    Action::SwitchAngle5,
    Action::SwitchAngle6,
    Action::SwitchAngle7,
    Action::SwitchAngle8,
    Action::SwitchAngle9,
];

impl App {
    /// radio / check entry that changes state directly; returns true when clicked
    pub fn mr(&mut self, ui: &mut Ui, label: &str, on: bool) -> bool {
        let text = format!("{} {}", if on { "✔" } else { "   " }, label);
        if ui.button(text).clicked() {
            ui.close();
            return true;
        }
        false
    }
    fn mis(&mut self, ui: &mut Ui, list: &[Action]) {
        for a in list {
            self.mi(ui, *a);
        }
    }

    /// test aid (--menu N): draw the contents of a top menu as a fixed panel
    pub fn debug_menu(&mut self, ctx: &egui::Context) {
        let Some(n) = self.x.show_menu else { return };
        egui::Area::new(egui::Id::new("debug_menu")).fixed_pos(egui::pos2(8.0 + n as f32 * 60.0, 24.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_max_width(340.0);
                ui.visuals_mut().override_text_color = Some(TXT);
                match n {
                    1 => self.menu_project(ui),
                    2 => self.menu_material(ui),
                    3 => self.menu_edit(ui),
                    4 => self.menu_cut(ui),
                    5 => self.menu_fine(ui),
                    6 => self.menu_clip(ui),
                    7 => self.menu_marks(ui),
                    8 => self.menu_tracks(ui),
                    9 => self.menu_picture(ui),
                    10 => self.menu_sound(ui),
                    11 => self.menu_play(ui),
                    12 => self.menu_view(ui),
                    13 => self.menu_output(ui),
                    _ => self.menu_program(ui),
                }
            });
        });
    }

    pub fn menu_bar(&mut self, ui: &mut Ui) {
        ui.visuals_mut().override_text_color = Some(TXT);
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Schnittwerk", |ui| self.menu_program(ui));
            ui.menu_button("Projekt", |ui| self.menu_project(ui));
            ui.menu_button("Material", |ui| self.menu_material(ui));
            ui.menu_button("Bearbeiten", |ui| self.menu_edit(ui));
            ui.menu_button("Schnitt", |ui| self.menu_cut(ui));
            ui.menu_button("Feinschnitt", |ui| self.menu_fine(ui));
            ui.menu_button("Clip", |ui| self.menu_clip(ui));
            ui.menu_button("Merker", |ui| self.menu_marks(ui));
            ui.menu_button("Spuren", |ui| self.menu_tracks(ui));
            ui.menu_button("Bild", |ui| self.menu_picture(ui));
            ui.menu_button("Ton", |ui| self.menu_sound(ui));
            ui.menu_button("Abspielen", |ui| self.menu_play(ui));
            ui.menu_button("Ansicht", |ui| self.menu_view(ui));
            ui.menu_button("Ausgeben", |ui| self.menu_output(ui));
        });
    }

    fn menu_program(&mut self, ui: &mut Ui) {
        self.mis(ui, &[Action::About, Action::Manual, Action::ShortcutList]);
        ui.separator();
        self.mis(ui, &[Action::Preferences, Action::KeyboardCustomize]);
        ui.menu_button("Automatisieren", |ui| {
            ui.menu_button("Skript ausführen", |ui| {
            let list = crate::cmd_view::script_list();
            if list.is_empty() {
                ui.label(RichText::new("Keine Skripte – Skriptordner öffnen und .txt-Datei anlegen").color(TXT_DIM));
            }
            for (name, path) in list {
                if ui.button(&name).clicked() {
                    self.run_script(&path);
                    ui.close();
                }
            }
            ui.separator();
            self.mi(ui, Action::ScriptsFolder);
        });
            ui.menu_button("Ordner überwachen", |ui| {
            let on = self.prefs.x.watch_folder.is_some();
            self.mi_check(ui, Action::WatchFolder, on);
            if on && ui.button("Ordnerüberwachung beenden").clicked() {
                self.prefs.x.watch_folder = None;
                self.save_prefs();
                self.notify("Ordnerüberwachung beendet");
                ui.close();
            }
        });
            self.mi(ui, Action::ShowConsole);
        });
        self.mis(ui, &[Action::ExtrasManager, Action::CheckUpdates, Action::ReportError]);
        ui.separator();
        self.mi(ui, Action::Quit);
    }

    fn menu_project(&mut self, ui: &mut Ui) {
        self.mi(ui, Action::NewProject);
        ui.menu_button("Weiterarbeiten an", |ui| {
            let list = recent_projects();
            if list.is_empty() {
                ui.label(RichText::new("Noch keine gespeicherten Projekte").color(TXT_DIM));
            }
            for (name, path) in list {
                if ui.button(name).clicked() {
                    self.load_project(path);
                    ui.close();
                }
            }
        });
        self.mi(ui, Action::ProjectManager);
        ui.separator();
        self.mis(ui, &[Action::SaveProject, Action::SaveProjectAs, Action::TimelineBackup, Action::RevertSaved, Action::OpenBackup]);
        ui.separator();
        self.mis(ui, &[Action::ProjectSettings, Action::ProjectNotes]);
        ui.menu_button("Zusammenarbeit", |ui| {
            let on = !self.project.ext.collab;
            self.mi_check(ui, Action::SingleUser, on);
            let on = self.project.ext.collab;
            self.mi_check(ui, Action::MultiUser, on);
        });
        ui.menu_button("Projektdatei übertragen", |ui| {
            self.mis(ui, &[Action::ImportProject, Action::ExportProject]);
        });
        ui.separator();
        self.mi(ui, Action::CloseProject);
    }

    fn menu_material(&mut self, ui: &mut Ui) {
        self.mis(ui, &[Action::ImportMedia, Action::ImportFolder, Action::CloneMedia]);
        ui.menu_button("Listen laden", |ui| {
            self.mis(ui, &[Action::ImportExchange, Action::ImportEdl, Action::ImportMetaCsv]);
        });
        ui.separator();
        self.mis(ui, &[Action::NewBin, Action::NewSmartBin, Action::FindInPool]);
        ui.menu_button("Beschreiben", |ui| {
            ui.menu_button("Stichwort vergeben", |ui| {
            if self.prefs.x.keywords.is_empty() {
                self.prefs.x.keywords = vec!["Interview".into(), "B-Roll".into(), "Totale".into(), "Nahaufnahme".into(), "Publikum".into(), "Bühne".into()];
            }
            for k in self.prefs.x.keywords.clone() {
                if ui.button(&k).clicked() {
                    self.add_keyword(&k);
                    ui.close();
                }
            }
            ui.separator();
            self.mi(ui, Action::KeywordManager);
        });
            self.mi(ui, Action::PeopleManager);
        });
        ui.separator();
        ui.menu_button("Arbeitskopien", |ui| {
            let up = self.prefs.use_proxies;
            if self.mr(ui, "Arbeitskopien, wo vorhanden", up) {
                if !self.prefs.use_proxies {
                    self.queue.push(Action::ToggleProxies);
                } else {
                    self.notify("Arbeitskopien werden bereits benutzt");
                }
            }
            if self.mr(ui, "Immer die Originale", !up) {
                if self.prefs.use_proxies {
                    self.queue.push(Action::ToggleProxies);
                } else {
                    self.notify("Es werden bereits die Originalmedien verwendet");
                }
            }
            ui.separator();
            self.mis(ui, &[Action::CreateProxies, Action::CreateProxiesAll, Action::DeleteProxies]);
        });
        ui.menu_button("Kameras zusammenführen", |ui| {
            self.mis(ui, &[Action::SyncByAudio, Action::SyncSettings, Action::CreateMulticam]);
        });
        ui.menu_button("Suchen und ordnen", |ui| {
            self.mis(ui, &[Action::RelinkMedia, Action::MediaManagement, Action::ReconformBins, Action::ReconformStorage]);
        });
    }

    fn menu_edit(&mut self, ui: &mut Ui) {
        let ul = self.undo.last().map(|u| format!("Rückgängig: {}", u.0)).unwrap_or("Rückgängig".into());
        if ui.add(egui::Button::new(ul).shortcut_text(self.shortcut_for(Action::Undo).map(|s| s.label()).unwrap_or_default())).clicked() {
            self.queue.push(Action::Undo);
            ui.close();
        }
        let rl = self.redo.last().map(|u| format!("Wiederholen: {}", u.0)).unwrap_or("Wiederholen".into());
        if ui.add(egui::Button::new(rl).shortcut_text(self.shortcut_for(Action::Redo).map(|s| s.label()).unwrap_or_default())).clicked() {
            self.queue.push(Action::Redo);
            ui.close();
        }
        ui.menu_button("Schritte", |ui| {
            self.mi(ui, Action::History);
            ui.separator();
            let n = self.undo.len();
            let steps: Vec<(usize, String)> = self.undo.iter().enumerate().rev().take(20).map(|(i, (l, _))| (i, l.clone())).collect();
            if steps.is_empty() {
                ui.label(RichText::new("Noch keine Schritte").color(TXT_DIM));
            }
            for (i, l) in steps {
                if ui.button(format!("{:3}. {l}", i + 1)).clicked() {
                    for _ in i..n {
                        self.do_undo();
                    }
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Verlauf leeren").clicked() {
                self.undo.clear();
                self.redo.clear();
                self.notify("Verlauf geleert");
                ui.close();
            }
        });
        ui.separator();
        self.mis(ui, &[Action::Copy, Action::Cut, Action::Paste, Action::Duplicate, Action::DuplicateSelection]);
        ui.menu_button("Gezielt einfügen", |ui| {
            self.mis(ui, &[Action::PasteInsert, Action::PasteAttributes, Action::PasteValues, Action::RemoveAttributes]);
        });
        ui.separator();
        self.mis(ui, &[Action::Delete, Action::RippleDelete, Action::RippleCut]);
        ui.menu_button("Teilstück am Playhead", |ui| {
            self.mis(ui, &[Action::CopyHead, Action::CopyTail, Action::CutHead, Action::CutTail]);
        });
        ui.separator();
        self.mis(ui, &[Action::SelectAll, Action::DeselectAll]);
        ui.menu_button("Auswahl nach Lage", |ui| {
            self.mis(ui, &[Action::SelectUnderPlayhead, Action::SelectForward, Action::SelectBackward, Action::SelectTrackForward, Action::SelectTrackBackward]);
            ui.separator();
            self.mis(ui, &[Action::SelPrevClip, Action::SelNextClip, Action::SelNearestClip, Action::SelNearestGap]);
        });
        ui.menu_button("Auswahl nach Merkmal", |ui| {
            self.mis(ui, &[Action::SelAllVideo, Action::SelAllAudio, Action::SelectTransitions, Action::SelSameColor, Action::SelSameSource, Action::SelFlagged, Action::SelDisabled]);
        });
        ui.separator();
        ui.menu_button("Verhalten beim Schneiden", |ui| {
            let on = self.snapping;
            self.mi_check(ui, Action::ToggleSnapping, on);
            let on = self.linked_sel;
            self.mi_check(ui, Action::ToggleLinkedSel, on);
            let on = self.prefs.x.ripple_delete;
            self.mi_check(ui, Action::ToggleRippleDeleteDefault, on);
        });
    }

    fn menu_cut(&mut self, ui: &mut Ui) {
        ui.menu_button("Werkzeug", |ui| {
            let t = self.tool;
            let (focus, range) = (self.x.focus_tool, self.x.range_tool);
            let on = t == Tool::Select && !focus && !range;
            self.mi_check(ui, Action::ToolSelect, on);
            let on = t == Tool::Blade;
            self.mi_check(ui, Action::ToolBlade, on);
            let on = t == Tool::Trim;
            self.mi_check(ui, Action::ToolTrim, on);
            let on = t == Tool::Dynamic;
            self.mi_check(ui, Action::ToolDynamic, on);
            let on = self.x.slide;
            self.mi_check(ui, Action::ToggleSlipSlide, on);
            let on = range;
            self.mi_check(ui, Action::ToolRange, on);
            let on = focus;
            self.mi_check(ui, Action::ToolFocus, on);
        });
        ui.menu_button("Clip einsetzen", |ui| {
            self.mis(ui, &[Action::AppendEdit, Action::InsertEdit, Action::OverwriteEdit, Action::RippleOverwrite, Action::PlaceOnTop, Action::ReplaceEdit, Action::FitToFill]);
        });
        ui.separator();
        self.mis(ui, &[Action::Split, Action::SplitClips, Action::JoinClips]);
        ui.menu_button("Reihenfolge und Lücken", |ui| {
            self.mis(ui, &[Action::SwapLeft, Action::SwapRight]);
            ui.separator();
            self.mis(ui, &[Action::InsertGap, Action::DeleteGap, Action::CloseGaps]);
        });
        ui.menu_button("Übergänge und Blenden", |ui| {
            self.mis(ui, &[Action::AddTransition, Action::AddVideoTransition, Action::AddAudioTransition, Action::TransitionSelection]);
            ui.separator();
            self.mis(ui, &[Action::FadeInToPh, Action::FadeOutToPh]);
        });
        ui.separator();
        ui.menu_button("Mehrere Kameras", |ui| {
            let on = self.mc_view;
            self.mi_check(ui, Action::ToggleMulticamView, on);
            ui.menu_button("Winkel per Taste", |ui| {
            for a in ANGLES {
                self.mi(ui, a);
            }
            ui.separator();
            for a in SWITCH {
                self.mi(ui, a);
            }
            ui.separator();
            self.mis(ui, &[Action::PrevAngle, Action::NextAngle]);
        });
            ui.menu_button("Winkel des Clips", |ui| {
            let mc = self.multicam_at_playhead();
            let names = mc.as_ref().map(|(_, c)| self.multicam_angles(c)).unwrap_or_default();
            let cur = mc.map(|(_, c)| c.angle);
            if names.is_empty() {
                ui.label(RichText::new("Kein Multicam-Clip am Playhead").color(TXT_DIM));
            }
            for (i, n) in names.iter().enumerate().take(9) {
                if self.mr(ui, &format!("Winkel {} – {n}", i + 1), cur == Some(i)) {
                    self.queue.push(SWITCH[i]);
                }
            }
        });
            ui.menu_button("Was geschnitten wird", |ui| {
            let m = self.x.mc_mode;
            self.mi_check(ui, Action::McModeAV, m == 0);
            self.mi_check(ui, Action::McModeV, m == 1);
            self.mi_check(ui, Action::McModeA, m == 2);
            ui.separator();
            self.mi(ui, Action::CreateMulticam);
        });
        });
        ui.menu_button("Automatisch schneiden", |ui| {
            self.mis(ui, &[Action::DetectScenes, Action::SceneDetector, Action::RemoveSilence]);
        });
    }

    fn menu_fine(&mut self, ui: &mut Ui) {
        self.mi(ui, Action::TrimEditor);
        ui.separator();
        ui.menu_button("Anfang und Ende", |ui| {
            self.mis(ui, &[Action::TrimStart, Action::TrimEnd, Action::RippleStart, Action::RippleEnd, Action::TrimToSelection, Action::ExtendEdit]);
        });
        ui.menu_button("Länge", |ui| {
            self.mis(ui, &[Action::ClipDuration, Action::DurMinus1, Action::DurPlus1, Action::DurMinusSec, Action::DurPlusSec]);
        });
        ui.menu_button("Clip bildweise schieben", |ui| {
            self.mis(ui, &[Action::NudgeLeft, Action::NudgeRight, Action::NudgeLeft5, Action::NudgeRight5]);
        });
        ui.menu_button("Schnittstelle bildweise schieben", |ui| {
            self.mis(ui, &[Action::RollLeft, Action::RollRight, Action::RollLeft5, Action::RollRight5]);
        });
        ui.separator();
        ui.menu_button("Schnittstelle anwählen", |ui| {
            self.mis(ui, &[Action::SelNearestEdit, Action::SelPrevEdit, Action::SelNextEdit]);
        let ep = self.x.edit_point.map(|e| ["Out (linker Clip)", "Beide (Rollen)", "In (rechter Clip)"][e.side as usize]).unwrap_or("–");
        let sc = self.shortcut_for(Action::EditPointType).map(|s| s.label()).unwrap_or_default();
        if ui.add(egui::Button::new(format!("Seite der Schnittstelle: {ep}")).shortcut_text(sc)).clicked() {
            self.queue.push(Action::EditPointType);
            ui.close();
        }
        let av = ["Bild und Ton", "nur Bild", "nur Ton"][self.x.ep_av as usize % 3];
        let sc = self.shortcut_for(Action::ToggleEditAV).map(|s| s.label()).unwrap_or_default();
        if ui.add(egui::Button::new(format!("Betrifft: {av}")).shortcut_text(sc)).clicked() {
            self.queue.push(Action::ToggleEditAV);
            ui.close();
        }
            self.mi(ui, Action::RestoreEditPoints);
        });
        ui.menu_button("Angewählte Schnittstelle versetzen", |ui| {
            self.mis(ui, &[Action::ExtendToPlayhead, Action::ExtendToMarker, Action::MoveSelPrevEdit, Action::MoveSelNextEdit]);
        });
        ui.separator();
        ui.menu_button("Ton gegen Bild versetzen", |ui| {
            self.mis(ui, &[Action::SlipAudioLeftSub, Action::SlipAudioRightSub, Action::SlipAudioLeft, Action::SlipAudioRight]);
        });
        ui.menu_button("Stereo-3D", |ui| {
            self.mis(ui, &[Action::SlipEyeLeft, Action::SlipEyeRight]);
            ui.menu_button("Gezeigtes Auge", |ui| {
            for (i, n) in ["Links", "Rechts", "Beide (Stereo)"].iter().enumerate() {
                if self.mr(ui, n, self.x.eye == i as u8) {
                    self.x.eye = i as u8;
                    self.notify(format!("Auge: {n} – das Projekt enthält keine Stereo-3D-Clips, alle Augen zeigen dasselbe Bild"));
                }
            }
        });
        });
    }

    fn menu_clip(&mut self, ui: &mut Ui) {
        self.mis(ui, &[Action::RenameClip, Action::ToggleClipEnabled, Action::ClipInfo]);
        ui.menu_button("Farbe zuweisen", |ui| self.clip_color_menu(ui));
        ui.separator();
        ui.menu_button("Tempo", |ui| self.mis(ui, &[Action::ChangeSpeed, Action::FreezeFrame, Action::ReverseClip, Action::SpeedReset, Action::Speed50, Action::Speed200]));
        ui.menu_button("Tempo-Rampe", |ui| self.mis(ui, &[Action::RampSlowMiddle, Action::RampFaster, Action::RampSlower, Action::RampRemove]));
        ui.menu_button("Lage im Bild", |ui| {
            self.mis(ui, &[Action::StabilizeClip, Action::ResetTransform]);
        });
        ui.menu_button("Keyframes", |ui| {
            self.mis(ui, &[Action::AddKeyframe, Action::AddStaticKeyframe, Action::AddAudioKeyframe]);
            ui.separator();
            self.mis(ui, &[Action::KfLeft, Action::KfRight, Action::KfUp, Action::KfDown]);
            ui.separator();
            self.mis(ui, &[Action::DeleteKeyframe, Action::DeleteAllKeyframes]);
            ui.separator();
            ui.menu_button("In der Timeline zeigen", |ui| {
            for (i, n) in ["Alle Keyframes", "Nur Transformation", "Nur Deckkraft", "Keine"].iter().enumerate() {
                if self.mr(ui, n, self.x.kf_mode == i as u8) {
                    self.x.kf_mode = i as u8;
                    self.notify(format!("Keyframes in der Timeline: {n}"));
                }
            }
        });
        });
        ui.separator();
        ui.menu_button("Zusammenfassen", |ui| {
            self.mis(ui, &[Action::NewCompound, Action::NewFxClip, Action::AddAdjustment, Action::OpenInTimeline]);
            ui.separator();
            self.mis(ui, &[Action::DecomposeClip, Action::DecomposeLayers]);
        });
        ui.menu_button("Bild und Ton koppeln", |ui| {
            self.mis(ui, &[Action::LinkClips, Action::UnlinkClips]);
        });
        ui.menu_button("Fassungen (Takes)", |ui| {
            self.mis(ui, &[Action::TakeSelector, Action::TakeFinalize]);
        });
        ui.separator();
        ui.menu_button("Quelle", |ui| {
            self.mis(ui, &[Action::MatchFrame, Action::MatchFrameSource, Action::CreateSubclip, Action::ExternalEdit]);
            ui.separator();
            let cl = self.target_clips().first().and_then(|id| self.tl().clip(*id)).is_some_and(|c| c.ext.conform_lock);
            let on = cl;
            self.mi_check(ui, Action::ConformLock, on);
            self.mi(ui, Action::ConformToPool);
        });
    }

    fn menu_marks(&mut self, ui: &mut Ui) {
        ui.menu_button("Marker setzen", |ui| {
            for c in ClipColor::ALL.iter().filter(|c| **c != ClipColor::None) {
                let [r, g, b] = c.rgb();
                if ui.button(RichText::new(format!("◆ {}", c.name())).color(Color32::from_rgb(r, g, b))).clicked() {
                    self.add_marker_color(*c);
                    ui.close();
                }
            }
        });
        self.mis(ui, &[Action::AddMarkerEdit, Action::EditMarker, Action::DeleteMarker]);
        ui.menu_button("Mehrere Marker entfernen", |ui| {
            self.mi(ui, Action::DeleteAllMarkers);
            ui.separator();
            for c in ClipColor::ALL.iter().filter(|c| **c != ClipColor::None) {
                let [r, g, b] = c.rgb();
                if ui.button(RichText::new(format!("◆ Nur {}", c.name())).color(Color32::from_rgb(r, g, b))).clicked() {
                    let before = self.tl().markers.len();
                    self.tlm().markers.retain(|m| m.color != *c);
                    let n = before - self.tl().markers.len();
                    self.label("Marker löschen");
                    self.notify(format!("{n} Marker „{}“ gelöscht", c.name()));
                    ui.close();
                }
            }
        });
        ui.separator();
        ui.menu_button("Fähnchen anheften", |ui| {
            for c in ClipColor::ALL.iter().filter(|c| **c != ClipColor::None) {
                let [r, g, b] = c.rgb();
                if ui.button(RichText::new(format!("⚑ {}", c.name())).color(Color32::from_rgb(r, g, b))).clicked() {
                    self.add_flag(*c);
                    ui.close();
                }
            }
        });
        self.mi(ui, Action::FlagRemove);
        ui.menu_button("Mehrere Fähnchen entfernen", |ui| {
            self.mi(ui, Action::FlagClearAll);
            ui.separator();
            for c in ClipColor::ALL.iter().filter(|c| **c != ClipColor::None) {
                let [r, g, b] = c.rgb();
                if ui.button(RichText::new(format!("⚑ Nur {}", c.name())).color(Color32::from_rgb(r, g, b))).clicked() {
                    self.clear_flags(Some(*c));
                    ui.close();
                }
            }
        });
        ui.separator();
        ui.menu_button("Bereich festlegen", |ui| {
            self.mis(ui, &[Action::MarkIn, Action::MarkOut, Action::MarkClip, Action::MarkSelection]);
            ui.separator();
            self.mis(ui, &[Action::MarkVideoIn, Action::MarkVideoOut, Action::MarkAudioIn, Action::MarkAudioOut]);
        });
        ui.menu_button("Bereich aufheben", |ui| {
            self.mis(ui, &[Action::ClearInOut, Action::ClearIn, Action::ClearOut, Action::ClearVideoInOut, Action::ClearAudioInOut]);
        });
        ui.menu_button("Bereich und Marker", |ui| {
            self.mis(ui, &[Action::InOutToDurMarker, Action::InOutFromDurMarker]);
        });
        ui.separator();
        ui.menu_button("Sichtbare Farben", |ui| {
            ui.menu_button("Marker", |ui| self.color_filter_menu(ui, false));
            ui.menu_button("Fähnchen", |ui| self.color_filter_menu(ui, true));
        });
    }

    fn menu_tracks(&mut self, ui: &mut Ui) {
        self.mis(ui, &[Action::NewTimeline, Action::DuplicateTimeline]);
        ui.menu_button("Andere Timeline zeigen", |ui| {
            let tls: Vec<(Id, String)> = self.project.timelines.iter().map(|t| (t.id, t.name.clone())).collect();
            for (id, name) in tls {
                let on = id == self.project.current_timeline;
                if ui.selectable_label(on, name).clicked() {
                    self.stop();
                    self.project.current_timeline = id;
                    self.sel.clear();
                    ui.close();
                }
            }
        });
        self.mis(ui, &[Action::LoadTimelineSource, Action::FindTimelineInPool, Action::CloseTimeline]);
        ui.separator();
        self.mis(ui, &[Action::AddVideoTrack, Action::AddAudioTrack, Action::DeleteEmptyTracks]);
        ui.menu_button("Zielspuren", |ui| {
            let nv = self.tl().video.len();
            let na = self.tl().audio.len();
            ui.label(RichText::new("Ziel für Einfügen/Überschreiben").color(TXT_DIM));
            for i in 0..nv {
                if self.mr(ui, &format!("Video V{}", i + 1), self.target_v == i) {
                    self.target_v = i;
                    self.notify(format!("Zielspur Video: V{}", i + 1));
                }
            }
            ui.separator();
            for i in 0..na {
                if self.mr(ui, &format!("Audio A{}", i + 1), self.target_a == i) {
                    self.target_a = i;
                    self.notify(format!("Zielspur Audio: A{}", i + 1));
                }
            }
        });
        ui.menu_button("Spuren schalten", |ui| {
            ui.menu_button("Bild sichtbar", |ui| self.track_toggle_menu(ui, 3));
            ui.menu_button("Gegen Ändern gesperrt", |ui| self.track_toggle_menu(ui, 1));
            ui.menu_button("Rückt beim Einfügen mit", |ui| self.track_toggle_menu(ui, 2));
            ui.menu_button("Bei Befehlen mit auswählen", |ui| self.track_toggle_menu(ui, 0));
            ui.separator();
            self.mi(ui, Action::ToggleSelTracks);
        });
        ui.menu_button("Spurhöhe", |ui| {
            self.mis(ui, &[Action::TrackHeightUp, Action::TrackHeightDown]);
            ui.separator();
            for (i, n) in ["Klein", "Mittel", "Groß"].iter().enumerate() {
                if self.mr(ui, n, self.x.thumb_size == i as u8) {
                    self.x.thumb_size = i as u8;
                    let h = [32.0, 46.0, 72.0][i];
                    for t in self.tlm().video.iter_mut() {
                        t.height = h;
                    }
                    self.notify(format!("Spurhöhe Video: {n}"));
                }
            }
        });
        ui.separator();
        ui.menu_button("Untertitel", |ui| {
            self.mis(ui, &[Action::AddSubtitle, Action::SpeechSubtitles, Action::ToggleSubtitles]);
            let on = !self.x.hide_sub_lane;
            self.mi_check(ui, Action::ToggleSubLane, on);
            let on = self.x.spell_check;
            self.mi_check(ui, Action::ToggleSpell, on);
            ui.separator();
            self.mis(ui, &[Action::ImportSrt, Action::ExportSrt]);
        });
    }

    fn menu_picture(&mut self, ui: &mut Ui) {
        self.mi(ui, Action::AutoBalance);
        ui.menu_button("Fertige Looks", |ui| {
            for (name, _) in crate::cmd_view::builtin_presets() {
                if ui.button(name).clicked() {
                    self.apply_grade_preset(name);
                    ui.close();
                }
            }
            let own: Vec<String> = self.prefs.x.grade_presets.iter().map(|p| p.0.clone()).collect();
            if !own.is_empty() {
                ui.separator();
            }
            for name in own {
                if ui.button(format!("★ {name}")).clicked() {
                    self.apply_grade_preset(&name);
                    ui.close();
                }
            }
            ui.separator();
            self.mi(ui, Action::SaveGradePreset);
        });
        ui.menu_button("LUT", |ui| {
            self.mis(ui, &[Action::ApplyLut, Action::RemoveLut, Action::ExportCube]);
            ui.menu_button("Mitgelieferte LUTs", |ui| {
            for l in crate::color::BUILTIN_LUTS {
                if ui.button(l.trim_start_matches("builtin:")).clicked() {
                    self.set_lut(Some(l.to_string()));
                    ui.close();
                }
            }
        });
        });
        ui.menu_button("Node", |ui| self.mis(ui, &[Action::AddSerialNode, Action::AddNodeBefore, Action::AddParallelNode, Action::AddLayerNode, Action::DeleteGradeNode, Action::ToggleGradeNode, Action::ResetGradeNode, Action::RenameNode, Action::ToggleMatte]));
        ui.menu_button("Farbe animieren", |ui| self.mis(ui, &[Action::GradeKeyToggle, Action::GradeKeyPrev, Action::GradeKeyNext, Action::GradeKeysClear]));
        ui.menu_button("Farbgruppe", |ui| self.mis(ui, &[Action::GroupNew, Action::GroupLeave, Action::NextGradeTarget]));
        ui.menu_button("Grade übertragen", |ui| {
            self.mis(ui, &[Action::CopyGrade, Action::PasteGrade, Action::ApplyPrevGrade, Action::ApplyPrev2Grade]);
            ui.separator();
            self.mis(ui, &[Action::NodeToSelected, Action::AppendNodeToSelected, Action::NodeToGroup]);
        });
        ui.separator();
        ui.menu_button("Vergleichen", |ui| {
            let on = self.tl().all_clips().any(|c| c.grade.bypass);
            self.mi_check(ui, Action::BypassGrades, on);
            self.mis(ui, &[Action::WipePrev, Action::WipeNext, Action::WipeStill, Action::WipeOff]);
            ui.separator();
            self.mis(ui, &[Action::PrevClip, Action::NextClip]);
            ui.menu_button("Playhead wählen", |ui| {
            for i in 0..4 {
                let n = ["A", "B", "C", "D"][i];
                if self.mr(ui, &format!("Playhead {n}"), self.x.active_ph == i) {
                    self.switch_playhead(i);
                }
            }
        });
        });
        ui.menu_button("Galerie", |ui| {
            self.mis(ui, &[Action::GrabStill, Action::PrevStill, Action::NextStill, Action::ShowGallery]);
            ui.separator();
            self.mis(ui, &[Action::ApplyStill, Action::ApplyStillNode, Action::AppendStillNodes]);
        });
        ui.menu_button("Zwischenstände", |ui| {
            ui.menu_button("Ablage A bis H", |ui| {
            for ch in ['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H'] {
                let has = self.x.mem.contains_key(&ch);
                ui.horizontal(|ui| {
                    if ui.button(format!("Speicher {ch} merken")).clicked() {
                        self.memory_store(ch);
                        ui.close();
                    }
                    if ui.add_enabled(true, egui::Button::new(if has { format!("{ch} laden") } else { format!("{ch} (leer)") })).clicked() {
                        self.memory_load(ch);
                        ui.close();
                    }
                });
            }
        });
            ui.menu_button("Fassungen des Grades", |ui| {
            self.mi(ui, Action::NewVersion);
            let cid = self.color_clip();
            let (vers, cur) = cid.and_then(|id| self.tl().clip(id)).map(|c| (c.ext.versions.clone(), c.ext.version.clone())).unwrap_or_default();
            if !vers.is_empty() {
                ui.separator();
            }
            for (name, _) in vers {
                if self.mr(ui, &format!("Version laden: {name}"), cur == name) {
                    self.load_version(&name);
                }
            }
            ui.separator();
            self.mi(ui, Action::DeleteVersion);
        });
            self.mis(ui, &[Action::PreviewMemory, Action::OriginalMemory]);
        });
        ui.menu_button("KI-Maske", |ui| self.mis(ui, &[Action::AiMaskPerson, Action::AiMaskObject, Action::AiMaskCompute, Action::AiMaskClear]));
        ui.menu_button("Maske verfolgen", |ui| self.mis(ui, &[Action::TrackForward, Action::TrackBackward, Action::TrackClear]));
        ui.menu_button("Farbe in festen Stufen", |ui| {
            let on = self.x.printer_lights;
            self.mi_check(ui, Action::PrinterLights, on);
        for (step, n) in [(1.0f32, "Ganze Stufe"), (0.5, "Halbe Stufe"), (0.25, "Viertelstufe")] {
            ui.menu_button(n, |ui| {
                for (ch, d, label) in [(0, 1.0, "Rot +"), (0, -1.0, "Rot −"), (1, 1.0, "Grün +"), (1, -1.0, "Grün −"), (2, 1.0, "Blau +"), (2, -1.0, "Blau −"), (3, 1.0, "Helligkeit +"), (3, -1.0, "Helligkeit −")] {
                    if ui.button(label).clicked() {
                        self.printer_light(ch, d, step);
                        ui.close();
                    }
                }
            });
        }
        });
        ui.menu_button("Verwerfen", |ui| self.mis(ui, &[Action::ResetGrade, Action::ResetGradesKeepNodes, Action::ResetGradeNode, Action::ResetAllGrades]));
        ui.separator();
        ui.menu_button("Komposition", |ui| {
            self.mis(ui, &[Action::CompOpen, Action::CompCopy, Action::CompPaste, Action::CompReset]);
            ui.separator();
            ui.menu_button("Knoten einsetzen", |ui| {
            self.mis(ui, &[
                Action::CompAddTransform,
                Action::CompAddBlur,
                Action::CompAddColor,
                Action::CompAddBrightness,
                Action::CompAddGlow,
                Action::CompAddText,
                Action::CompAddBackground,
                Action::CompAddMerge,
                Action::CompAddEllipse,
                Action::CompAddRect,
                Action::CompAddMedia,
                Action::CompAddEffect,
                Action::CompAddPlane3D,
                Action::CompAddScene3D,
                Action::CompAddNoise,
                Action::CompAddParticles,
            ]);
        });
            self.mis(ui, &[Action::CompDeleteNode, Action::MacroEditor]);
            ui.separator();
            self.mis(ui, &[Action::ImportComp, Action::ExportComp, Action::RenderCompSequence]);
            ui.separator();
            let on = !self.prefs.x.fx_toolbar_off;
            self.mi_check(ui, Action::ToggleFxToolbar, on);
            self.mi(ui, Action::FxSettings);
        });
    }

    fn menu_sound(&mut self, ui: &mut Ui) {
        let on = self.recorder.is_some();
        self.mi_check(ui, Action::ToggleRecord, on);
        self.mi(ui, Action::Voiceover);
        ui.separator();
        ui.menu_button("Lautstärke", |ui| {
            self.mis(ui, &[Action::NormalizeAudio, Action::ClipGainUp, Action::ClipGainDown, Action::MuteSelected]);
            let on = !self.x.hide_gain_line;
            self.mi_check(ui, Action::ToggleGainLine, on);
        });
        ui.menu_button("Ein- und Ausblenden", |ui| {
            self.mis(ui, &[Action::AudioFadeIn, Action::AudioFadeOut]);
            ui.separator();
            self.mis(ui, &[Action::BatchFadeApply, Action::BatchFadeSettings]);
        });
        ui.menu_button("Rauschen mindern", |ui| {
            self.mis(ui, &[Action::DenoiseLight, Action::DenoiseStrong]);
        });
        ui.menu_button("Kanal des Clips", |ui| {
            let ch = self.target_clips().first().and_then(|id| self.tl().clip(*id)).map(|c| c.audio_channel).unwrap_or(0);
            let on = ch == 0;
            self.mi_check(ui, Action::AudioStereo, on);
            let on = ch == 1;
            self.mi_check(ui, Action::AudioLeft, on);
            let on = ch == 2;
            self.mi_check(ui, Action::AudioRight, on);
        });
        ui.separator();
        ui.menu_button("Mischpult", |ui| {
            self.mis(ui, &[Action::MixerPresets, Action::LinkGroup, Action::VcaAssign]);
            ui.separator();
            self.mis(ui, &[Action::BusAssign, Action::BusFormat]);
            ui.separator();
            self.mis(ui, &[Action::SoloExclusive, Action::ResetMixer]);
        });
        ui.menu_button("Reglerfahrten", |ui| {
            for (i, n) in ["Aus (Keyframes werden ignoriert)", "Lesen (Pegel-Keyframes abspielen)", "Schreiben (Fader während Wiedergabe aufzeichnen)"].iter().enumerate() {
                if self.mr(ui, n, self.x.automation == i as u8) {
                    self.x.automation = i as u8;
                    self.notify(format!("Automation: {n}"));
                }
            }
        });
        ui.menu_button("Abhören", |ui| {
            let (d, m, mu) = {
                let s = self.engine.shared.lock().unwrap();
                (s.dim, s.mono_mon, s.mute_mon)
            };
            self.mi_check(ui, Action::MonitorDim, d);
            self.mi_check(ui, Action::MonitorMono, m);
            self.mi_check(ui, Action::MonitorMute, mu);
            ui.separator();
            ui.menu_button("Mikrofon mithören", |ui| {
            for (i, n) in ["Automatisch", "Eingang (während Aufnahme)", "Wiedergabe", "Aus"].iter().enumerate() {
                if self.mr(ui, n, self.prefs.x.input_monitor == i as u8) {
                    self.prefs.x.input_monitor = i as u8;
                    self.save_prefs();
                    self.notify(format!("Eingabe-Monitoring: {n}"));
                }
            }
        });
            ui.menu_button("Raumklang prüfen", |ui| {
            for (i, n) in ["Stereo", "Mono-Kompatibilität prüfen (Mono-Monitoring)"].iter().enumerate() {
                if self.mr(ui, n, self.x.immersive == i as u8) {
                    self.x.immersive = i as u8;
                    self.engine.shared.lock().unwrap().mono_mon = i == 1;
                    self.notify(format!("Raumklang-Vorschau: {n}"));
                }
            }
        });
        });
        ui.menu_button("Geräte", |ui| {
            self.mis(ui, &[Action::PatchIO, Action::TestTone]);
        });
    }

    fn menu_play(&mut self, ui: &mut Ui) {
        self.mis(ui, &[Action::PlayPause, Action::PlayForward, Action::PlayReverse, Action::Stop, Action::StopReturn]);
        ui.menu_button("Tempo", |ui| {
            self.mis(ui, &[Action::SlowMo, Action::FastForward, Action::FastReverse, Action::FastReview]);
        });
        ui.menu_button("Nur einen Teil", |ui| {
            self.mis(ui, &[Action::PlayInOut, Action::PlayAroundClip, Action::PlayAroundPh, Action::PlayToOut, Action::PlayToEnd, Action::PlayToMarker]);
            ui.separator();
            self.mis(ui, &[Action::Replay, Action::PlayPostroll]);
        });
        let on = self.looping;
        self.mi_check(ui, Action::ToggleLoop, on);
        ui.separator();
        ui.menu_button("Zu einer Stelle", |ui| {
            self.mis(ui, &[Action::GoToTimecode, Action::GoStart, Action::GoEnd, Action::GoToIn, Action::GoToOut]);
            ui.separator();
            self.mis(ui, &[Action::PhClipStart, Action::PhClipMid, Action::PhClipEnd, Action::PhEditPoint]);
        });
        ui.menu_button("In Schritten", |ui| {
            self.mis(ui, &[Action::PrevFrame, Action::NextFrame, Action::Back10, Action::Fwd10, Action::PrevSecond, Action::NextSecond, Action::JumpLeft, Action::JumpRight]);
        });
        ui.menu_button("Zurück zum", |ui| {
            self.mis(ui, &[Action::PrevEdit, Action::PrevMarker, Action::PrevKeyframe, Action::PrevGap]);
        });
        ui.menu_button("Weiter zum", |ui| {
            self.mis(ui, &[Action::NextEdit, Action::NextMarker, Action::NextKeyframe, Action::NextGap]);
        });
        ui.separator();
        ui.menu_button("Flüssiger abspielen", |ui| {
            let on = !self.prefs.x.gpu_off;
            self.mi_check(ui, Action::ToggleGpu, on);
            ui.menu_button("Schärfe der Timeline", |ui| {
            let r = self.play_res;
            self.mi_check(ui, Action::ResFull, r == 1);
            self.mi_check(ui, Action::ResHalf, r == 2);
            self.mi_check(ui, Action::ResQuarter, r == 4);
        });
            ui.menu_button("Schärfe der Fotos", |ui| {
            for (i, n) in ["Voll", "Halb", "Viertel"].iter().enumerate() {
                if self.mr(ui, n, self.prefs.x.photo_res == i as u8) {
                    self.prefs.x.photo_res = i as u8;
                    self.photo.tex_key = 0;
                    self.save_prefs();
                    self.notify(format!("Foto-Vorschau: {n}"));
                }
            }
        });
            ui.menu_button("Schärfe der Effekte", |ui| {
            let half = self.prefs.x.fx_preview_half;
            if self.mr(ui, "Volle Qualität", !half) {
                self.prefs.x.fx_preview_half = false;
                self.save_prefs();
                self.notify("Effekte-Vorschau in voller Qualität");
            }
            if self.mr(ui, "Halbe Auflösung (schneller)", half) {
                self.prefs.x.fx_preview_half = true;
                self.save_prefs();
                self.notify("Effekte-Vorschau in halber Auflösung");
            }
        });
            ui.separator();
            ui.menu_button("Vorausberechnen", |ui| {
            for (i, n) in ["Keiner", "Smart (wiedergegebene Bilder merken)", "Benutzer (nur vorab gerenderte Clips)"].iter().enumerate() {
                if self.mr(ui, n, self.prefs.x.cache_mode == i as u8) {
                    self.prefs.x.cache_mode = i as u8;
                    if i == 0 {
                        self.x.cache.clear();
                        self.x.cache_order.clear();
                    }
                    self.save_prefs();
                    self.notify(format!("Render-Cache: {n}"));
                }
            }
            ui.separator();
            self.mi(ui, Action::CacheClip);
        });
            self.mis(ui, &[Action::ManageCache, Action::ClearCache]);
        });
        ui.menu_button("Zähler zeigt", |ui| {
            for (i, n) in ["Timeline-Timecode", "Quell-Timecode (Clip)", "Bildzähler"].iter().enumerate() {
                if self.mr(ui, n, self.x.tc_mode == i as u8) {
                    self.x.tc_mode = i as u8;
                    self.notify(format!("Anzeige: {n}"));
                }
            }
        });
    }

    fn menu_view(&mut self, ui: &mut Ui) {
        ui.menu_button("Seite öffnen", |ui| {
            for pg in Page::ALL {
                let a = page_action(pg);
                let on = self.page == pg;
                self.mi_check(ui, a, on);
            }
        });
        ui.menu_button("Bereiche", |ui| {
            let list = [
                (Action::ToggleMediaPool, self.show_pool),
                (Action::ToggleEffects, self.show_fx_lib),
                (Action::ToggleEditIndex, self.show_edit_index),
                (Action::ToggleSubtitles, self.show_subtitles),
                (Action::ToggleSourceViewer, self.show_source),
                (Action::ToggleInspector, if self.page == Page::Audio { self.show_inspector_audio } else { self.show_inspector }),
                (Action::ToggleMixer, if self.page == Page::Audio { self.show_mixer_audio } else { self.show_mixer }),
                (Action::ToggleMetadata, self.show_metadata),
                (Action::ToggleScopes, self.show_scopes_win),
                (Action::TimecodeWindow, self.x.show_tc_window),
            ];
            for (a, on) in list {
                self.mi_check(ui, a, on);
            }
        });
        ui.menu_button("Eigene Fenster", |ui| {
            let on = self.x.show_pool_window;
            self.mi_check(ui, Action::TogglePoolWindow, on);
            let on = self.x.show_audio_viewer;
            self.mi_check(ui, Action::ToggleAudioViewer, on);
            let on = self.x.show_tc_window;
            self.mi_check(ui, Action::TimecodeWindow, on);
            self.mi(ui, Action::ShowGallery);
        });
        ui.menu_button("Messanzeigen", |ui| {
            let s = self.show_scopes_win;
            self.mi_check(ui, Action::ToggleScopes, s);
            ui.separator();
            for k in crate::color::ScopeKind::ALL {
                if self.mr(ui, k.name(), self.color.scope == k) {
                    self.color.scope = k;
                    self.show_scopes_win = true;
                    self.notify(format!("Scope: {}", k.name()));
                }
            }
        });
        ui.separator();
        ui.menu_button("Viewer", |ui| {
        let sc = self.shortcut_for(Action::ToggleViewerQ).map(|s| s.label()).unwrap_or_default();
        if ui.add(egui::Button::new(format!("Zeigt gerade: {}", if self.x.viewer_source { "Quelle" } else { "Timeline" })).shortcut_text(sc)).clicked() {
            self.queue.push(Action::ToggleViewerQ);
            ui.close();
        }
            let on = self.x.source_tape;
            self.mi_check(ui, Action::ToggleSourceTape, on);
            ui.menu_button("Anzahl", |ui| {
            let sv = self.x.single_viewer;
            if self.mr(ui, "Quelle und Timeline", !sv) {
                self.x.single_viewer = false;
                self.show_source = true;
                self.notify("Zwei Viewer: Quelle und Timeline");
            }
            if self.mr(ui, "Nur ein Viewer", sv) {
                self.queue.push(Action::ToggleSingleViewer);
            }
        });
            ui.menu_button("Tasten gelten für", |ui| {
            let src = ui.ctx().memory(|m| m.data.get_temp::<bool>(egui::Id::new("source_force")).unwrap_or(false));
            if self.mr(ui, "Timeline / Timeline-Viewer", !src) {
                ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("source_force"), false));
                self.notify("Tasten steuern die Timeline");
            }
            if self.mr(ui, "Quell-Viewer", src) {
                ui.ctx().memory_mut(|m| m.data.insert_temp(egui::Id::new("source_force"), true));
                self.show_source = true;
                self.notify("Tasten (Wiedergabe, In/Out) steuern den Quell-Viewer");
            }
        });
            ui.separator();
            let on = self.x.enhanced_viewer;
            self.mi_check(ui, Action::ToggleEnhancedViewer, on);
            let on = self.cinema;
            self.mi_check(ui, Action::CinemaViewer, on);
            ui.menu_button("Bildgröße", |ui| {
            for (z, n) in [(0.0f32, "Einpassen"), (0.25, "25 %"), (0.5, "50 %"), (1.0, "100 %"), (2.0, "200 %"), (4.0, "400 %")] {
                if self.mr(ui, n, (self.x.viewer_zoom - z).abs() < 0.01) {
                    self.x.viewer_zoom = z;
                    self.notify(format!("Viewer-Zoom: {n}"));
                }
            }
        });
        });
        ui.menu_button("Hilfen im Bild", |ui| {
            ui.menu_button("Schutzrahmen", |ui| {
            for (i, n) in ["Aus", "Bild- und Titelbereich (90 / 80 %)", "Mitte 4:3", "Mitte 1:1 (quadratisch)", "Mitte 9:16 (Hochformat)", "Mitte 4:5"].iter().enumerate() {
                if self.mr(ui, n, self.x.safe_mode == i as u8) {
                    self.x.safe_mode = i as u8;
                    self.safe_area = i == 1;
                    self.notify(format!("Safe Area: {n}"));
                }
            }
        });
            ui.menu_button("Raster", |ui| {
            for (i, n) in ["Aus", "Drittel-Raster", "Feines Raster (10 %)", "Prozent-Skala am Rand"].iter().enumerate() {
                if self.mr(ui, n, self.x.grid == i as u8) {
                    self.x.grid = i as u8;
                    self.notify(format!("Skalen: {n}"));
                }
            }
        });
            ui.menu_button("Mitte und Diagonalen", |ui| {
            for (i, n) in ["Aus", "Mittelkreuz", "Mittellinien", "Diagonalen"].iter().enumerate() {
                if self.mr(ui, n, self.x.guides == i as u8) {
                    self.x.guides = i as u8;
                    self.notify(format!("Hilfslinien: {n}"));
                }
            }
        });
            ui.menu_button("Anfasser", |ui| {
            if self.mr(ui, "Bildschirmsteuerung (Transformieren/Fenster)", !self.x.overlay_off) {
                self.x.overlay_off = false;
                self.notify("Viewer-Overlay an");
            }
            if self.mr(ui, "Aus", self.x.overlay_off) {
                self.x.overlay_off = true;
                self.notify("Viewer-Overlay aus");
            }
        });
            let on = self.x.broadcast_safe;
            self.mi_check(ui, Action::ToggleBroadcastSafe, on);
        });
        ui.menu_button("Vorher und nachher", |ui| {
            let on = self.color.split;
            self.mi_check(ui, Action::ToggleSplitView, on);
            let (byp, bfx) = (self.tl().all_clips().any(|c| c.grade.bypass), self.x.bypass_fx);
            let on = bfx;
            self.mi_check(ui, Action::BypassFx, on);
            let on = byp && bfx;
            self.mi_check(ui, Action::BypassAll, on);
        });
        ui.menu_button("Timeline", |ui| {
            self.mis(ui, &[Action::ZoomFit, Action::ZoomIn, Action::ZoomOut]);
            let on = !self.prefs.x.zoom_at_mouse_off;
            self.mi_check(ui, Action::ToggleZoomAtMouse, on);
            ui.menu_button("Beim Abspielen mitlaufen", |ui| {
            for (i, n) in ["Seitenweise", "Mittig (Playhead bleibt stehen)", "Nicht scrollen"].iter().enumerate() {
                if self.mr(ui, n, self.x.scroll_mode == i as u8) {
                    self.x.scroll_mode = i as u8;
                    self.notify(format!("Timeline scrollen: {n}"));
                }
            }
        });
            ui.separator();
            ui.menu_button("Bilder auf Clips", |ui| {
            for (i, n) in ["Keine Vorschaubilder", "Nur Anfang", "Anfang und Ende", "Filmstreifen"].iter().enumerate() {
                if self.mr(ui, n, self.x.thumb_mode == i as u8) {
                    self.x.thumb_mode = i as u8;
                    self.prefs.show_thumbs = i > 0;
                    self.notify(format!("Vorschaubilder: {n}"));
                }
            }
        });
            ui.menu_button("Text auf Clips", |ui| {
            for (i, n) in ["Clipname", "Clipname und Dauer", "Keine Info"].iter().enumerate() {
                if self.mr(ui, n, self.x.thumb_info == i as u8) {
                    self.x.thumb_info = i as u8;
                    self.notify(format!("Clip-Beschriftung: {n}"));
                }
            }
        });
            ui.menu_button("Höhe der Wellenform", |ui| self.mis(ui, &[Action::WaveZoomIn, Action::WaveZoomOut, Action::WaveZoomReset]));
            ui.separator();
            let on = self.x.show_filenames;
            self.mi_check(ui, Action::ToggleFilenames, on);
            let on = self.x.show_sync_names;
            self.mi_check(ui, Action::ToggleSyncNames, on);
            let on = self.x.audio_layers;
            self.mi_check(ui, Action::ToggleAudioLayers, on);
            let on = self.x.show_dup_frames;
            self.mi_check(ui, Action::ToggleDupFrames, on);
            let on = self.x.show_handles;
            self.mi_check(ui, Action::ToggleHandles, on);
            let on = self.x.preview_marks;
            self.mi_check(ui, Action::TogglePreviewMarks, on);
        });
        ui.separator();
        ui.menu_button("Anordnung", |ui| {
            self.mi(ui, Action::SaveLayout);
            let names: Vec<String> = self.prefs.x.layouts.iter().map(|l| l.0.clone()).collect();
            if !names.is_empty() {
                ui.separator();
            }
            for n in names {
                ui.horizontal(|ui| {
                    if ui.button(format!("Laden: {n}")).clicked() {
                        self.load_layout(&n);
                        ui.close();
                    }
                    if ui.small_button("🗑").on_hover_text("Löschen").clicked() {
                        self.prefs.x.layouts.retain(|l| l.0 != n);
                        self.save_prefs();
                        self.notify(format!("Layout „{n}“ gelöscht"));
                        ui.close();
                    }
                });
            }
            ui.separator();
            self.mi(ui, Action::ResetLayout);
            ui.separator();
            ui.menu_button("Seiten in der Leiste", |ui| {
            for pg in Page::ALL {
                let on = !self.prefs.x.hidden_pages.contains(&pg);
                if self.mr(ui, pg.name(), on) {
                    if on {
                        if self.prefs.x.hidden_pages.len() + 1 >= Page::ALL.len() {
                            self.notify("Mindestens eine Seite muss sichtbar bleiben");
                        } else {
                            self.prefs.x.hidden_pages.push(pg);
                            self.notify(format!("Seite „{}“ ausgeblendet (über Ansicht → Seite öffnen weiter erreichbar)", pg.name()));
                        }
                    } else {
                        self.prefs.x.hidden_pages.retain(|p| *p != pg);
                        self.notify(format!("Seite „{}“ wird angezeigt", pg.name()));
                    }
                    self.save_prefs();
                }
            }
        });
            let on = !self.prefs.x.hide_page_bar;
            self.mi_check(ui, Action::TogglePageBar, on);
        });
        ui.menu_button("Bildschirm anpassen", |ui| {
            let cur = self.prefs.x.display_lut.clone();
            if self.mr(ui, "Keine", cur.is_none()) {
                self.prefs.x.display_lut = None;
                self.save_prefs();
                self.tex_keys.clear();
                self.notify("Bildschirm-LUT aus");
            }
            for l in crate::color::BUILTIN_LUTS {
                if self.mr(ui, l.trim_start_matches("builtin:"), cur.as_deref() == Some(*l)) {
                    self.prefs.x.display_lut = Some(l.to_string());
                    self.save_prefs();
                    self.tex_keys.clear();
                    self.notify(format!("Bildschirm-LUT: {}", l.trim_start_matches("builtin:")));
                }
            }
            ui.separator();
            self.mi(ui, Action::DisplayLutFile);
        });
        let on = self.fullscreen;
        self.mi_check(ui, Action::ToggleFullscreen, on);
    }

    fn menu_output(&mut self, ui: &mut Ui) {
        self.mis(ui, &[Action::QuickExport, Action::ExportFrame]);
        ui.menu_button("Listen und Texte", |ui| {
            self.mis(ui, &[Action::ExportOtio, Action::ExportXml, Action::ExportEdl, Action::ExportSrt, Action::ExportMetaTimeline, Action::ExportMetaPool]);
        });
        ui.separator();
        self.mi(ui, Action::BurnIn);
        ui.menu_button("Bildformat mit Balken", |ui| {
            let cur = self.tl().blanking;
            for (v, n) in [(0.0f32, "Aus"), (1.33, "1,33 (4:3)"), (1.66, "1,66"), (1.78, "1,78 (16:9)"), (1.85, "1,85"), (2.0, "2,00"), (2.35, "2,35"), (2.39, "2,39 (Cinemascope)"), (2.4, "2,40")] {
                if self.mr(ui, n, (cur - v).abs() < 0.005) {
                    self.tlm().blanking = v;
                    self.label("Schwarze Balken");
                    self.notify(if v == 0.0 { "Schwarze Balken aus".to_string() } else { format!("Ausgabe mit schwarzen Balken im Format {n}") });
                }
            }
        });
        ui.separator();
        ui.menu_button("Im Netz", |ui| {
            let on = self.x.remote.is_some();
            self.mi_check(ui, Action::RemoteMonitoring, on);
            self.mis(ui, &[Action::RemoteGrading, Action::RemoteRendering]);
        });
    }

    /// 0 auto select, 1 lock, 2 sync lock, 3 enable (video)
    fn track_toggle_menu(&mut self, ui: &mut Ui, what: u8) {
        let tl = self.tl().clone();
        let mut list: Vec<(TrackKind, usize, String)> = tl.video.iter().enumerate().map(|(i, t)| (TrackKind::Video, i, format!("V{} – {}", i + 1, t.name))).collect();
        if what != 3 {
            list.extend(tl.audio.iter().enumerate().map(|(i, t)| (TrackKind::Audio, i, format!("A{} – {}", i + 1, t.name))));
        }
        for (k, i, name) in list {
            let t = &tl.tracks(k)[i];
            let on = match what {
                0 => !t.ext.no_auto_select,
                1 => t.locked,
                2 => !t.ext.no_sync_lock,
                _ => t.enabled,
            };
            if self.mr(ui, &name, on) {
                let tr = &mut self.tlm().tracks_mut(k)[i];
                match what {
                    0 => tr.ext.no_auto_select = on,
                    1 => tr.locked = !on,
                    2 => tr.ext.no_sync_lock = on,
                    _ => tr.enabled = !on,
                }
                let what_s = ["Mit auswählen", "Gesperrt", "Rückt mit", "Bild sichtbar"][what as usize];
                self.label(what_s);
                self.notify(format!("{what_s} {name}: {}", if on { "aus" } else { "an" }));
            }
        }
        ui.separator();
        let mut set_all = None;
        if ui.button("Alle an").clicked() {
            set_all = Some(true);
        }
        if ui.button("Alle aus").clicked() {
            set_all = Some(false);
        }
        if let Some(v) = set_all {
            let tlm = self.tlm();
            let audio_too = what != 3;
            for t in tlm.video.iter_mut() {
                match what {
                    0 => t.ext.no_auto_select = !v,
                    1 => t.locked = v,
                    2 => t.ext.no_sync_lock = !v,
                    _ => t.enabled = v,
                }
            }
            if audio_too {
                for t in tlm.audio.iter_mut() {
                    match what {
                        0 => t.ext.no_auto_select = !v,
                        1 => t.locked = v,
                        2 => t.ext.no_sync_lock = !v,
                        _ => {}
                    }
                }
            }
            self.label("Spuren");
            self.notify(if v { "Alle Spuren an" } else { "Alle Spuren aus" });
            ui.close();
        }
    }


    pub fn clip_color_menu(&mut self, ui: &mut Ui) {
        for c in ClipColor::ALL {
            let [r, g, b] = c.rgb();
            if ui.button(RichText::new(format!("■ {}", c.name())).color(Color32::from_rgb(r, g, b))).clicked() {
                let sel = self.sel.clone();
                let mut n = 0;
                for id in sel {
                    if let Some(cl) = self.tlm().clip_mut(id) {
                        cl.color = c;
                        n += 1;
                    }
                }
                for id in self.sel_media.clone() {
                    if let Some(m) = self.project.media_mut(id) {
                        m.color = c;
                        n += 1;
                    }
                }
                if n == 0 {
                    self.notify("Bitte zuerst Clips auswählen");
                } else {
                    self.label("Clipfarbe");
                    self.notify(format!("Clipfarbe „{}“ für {n} Clip(s)", c.name()));
                }
                ui.close();
            }
        }
    }


    fn color_filter_menu(&mut self, ui: &mut Ui, flags: bool) {
        if ui.button("Alle").clicked() {
            if flags {
                self.x.flag_hide.clear();
            } else {
                self.x.marker_hide.clear();
            }
            self.notify(if flags { "Alle Fähnchen werden angezeigt" } else { "Alle Marker werden angezeigt" });
            ui.close();
        }
        if ui.button("Keine").clicked() {
            let all: std::collections::HashSet<ClipColor> = ClipColor::ALL.iter().cloned().collect();
            if flags {
                self.x.flag_hide = all;
            } else {
                self.x.marker_hide = all;
            }
            self.notify(if flags { "Fähnchen ausgeblendet" } else { "Marker ausgeblendet" });
            ui.close();
        }
        ui.separator();
        for c in ClipColor::ALL.iter().filter(|c| **c != ClipColor::None) {
            let set = if flags { &self.x.flag_hide } else { &self.x.marker_hide };
            let on = !set.contains(c);
            let [r, g, b] = c.rgb();
            let txt = format!("{} {} {}", if on { "✔" } else { "   " }, if flags { "⚑" } else { "◆" }, c.name());
            if ui.button(RichText::new(txt).color(Color32::from_rgb(r, g, b))).clicked() {
                let set = if flags { &mut self.x.flag_hide } else { &mut self.x.marker_hide };
                if on {
                    set.insert(*c);
                } else {
                    set.remove(c);
                }
                self.notify(format!("{} {}: {}", if flags { "Fähnchen" } else { "Marker" }, c.name(), if on { "ausgeblendet" } else { "sichtbar" }));
                ui.close();
            }
        }
    }
}

/// projects in the library, newest first
pub fn recent_projects() -> Vec<(String, std::path::PathBuf)> {
    let mut v: Vec<(std::time::SystemTime, String, std::path::PathBuf)> = vec![];
    if let Ok(rd) = std::fs::read_dir(projects_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "swproj") {
                let t = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                v.push((t, p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), p));
            }
        }
    }
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().take(12).map(|x| (x.1, x.2)).collect()
}
