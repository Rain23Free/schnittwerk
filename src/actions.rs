//! All commands with names and default keyboard shortcuts.
use egui::Key;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Shortcut {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: String,
}

impl Shortcut {
    pub fn label(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s += "Strg+";
        }
        if self.shift {
            s += "Umschalt+";
        }
        if self.alt {
            s += "Alt+";
        }
        let k = match self.key.as_str() {
            "Space" => "Leertaste",
            "ArrowLeft" => "←",
            "ArrowRight" => "→",
            "ArrowUp" => "↑",
            "ArrowDown" => "↓",
            "Delete" => "Entf",
            "Backspace" => "Rücktaste",
            "Home" => "Pos1",
            "End" => "Ende",
            "Comma" => ",",
            "Period" => ".",
            "OpenBracket" => "[",
            "CloseBracket" => "]",
            "Equals" => "=",
            "Minus" => "-",
            "Plus" => "+",
            "Slash" => "/",
            "Backslash" => "\\",
            "Enter" => "Eingabe",
            "Escape" => "Esc",
            "Backtick" => "`",
            "Num0" => "0",
            "Num1" => "1",
            "Num2" => "2",
            "Num3" => "3",
            "Num4" => "4",
            "Num5" => "5",
            "Num6" => "6",
            "Num7" => "7",
            "Num8" => "8",
            "Num9" => "9",
            other => other,
        };
        s + k
    }
    pub fn key(&self) -> Option<Key> {
        Key::from_name(&self.key).or_else(|| self.key.strip_prefix("Num").and_then(Key::from_name))
    }
}



macro_rules! actions {
    ($( $v:ident, $name:expr, $sc:expr ;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum Action { $($v,)* }
        impl Action {
            pub const ALL: &'static [Action] = &[$(Action::$v,)*];
            pub fn name(self) -> &'static str { match self { $(Action::$v => $name,)* } }
            pub fn default_shortcut(self) -> Option<(&'static str, &'static str)> { match self { $(Action::$v => $sc,)* } }
            pub fn id(self) -> String { format!("{:?}", self) }
        }
    };
}

// shortcut: (modifiers "c" ctrl, "s" shift, "a" alt, key name)
actions! {
    // Datei
    NewProject, "Neues Projekt …", None;
    ProjectManager, "Projektmanager …", Some(("s", "Num0"));
    SaveProject, "Projekt speichern", Some(("c", "S"));
    SaveProjectAs, "Projekt speichern unter …", Some(("cs", "S"));
    ImportMedia, "Medien importieren …", Some(("c", "I"));
    ImportFolder, "Ordner importieren …", None;
    ImportProject, "Projekt importieren …", None;
    ExportProject, "Projekt exportieren …", Some(("c", "E"));
    ExportEdl, "Timeline als EDL exportieren …", None;
    ExportFrame, "Aktuelles Bild als Standbild exportieren …", None;
    QuickExport, "Schnell ausgeben …", Some(("cs", "E"));
    NewTimeline, "Neue Timeline …", Some(("c", "N"));
    DuplicateTimeline, "Timeline duplizieren", None;
    NewBin, "Neuer Bin", Some(("cs", "N"));
    ProjectSettings, "Projekteinstellungen …", Some(("s", "Num9"));
    Preferences, "Einstellungen …", Some(("c", "Comma"));
    KeyboardCustomize, "Tastaturbelegung …", Some(("ca", "K"));
    RelinkMedia, "Fehlende Medien suchen …", None;
    CloneMedia, "Medien klonen (Kopie mit Prüfung) …", None;
    Quit, "Schnittwerk beenden", Some(("c", "Q"));
    // Bearbeiten
    Undo, "Rückgängig", Some(("c", "Z"));
    Redo, "Wiederholen", Some(("cs", "Z"));
    History, "Verlauf …", None;
    Cut, "Ausschneiden", Some(("c", "X"));
    Copy, "Kopieren", Some(("c", "C"));
    Paste, "Einfügen (Zwischenablage)", Some(("c", "V"));
    PasteInsert, "Einfügen und Platz schaffen", Some(("cs", "V"));
    PasteAttributes, "Clip-Einstellungen übertragen …", Some(("a", "V"));
    Delete, "Löschen", Some(("", "Backspace"));
    RippleDelete, "Löschen und aufrücken", Some(("s", "Backspace"));
    SelectAll, "Alles auswählen", Some(("c", "A"));
    DeselectAll, "Nichts auswählen", Some(("cs", "A"));
    SelectForward, "Alles ab Playhead", Some(("", "Y"));
    Duplicate, "Verdoppeln", None;
    InsertEdit, "Einschieben", Some(("", "F9"));
    OverwriteEdit, "Überschreiben", Some(("", "F10"));
    ReplaceEdit, "Austauschen", Some(("", "F11"));
    PlaceOnTop, "Auf freie Spur darüber legen", Some(("", "F12"));
    AppendEdit, "Hinten anhängen", Some(("s", "F12"));
    RippleOverwrite, "Überschreiben und nachrücken", Some(("s", "F10"));
    FitToFill, "Tempo an Lücke anpassen", Some(("s", "F11"));
    SmartInsert, "Am nächsten Schnitt einschieben", None;
    SourceOverwrite, "Eine Spur höher ablegen", None;
    // Trimmen
    ToolSelect, "Auswählen und verschieben", Some(("", "A"));
    ToolTrim, "Kürzen mit Aufrücken", Some(("", "T"));
    ToolDynamic, "Kürzen nach Mausposition", Some(("", "W"));
    ToolBlade, "Schere", Some(("", "B"));
    TrimStart, "Anfang auf Playhead kürzen", Some(("s", "OpenBracket"));
    TrimEnd, "Ende auf Playhead kürzen", Some(("s", "CloseBracket"));
    NudgeLeft, "Um 1 Bild nach links", Some(("", "Comma"));
    NudgeRight, "Um 1 Bild nach rechts", Some(("", "Period"));
    NudgeLeft5, "Um 5 Bilder nach links", Some(("s", "Comma"));
    NudgeRight5, "Um 5 Bilder nach rechts", Some(("s", "Period"));
    ExtendEdit, "Schnittstelle zum Playhead ziehen", Some(("", "E"));
    // Timeline
    Split, "Am Playhead schneiden", Some(("c", "B"));
    ToggleSnapping, "Einrasten", Some(("", "N"));
    ToggleLinkedSel, "Bild und Ton gemeinsam auswählen", Some(("cs", "L"));
    AddVideoTrack, "Videospur hinzufügen", None;
    AddAudioTrack, "Audiospur hinzufügen", None;
    DeleteEmptyTracks, "Leere Spuren löschen", None;
    AddTransition, "Übergang einsetzen", Some(("c", "T"));
    AddVideoTransition, "Übergang nur im Bild", Some(("a", "T"));
    AddAudioTransition, "Übergang nur im Ton", Some(("s", "T"));
    CloseGaps, "Alle Lücken schließen", None;
    DeleteGap, "Lücke am Playhead löschen", None;
    ZoomIn, "Timeline vergrößern", Some(("c", "Plus"));
    ZoomOut, "Timeline verkleinern", Some(("c", "Minus"));
    ZoomFit, "Ganze Timeline anzeigen", Some(("s", "Z"));
    DetectScenes, "Schnitte im Clip erkennen", None;
    AddSubtitle, "Untertitel am Playhead hinzufügen", Some(("ca", "T"));
    ImportSrt, "Untertitel importieren (SRT) …", None;
    ExportSrt, "Untertitel exportieren (SRT) …", None;
    // Clip
    ToggleClipEnabled, "Clip ein/aus", Some(("", "D"));
    ChangeSpeed, "Tempo ändern …", Some(("c", "R"));
    FreezeFrame, "Als Standbild halten", Some(("s", "R"));
    ReverseClip, "Clip rückwärts laufen lassen", None;
    LinkClips, "Clips koppeln", Some(("ca", "L"));
    UnlinkClips, "Clips trennen", None;
    NewCompound, "Zu einem Clip zusammenfassen …", None;
    DecomposeClip, "Zusammenfassung auflösen", None;
    NormalizeAudio, "Audiopegel normalisieren …", None;
    RenameClip, "Clip umbenennen …", None;
    FlagClip, "Clip markieren (Flagge)", Some(("", "G"));
    MatchFrame, "Gleiches Bild in der Quelle zeigen", Some(("", "F"));
    ResetTransform, "Transformation zurücksetzen", None;
    SyncByAudio, "Clips über den Ton ausrichten", None;
    CreateMulticam, "Mehrkamera-Clip aus Auswahl erstellen …", None;
    StabilizeClip, "Clip stabilisieren (verwackelte Aufnahmen)", None;
    DenoiseLight, "Ton entrauschen – leicht", None;
    DenoiseStrong, "Ton entrauschen – stark", None;
    ToggleMulticamView, "Alle Kamerawinkel zeigen", Some(("cs", "Backslash"));
    Angle1, "Auf Kamera 1 schneiden", Some(("", "Num1"));
    Angle2, "Auf Kamera 2 schneiden", Some(("", "Num2"));
    Angle3, "Auf Kamera 3 schneiden", Some(("", "Num3"));
    Angle4, "Auf Kamera 4 schneiden", Some(("", "Num4"));
    Angle5, "Auf Kamera 5 schneiden", Some(("", "Num5"));
    Angle6, "Auf Kamera 6 schneiden", Some(("", "Num6"));
    Angle7, "Auf Kamera 7 schneiden", Some(("", "Num7"));
    Angle8, "Auf Kamera 8 schneiden", Some(("", "Num8"));
    Angle9, "Auf Kamera 9 schneiden", Some(("", "Num9"));
    SwitchAngle1, "Kamera 1 ohne Schnitt", Some(("a", "Num1"));
    SwitchAngle2, "Kamera 2 ohne Schnitt", Some(("a", "Num2"));
    SwitchAngle3, "Kamera 3 ohne Schnitt", Some(("a", "Num3"));
    SwitchAngle4, "Kamera 4 ohne Schnitt", Some(("a", "Num4"));
    SwitchAngle5, "Kamera 5 ohne Schnitt", Some(("a", "Num5"));
    SwitchAngle6, "Kamera 6 ohne Schnitt", Some(("a", "Num6"));
    SwitchAngle7, "Kamera 7 ohne Schnitt", Some(("a", "Num7"));
    SwitchAngle8, "Kamera 8 ohne Schnitt", Some(("a", "Num8"));
    SwitchAngle9, "Kamera 9 ohne Schnitt", Some(("a", "Num9"));
    // Markieren
    MarkIn, "Anfang (In) setzen", Some(("", "I"));
    MarkOut, "Ende (Out) setzen", Some(("", "O"));
    MarkClip, "Bereich um den Clip", Some(("", "X"));
    ClearIn, "Anfang (In) entfernen", Some(("a", "I"));
    ClearOut, "Ende (Out) entfernen", Some(("a", "O"));
    ClearInOut, "Ganzen Bereich entfernen", Some(("a", "X"));
    GoToIn, "Zum In-Punkt", Some(("s", "I"));
    GoToOut, "Zum Out-Punkt", Some(("s", "O"));
    AddMarker, "Marker hinzufügen", Some(("", "M"));
    EditMarker, "Marker bearbeiten …", Some(("s", "M"));
    DeleteMarker, "Marker löschen", Some(("a", "M"));
    NextMarker, "Nächster Marker", Some(("s", "ArrowDown"));
    PrevMarker, "Vorheriger Marker", Some(("s", "ArrowUp"));
    // Ansicht
    CinemaViewer, "Vorschau bildschirmfüllend", Some(("c", "F"));
    ToggleFullscreen, "Vollbildfenster", None;
    ToggleScopes, "Messanzeigen", Some(("cs", "W"));
    ToggleSafeArea, "Schutzrahmen", None;
    ToggleMediaPool, "Media Pool", None;
    ToggleEffects, "Effektbibliothek", None;
    ToggleEditIndex, "Schnittliste", None;
    ToggleSubtitles, "Untertitel-Fenster", None;
    ToggleInspector, "Inspektor", None;
    ToggleMixer, "Mischpult", None;
    ToggleMetadata, "Metadaten", None;
    ToggleSourceViewer, "Quell-Viewer", None;
    ToggleSplitView, "Vorher/Nachher-Ansicht", Some(("c", "W"));
    // Wiedergabe
    PlayPause, "Start / Pause", Some(("", "Space"));
    Stop, "Anhalten", Some(("", "K"));
    PlayForward, "Vorwärts abspielen", Some(("", "L"));
    PlayReverse, "Rückwärts abspielen", Some(("", "J"));
    PrevFrame, "Ein Bild zurück", Some(("", "ArrowLeft"));
    NextFrame, "Ein Bild vor", Some(("", "ArrowRight"));
    PrevSecond, "Eine Sekunde zurück", Some(("s", "ArrowLeft"));
    NextSecond, "Eine Sekunde vor", Some(("s", "ArrowRight"));
    PrevEdit, "Vorheriger Schnitt", Some(("", "ArrowUp"));
    NextEdit, "Nächster Schnitt", Some(("", "ArrowDown"));
    GoStart, "Zum Anfang", Some(("", "Home"));
    GoEnd, "Zum Ende", Some(("", "End"));
    ToggleLoop, "In Schleife", Some(("c", "Slash"));
    PlayInOut, "Von In bis Out", Some(("a", "Slash"));
    GoToTimecode, "Gehe zu Timecode …", Some(("c", "G"));
    ResFull, "Wiedergabe: volle Auflösung", None;
    ResHalf, "Wiedergabe: halbe Auflösung", None;
    ResQuarter, "Wiedergabe: viertel Auflösung", None;
    ToggleProxies, "Arbeitskopien benutzen", None;
    CreateProxies, "Arbeitskopien für Auswahl erzeugen", None;
    CreateProxiesAll, "Arbeitskopien für alle Videos erzeugen", None;
    DeleteProxies, "Arbeitskopien löschen", None;
    // Effekte (Komposition)
    CompAddTransform, "Knoten: Transformieren", None;
    CompAddBlur, "Knoten: Weichzeichnen", None;
    CompAddColor, "Knoten: Farbkorrektur", None;
    CompAddBrightness, "Knoten: Helligkeit/Kontrast", None;
    CompAddGlow, "Knoten: Leuchten", None;
    CompAddText, "Knoten: Text", None;
    CompAddBackground, "Knoten: Hintergrund", None;
    CompAddMerge, "Knoten: Zusammenführen", None;
    CompAddEllipse, "Knoten: Ellipsen-Maske", None;
    CompAddRect, "Knoten: Rechteck-Maske", None;
    CompAddMedia, "Knoten: Medium aus dem Pool", None;
    CompAddEffect, "Knoten: Effekt", None;
    CompAddPlane3D, "Knoten: Fläche im Raum (3D)", None;
    CompAddNoise, "Knoten: Wolken", None;
    CompAddParticles, "Knoten: Partikel", None;
    CompAddScene3D, "Knoten: 3D-Szene", None;
    CompDeleteNode, "Ausgewählten Knoten löschen", None;
    CompReset, "Komposition zurücksetzen", None;
    // Farbe
    AddSerialNode, "Node dahinter einsetzen", Some(("a", "S"));
    AddNodeBefore, "Node davor einsetzen", Some(("s", "S"));
    AddParallelNode, "Node daneben einsetzen (parallel)", Some(("a", "P"));
    AddLayerNode, "Node als Ebene darüber einsetzen", Some(("a", "E"));
    GradeKeyToggle, "Farb-Keyframe setzen oder entfernen", None;
    GradeKeyPrev, "Voriger Farb-Keyframe", None;
    GradeKeyNext, "Nächster Farb-Keyframe", None;
    GradeKeysClear, "Farb-Keyframes des Clips löschen", None;
    GroupNew, "Auswahl zu neuer Farbgruppe", None;
    GroupLeave, "Aus der Farbgruppe nehmen", None;
    NextGradeTarget, "Clip, Gruppe oder Timeline bearbeiten", None;
    ExportCube, "Farbe als LUT sichern (.cube) …", None;
    DeleteGradeNode, "Node löschen", None;
    ToggleGradeNode, "Node ein/aus", Some(("c", "D"));
    ResetGradeNode, "Node zurücksetzen", None;
    ResetGrade, "Grade des Clips verwerfen", Some(("cs", "Home"));
    GrabStill, "Standbild aufnehmen (Galerie)", Some(("ca", "G"));
    ApplyPrevGrade, "Vom vorigen Clip übernehmen", Some(("s", "Equals"));
    CopyGrade, "Grade kopieren", Some(("cs", "C"));
    PasteGrade, "Grade einfügen", Some(("cs", "Y"));
    BypassGrades, "Ohne Farbkorrektur zeigen", Some(("s", "D"));
    PrevClip, "Vorheriger Clip", Some(("c", "ArrowUp"));
    NextClip, "Nächster Clip", Some(("c", "ArrowDown"));
    ApplyLut, "LUT aus Datei anwenden …", None;
    AutoBalance, "Farbstich automatisch entfernen", Some(("as", "C"));
    RemoveLut, "LUT entfernen", None;
    ToggleMatte, "Maske in Schwarzweiß zeigen", Some(("s", "H"));
    // Ton
    ToggleRecord, "Aufnehmen", Some(("a", "Space"));
    MuteSelected, "Clip stumm schalten", None;
    ResetMixer, "Mischpult zurücksetzen", None;
    AudioFadeIn, "Audio einblenden (1 s)", None;
    AudioFadeOut, "Audio ausblenden (1 s)", None;
    // Arbeitsbereich
    PageMedia, "Medien", Some(("s", "Num2"));
    PagePhoto, "Foto", None;
    PageCut, "Schnitt", Some(("s", "Num3"));
    PageEdit, "Edit", Some(("s", "Num4"));
    PageFx, "Effekte", Some(("s", "Num5"));
    PageColor, "Farbe", Some(("s", "Num6"));
    PageAudio, "Ton", Some(("s", "Num7"));
    PageDeliver, "Ausgabe", Some(("s", "Num8"));
    ResetLayout, "Ausgangszustand herstellen", None;
    ShowConsole, "Befehlszeile", Some(("", "F6"));
    // Hilfe
    Manual, "Handbuch …", Some(("", "F1"));
    ShortcutList, "Tastenkürzel …", None;
    About, "Über Schnittwerk", None;

    // ================= erweiterte Menüs
    CheckUpdates, "Nach Updates suchen …", None;
    ReportError, "Fehler melden …", None;
    ToggleGpu, "Bilder auf der Grafikkarte rechnen", None;
    ExtrasManager, "Zusätze verwalten …", None;
    NewSmartBin, "Neuer Such-Bin …", None;
    CloseTimeline, "Timeline schließen", None;
    CloseProject, "Projekt schließen", None;
    TimelineBackup, "Sicherung der Timeline anlegen …", Some(("ca", "S"));
    RevertSaved, "Letzten gespeicherten Stand laden …", None;
    ImportEdl, "Timeline (EDL) importieren …", None;
    ImportMetaCsv, "Metadaten (CSV) in Media Pool importieren …", None;
    ExportMetaPool, "Metadaten aus Media Pool exportieren (CSV) …", None;
    ExportMetaTimeline, "Metadaten aus Timeline exportieren (CSV) …", None;
    ProjectNotes, "Projektnotizen …", None;
    SingleUser, "Allein arbeiten", None;
    MultiUser, "Gemeinsam arbeiten …", None;
    MediaManagement, "Projektmedien sammeln und kopieren …", None;
    ReconformBins, "Timeline aus Bins neu zuordnen …", None;
    ReconformStorage, "Timeline aus Ordnern neu zuordnen …", None;
    RippleCut, "Ausschneiden und aufrücken", Some(("cs", "X"));
    CutHead, "Bis Playhead ausschneiden", None;
    CutTail, "Ab Playhead ausschneiden", None;
    CopyHead, "Bis Playhead kopieren", None;
    CopyTail, "Ab Playhead kopieren", None;
    PasteValues, "Nur Werte einfügen", Some(("as", "V"));
    RemoveAttributes, "Clip-Einstellungen entfernen …", None;
    DuplicateSelection, "Auswahl dahinter wiederholen", None;
    SelectBackward, "Alles bis Playhead", Some(("c", "Y"));
    SelectTrackForward, "Zielspur ab Playhead", Some(("a", "Y"));
    SelectTrackBackward, "Zielspur bis Playhead", Some(("ca", "Y"));
    SelectUnderPlayhead, "Alles unter dem Playhead", None;
    InsertGap, "Lücke einfügen", None;
    SwapLeft, "Mit linkem Nachbarn tauschen", Some(("cs", "Comma"));
    SwapRight, "Mit rechtem Nachbarn tauschen", Some(("cs", "Period"));
    ToggleRippleDeleteDefault, "Beim Löschen immer aufrücken", None;
    PrevAngle, "Vorige Kamera", None;
    NextAngle, "Nächste Kamera", None;
    ToolRange, "Bereich aufziehen", Some(("", "R"));
    ToolFocus, "Oben verschieben, unten kürzen", None;
    ToggleSlipSlide, "Inhalt oder Clip verschieben", Some(("", "S"));
    TrimEditor, "Trim-Editor", None;
    SelNearestClip, "Nächsten Clip beim Playhead", None;
    SelNearestEdit, "Nächste Schnittstelle beim Playhead", None;
    SelNearestGap, "Nächste Lücke beim Playhead", None;
    EditPointType, "Seite der Schnittstelle", Some(("", "U"));
    ToggleEditAV, "Bild, Ton oder beides", Some(("a", "U"));
    SelPrevEdit, "Vorige Schnittstelle", None;
    SelNextEdit, "Nächste Schnittstelle", None;
    SelPrevClip, "Linken Nachbarclip anwählen", None;
    SelNextClip, "Rechten Nachbarclip anwählen", None;
    TrimToSelection, "Auf Bereich kürzen", None;
    ExtendToPlayhead, "Bis zum Playhead ziehen", None;
    ExtendToMarker, "Bis zum nächsten Marker ziehen", None;
    MoveSelPrevEdit, "Zum vorigen Schnitt", None;
    MoveSelNextEdit, "Zum nächsten Schnitt", None;
    DurPlus1, "Länge +1 Bild", None;
    DurMinus1, "Länge −1 Bild", None;
    DurPlusSec, "Länge +1 Sekunde", None;
    DurMinusSec, "Länge −1 Sekunde", None;
    RippleStart, "Anfang kürzen und aufrücken", Some(("cs", "OpenBracket"));
    RippleEnd, "Ende kürzen und aufrücken", Some(("cs", "CloseBracket"));
    RollLeft, "Schnitt 1 Bild nach links rollen", None;
    RollRight, "Schnitt 1 Bild nach rechts rollen", None;
    RollLeft5, "Schnitt 5 Bilder nach links rollen", None;
    RollRight5, "Schnitt 5 Bilder nach rechts rollen", None;
    PhClipStart, "Playhead an den Clipanfang", None;
    PhClipEnd, "Playhead an das Clipende", None;
    PhClipMid, "Playhead in die Clipmitte", None;
    PhEditPoint, "Playhead zum gewählten Schnitt", None;
    RestoreEditPoints, "Letzte Anwahl zurückholen", None;
    FadeInToPh, "Bis Playhead einblenden", Some(("as", "D"));
    FadeOutToPh, "Ab Playhead ausblenden", Some(("as", "G"));
    TransitionSelection, "Übergang für alle ausgewählten Schnitte", None;
    SlipAudioLeft, "Audio 1 Bild nach links", None;
    SlipAudioRight, "Audio 1 Bild nach rechts", None;
    SlipAudioLeftSub, "Audio 1/10 Bild nach links", None;
    SlipAudioRightSub, "Audio 1/10 Bild nach rechts", None;
    SlipEyeLeft, "Linkes Auge versetzen", None;
    SlipEyeRight, "Rechtes Auge versetzen", None;
    SelAllVideo, "Alle Videoclips", None;
    SelAllAudio, "Alle Audioclips", None;
    SelSameColor, "Clips mit gleicher Clipfarbe", None;
    SelSameSource, "Clips aus derselben Quelle", None;
    SelDisabled, "Ausgeschaltete Clips", None;
    SelFlagged, "Clips mit Fähnchen", None;
    SelectTransitions, "Übergänge wählen", None;
    SplitClips, "Ausgewählte Clips schneiden", Some(("c", "Backslash"));
    JoinClips, "Schnitt wieder zusammenfügen", Some(("a", "Backslash"));
    OpenBackup, "Früheren Stand öffnen …", None;
    ImportExchange, "Timeline (OTIO, XML) importieren …", None;
    ExportOtio, "Timeline als OpenTimelineIO exportieren …", None;
    ExportXml, "Timeline als Final-Cut-7-XML exportieren …", None;
    SpeechSubtitles, "Untertitel aus Sprache erzeugen …", None;
    AddAdjustment, "Anpassungsclip einsetzen", None;
    RampSlowMiddle, "Rampe: Mitte in Zeitlupe", None;
    RampFaster, "Rampe: immer schneller", None;
    RampSlower, "Rampe: immer langsamer", None;
    RampRemove, "Rampe entfernen", None;
    MasterStrip, "Kanalzug der Summe", None;
    RemoveSilence, "Stille entfernen …", None;
    Voiceover, "Sprecherton aufnehmen …", None;
    TrackHeightUp, "Spurhöhe vergrößern", None;
    TrackHeightDown, "Spurhöhe verkleinern", None;
    ClipGainUp, "Clip-Pegel +3 dB", None;
    ClipGainDown, "Clip-Pegel −3 dB", None;
    LoadTimelineSource, "Diese Timeline als Quelle laden", None;
    FindTimelineInPool, "Diese Timeline im Media Pool zeigen", None;
    NewFxClip, "Clip mit Komposition anlegen …", None;
    ExternalEdit, "In anderem Programm bearbeiten …", None;
    OpenInTimeline, "Inhalt als Timeline öffnen", None;
    DecomposeLayers, "Ebenen einzeln ablegen", None;
    ClipDuration, "Clipdauer ändern …", Some(("c", "D"));
    SpeedReset, "Tempo zurücksetzen (100 %)", None;
    Speed50, "Tempo 50 %", None;
    Speed200, "Tempo 200 %", None;
    CompOpen, "Auf der Effekte-Seite öffnen", None;
    CompCopy, "Komposition kopieren", None;
    CompPaste, "Komposition einfügen", None;
    TakeSelector, "Fassung auswählen", None;
    TakeFinalize, "Gewählte Fassung übernehmen", None;
    McModeAV, "Bild und Ton schneiden", None;
    McModeV, "Nur Bild schneiden", None;
    McModeA, "Nur Ton schneiden", None;
    CacheClip, "Diesen Clip vorausberechnen", None;
    ConformLock, "Zuordnung zur Quelle festhalten", None;
    ConformToPool, "Clip aus dem Media Pool zuordnen", None;
    FindInPool, "Clip im Media Pool zeigen", Some(("a", "F"));
    MatchFrameSource, "Quellbild in der Timeline suchen", None;
    AudioStereo, "Audiokanal: Stereo", None;
    AudioLeft, "Audiokanal: nur links (auf beide Seiten)", None;
    AudioRight, "Audiokanal: nur rechts (auf beide Seiten)", None;
    MarkVideoIn, "Anfang nur für Bild", Some(("as", "I"));
    MarkVideoOut, "Ende nur für Bild", Some(("as", "O"));
    MarkAudioIn, "Anfang nur für Ton", Some(("ca", "I"));
    MarkAudioOut, "Ende nur für Ton", Some(("ca", "O"));
    InOutToDurMarker, "Aus Bereich einen Marker machen", None;
    InOutFromDurMarker, "Aus Marker einen Bereich machen", None;
    ClearVideoInOut, "Bild-Bereich entfernen", Some(("as", "X"));
    ClearAudioInOut, "Ton-Bereich entfernen", Some(("ca", "X"));
    MarkSelection, "Bereich um die Auswahl", Some(("s", "A"));
    CreateSubclip, "Bereich als eigenen Clip ablegen", Some(("a", "B"));
    AddKeyframe, "Keyframe setzen", Some(("c", "OpenBracket"));
    AddAudioKeyframe, "Keyframe für Lautstärke setzen", None;
    AddStaticKeyframe, "Keyframe mit Haltewert setzen", Some(("c", "CloseBracket"));
    DeleteKeyframe, "Keyframe löschen", Some(("a", "CloseBracket"));
    DeleteAllKeyframes, "Alle Keyframes löschen", None;
    KfLeft, "Gewählte Keyframes früher", None;
    KfRight, "Gewählte Keyframes später", None;
    KfUp, "Gewählte Keyframes höher", None;
    KfDown, "Gewählte Keyframes tiefer", None;
    AddMarkerEdit, "Marker setzen und beschriften …", Some(("c", "M"));
    DeleteAllMarkers, "Alle Marker löschen", None;
    FlagRemove, "Fähnchen entfernen", None;
    FlagClearAll, "Alle Fähnchen löschen", None;
    BypassFx, "Ohne Effekte zeigen", None;
    BypassAll, "Ohne Farbe und Effekte zeigen", None;
    ToggleBroadcastSafe, "Zu helle und zu dunkle Stellen markieren", None;
    ToggleViewerQ, "Zwischen Quelle und Timeline umschalten", Some(("", "Q"));
    ToggleSourceTape, "Alle Quellen am Stück zeigen", Some(("s", "Q"));
    ToggleSelTracks, "Zielspuren an oder aus", Some(("a", "Q"));
    ToggleZoomAtMouse, "Zoom folgt dem Mauszeiger", None;
    WaveZoomIn, "Wellenform höher", None;
    WaveZoomOut, "Wellenform flacher", None;
    WaveZoomReset, "Wellenform normal", None;
    ToggleSpell, "Schreibfehler in Untertiteln melden", None;
    ToggleDupFrames, "Doppelt verwendete Bilder kennzeichnen", None;
    ToggleFilenames, "Dateiname statt Clipname", None;
    ToggleSyncNames, "Namen der Tondateien zeigen", None;
    ToggleAudioLayers, "Pegel und Kanal am Clip zeigen", None;
    ToggleSubLane, "Untertitelzeile zeigen", None;
    ToggleHandles, "Reserve vor und nach dem Clip zeigen", None;
    TogglePreviewMarks, "Länge des Quellclips vorab zeigen", None;
    Replay, "Noch einmal von der Startstelle", Some(("a", "L"));
    PlayPostroll, "2 Sekunden anspielen und zurück", None;
    StopReturn, "Anhalten und zurück zur Startstelle", None;
    FastReverse, "Schnellrücklauf", Some(("s", "J"));
    FastForward, "Schnellvorlauf", Some(("s", "L"));
    SlowMo, "Zeitlupe", Some(("s", "K"));
    FastReview, "Lange Clips schneller zeigen", None;
    PlayAroundClip, "Umgebung des Clips", None;
    PlayAroundPh, "Umgebung des Playheads", None;
    PlayToOut, "Bis zum Out-Punkt", None;
    PlayToEnd, "Bis zum Ende", None;
    PlayToMarker, "Bis zum nächsten Marker", None;
    JumpLeft, "10 Sekunden zurück", Some(("ca", "ArrowLeft"));
    JumpRight, "10 Sekunden vor", Some(("ca", "ArrowRight"));
    PrevKeyframe, "Vorheriger Keyframe", None;
    NextKeyframe, "Nächster Keyframe", None;
    PrevGap, "Vorherige Lücke", None;
    NextGap, "Nächste Lücke", None;
    Back10, "10 Bilder zurück", None;
    Fwd10, "10 Bilder vor", None;
    ClearCache, "Vorausberechnetes löschen", None;
    ManageCache, "Vorausberechnetes verwalten …", None;
    ToggleFxToolbar, "Knotenleiste zeigen", None;
    FxSettings, "Effekte-Einstellungen …", None;
    MacroEditor, "Makro-Editor …", None;
    ImportComp, "Komposition importieren …", None;
    ExportComp, "Komposition exportieren …", None;
    RenderCompSequence, "Speicher-Knoten als Bildfolge rechnen …", None;
    RenameNode, "Node beschriften …", None;
    ResetGradesKeepNodes, "Werte verwerfen, Nodes behalten", None;
    ResetAllGrades, "Grades der ganzen Timeline verwerfen", None;
    NewVersion, "Als neue Fassung sichern …", None;
    DeleteVersion, "Diese Fassung löschen", None;
    ApplyStill, "Grade des Standbilds übernehmen", None;
    ApplyStillNode, "Nur einen Node des Standbilds übernehmen", None;
    AppendStillNodes, "Nodes des Standbilds anhängen", None;
    PrevStill, "Vorheriges Standbild", None;
    NextStill, "Nächstes Standbild", None;
    WipePrev, "Geteiltes Bild mit vorigem Clip", None;
    WipeNext, "Geteiltes Bild mit nächstem Clip", None;
    WipeStill, "Geteiltes Bild mit Standbild", None;
    WipeOff, "Geteiltes Bild aus", None;
    PreviewMemory, "Diesen Stand kurz merken", Some(("as", "P"));
    OriginalMemory, "Zurück zum ersten Stand", Some(("as", "O"));
    ApplyPrev2Grade, "Vom vorvorigen Clip übernehmen", Some(("s", "Minus"));
    SaveGradePreset, "Node als eigenen Look sichern …", None;
    NodeToSelected, "Diesen Node auf Auswahl übertragen", None;
    NodeToGroup, "Diesen Node auf gleichartige Clips übertragen", None;
    AppendNodeToSelected, "Diesen Node bei Auswahl anhängen", None;
    PrinterLights, "Stufen mit Zahlentasten steuern", Some(("ca", "Backtick"));
    TrackForward, "Maske vorwärts verfolgen", None;
    TrackBackward, "Maske rückwärts verfolgen", None;
    TrackClear, "Verfolgung löschen", None;
    AiMaskPerson, "KI-Maske: Person erkennen", None;
    AiMaskObject, "KI-Maske: Gegenstand anklicken", None;
    AiMaskCompute, "KI-Maske neu berechnen", None;
    AiMaskClear, "KI-Maske löschen", None;
    BusFormat, "Kanäle der Summen …", None;
    BusAssign, "Spuren auf Summen legen …", None;
    MixerPresets, "Mischpult-Vorlagen …", None;
    LinkGroup, "Regler gemeinsam bewegen …", None;
    VcaAssign, "Gruppenregler zuweisen …", None;
    PatchIO, "Ein- und Ausgänge wählen …", None;
    TestTone, "Messton …", None;
    SyncSettings, "Ton-Abgleich einstellen …", None;
    SoloExclusive, "Nur die gewählte Spur hören", None;
    BatchFadeSettings, "Serienblenden einstellen …", None;
    BatchFadeApply, "Blenden in Serie setzen", None;
    ClipInfo, "Angaben zum Clip …", None;
    ToggleGainLine, "Lautstärkelinie zeigen", None;
    MonitorDim, "Leiser abhören (−20 dB)", None;
    MonitorMono, "In Mono abhören", None;
    MonitorMute, "Abhören stumm", None;
    TogglePageBar, "Seitenleiste unten zeigen", None;
    ToggleSingleViewer, "Nur ein Viewer", None;
    TogglePoolWindow, "Media Pool als Fenster", None;
    ToggleAudioViewer, "Vorschau auf der Ton-Seite", None;
    ToggleEnhancedViewer, "Vorschau vergrößern", None;
    SaveLayout, "Anordnung sichern …", None;
    BurnIn, "Angaben ins Bild schreiben …", None;
    ShowGallery, "Galerie", None;
    KeywordManager, "Stichwörter verwalten …", None;
    PeopleManager, "Personen verwalten …", None;
    SceneDetector, "Schnitterkennung mit Vorschau …", None;
    TimecodeWindow, "Timecode-Fenster", None;
    RemoteGrading, "Farbe aus der Ferne steuern …", None;
    RemoteMonitoring, "Vorschau im Netz zeigen", None;
    RemoteRendering, "Auf anderem Rechner rendern …", None;
    DisplayLutFile, "LUT-Datei laden …", None;
    ScriptsFolder, "Skriptordner öffnen", None;
    WatchFolder, "Ordner auswählen …", None;
    PhotoExport, "Foto exportieren …", None;
    PhotoExportAll, "Alle Fotos des Albums exportieren …", None;
    PhotoReset, "Foto-Anpassungen zurücksetzen", None;
    PhotoRotate, "Foto drehen (90° rechts)", None;
    PasteAttributesAll, "Alle Clip-Einstellungen übertragen", None;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_are_unique() {
        // scripts call commands by name
        let mut seen = std::collections::HashSet::new();
        let twice: Vec<_> = Action::ALL.iter().map(|a| a.name()).filter(|n| !seen.insert(*n)).collect();
        assert!(twice.is_empty(), "doppelte Namen: {twice:?}");
    }
    #[test]
    fn all_default_shortcut_keys_exist() {
        let mut bad = vec![];
        for a in Action::ALL {
            if let Some((_, k)) = a.default_shortcut() {
                let sc = Shortcut { ctrl: false, shift: false, alt: false, key: k.to_string() };
                if sc.key().is_none() {
                    bad.push(format!("{:?}: {k}", a));
                }
            }
        }
        assert!(bad.is_empty(), "unbekannte Tasten: {bad:?}");
    }
}
