//! Data model: project, media pool, timelines, tracks, clips, grades, effects.
use serde::{Deserialize, Serialize};

pub type Id = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
    Generator,
    Title,
    Compound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GeneratorKind {
    SolidColor,
    ColorBars,
    Gradient,
    FourColor,
    Noise,
    Grid,
    /// adjustment clip: its effects and grade act on everything below
    Adjustment,
}

impl GeneratorKind {
    pub const ALL: [GeneratorKind; 7] = [
        GeneratorKind::SolidColor,
        GeneratorKind::ColorBars,
        GeneratorKind::Gradient,
        GeneratorKind::FourColor,
        GeneratorKind::Noise,
        GeneratorKind::Grid,
        GeneratorKind::Adjustment,
    ];
    pub fn name(self) -> &'static str {
        match self {
            GeneratorKind::SolidColor => "Farbfläche",
            GeneratorKind::ColorBars => "Farbbalken",
            GeneratorKind::Gradient => "Verlauf",
            GeneratorKind::FourColor => "Vierfarb-Verlauf",
            GeneratorKind::Noise => "Rauschen",
            GeneratorKind::Grid => "Raster",
            GeneratorKind::Adjustment => "Anpassungsclip",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TitleKind {
    Text,
    LowerThird,
    Scroll,
    Centered,
}

impl TitleKind {
    pub const ALL: [TitleKind; 4] = [TitleKind::Text, TitleKind::LowerThird, TitleKind::Scroll, TitleKind::Centered];
    pub fn name(self) -> &'static str {
        match self {
            TitleKind::Text => "Text",
            TitleKind::LowerThird => "Bauchbinde",
            TitleKind::Scroll => "Abspann (Rolltitel)",
            TitleKind::Centered => "Titel mittig",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ClipColor {
    #[default]
    None,
    Orange,
    Apricot,
    Yellow,
    Lime,
    Olive,
    Green,
    Teal,
    Navy,
    Blue,
    Purple,
    Violet,
    Pink,
    Tan,
    Beige,
    Brown,
    Chocolate,
}

impl ClipColor {
    pub const ALL: [ClipColor; 17] = [
        ClipColor::None,
        ClipColor::Orange,
        ClipColor::Apricot,
        ClipColor::Yellow,
        ClipColor::Lime,
        ClipColor::Olive,
        ClipColor::Green,
        ClipColor::Teal,
        ClipColor::Navy,
        ClipColor::Blue,
        ClipColor::Purple,
        ClipColor::Violet,
        ClipColor::Pink,
        ClipColor::Tan,
        ClipColor::Beige,
        ClipColor::Brown,
        ClipColor::Chocolate,
    ];
    pub fn name(self) -> &'static str {
        match self {
            ClipColor::None => "Keine",
            ClipColor::Orange => "Orange",
            ClipColor::Apricot => "Apricot",
            ClipColor::Yellow => "Gelb",
            ClipColor::Lime => "Limette",
            ClipColor::Olive => "Oliv",
            ClipColor::Green => "Grün",
            ClipColor::Teal => "Petrol",
            ClipColor::Navy => "Marine",
            ClipColor::Blue => "Blau",
            ClipColor::Purple => "Lila",
            ClipColor::Violet => "Violett",
            ClipColor::Pink => "Pink",
            ClipColor::Tan => "Hellbraun",
            ClipColor::Beige => "Beige",
            ClipColor::Brown => "Braun",
            ClipColor::Chocolate => "Schoko",
        }
    }
    pub fn rgb(self) -> [u8; 3] {
        match self {
            ClipColor::None => [60, 110, 160],
            ClipColor::Orange => [235, 110, 1],
            ClipColor::Apricot => [255, 168, 51],
            ClipColor::Yellow => [226, 169, 0],
            ClipColor::Lime => [159, 198, 21],
            ClipColor::Olive => [94, 153, 32],
            ClipColor::Green => [68, 143, 101],
            ClipColor::Teal => [0, 152, 153],
            ClipColor::Navy => [21, 98, 132],
            ClipColor::Blue => [67, 116, 199],
            ClipColor::Purple => [153, 115, 160],
            ClipColor::Violet => [208, 86, 141],
            ClipColor::Pink => [233, 140, 181],
            ClipColor::Tan => [185, 175, 151],
            ClipColor::Beige => [196, 160, 124],
            ClipColor::Brown => [153, 102, 0],
            ClipColor::Chocolate => [140, 90, 63],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Marker {
    pub frame: i64,
    pub name: String,
    pub note: String,
    pub color: ClipColor,
    /// duration marker: length in frames (0 = point marker)
    #[serde(default)]
    pub duration: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: Id,
    pub name: String,
    pub path: String,
    pub kind: MediaKind,
    pub bin: Id,
    pub duration: f64,
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    pub has_video: bool,
    pub has_audio: bool,
    pub audio_channels: u32,
    pub sample_rate: u32,
    pub codec: String,
    pub audio_codec: String,
    pub file_size: u64,
    pub color: ClipColor,
    pub generator: Option<GeneratorKind>,
    pub title: Option<TitleKind>,
    pub mark_in: Option<f64>,
    pub mark_out: Option<f64>,
    pub markers: Vec<Marker>,
    pub scene: String,
    pub take: String,
    pub comments: String,
    pub keywords: String,
    pub flagged: bool,
    pub rating: u8,
    pub offline: bool,
    #[serde(default)]
    pub ext: MediaExt,
    /// For compound clips: the timeline id used as source
    #[serde(default)]
    pub compound_timeline: Option<Id>,
    /// compound clip whose video tracks are camera angles
    #[serde(default)]
    pub multicam: bool,
    /// low resolution copy for smooth playback (viewer only; export uses the original)
    #[serde(default)]
    pub proxy: Option<String>,
}

impl MediaItem {
    pub fn blank(name: &str, kind: MediaKind) -> Self {
        MediaItem {
            id: 0,
            name: name.into(),
            path: String::new(),
            kind,
            bin: 1,
            duration: 5.0,
            fps: 25.0,
            width: 1920,
            height: 1080,
            has_video: kind != MediaKind::Audio,
            has_audio: kind == MediaKind::Audio,
            audio_channels: if kind == MediaKind::Audio { 2 } else { 0 },
            sample_rate: if kind == MediaKind::Audio { 48000 } else { 0 },
            codec: String::new(),
            audio_codec: String::new(),
            file_size: 0,
            color: ClipColor::None,
            generator: None,
            title: None,
            mark_in: None,
            mark_out: None,
            markers: vec![],
            scene: String::new(),
            take: String::new(),
            comments: String::new(),
            keywords: String::new(),
            flagged: false,
            rating: 0,
            offline: false,
            ext: Default::default(),
            compound_timeline: None,
            multicam: false,
            proxy: None,
        }
    }
    pub fn is_still(&self) -> bool {
        matches!(self.kind, MediaKind::Image | MediaKind::Generator | MediaKind::Title)
    }
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            MediaKind::Video => {
                if self.has_audio {
                    "Video + Audio"
                } else {
                    "Video"
                }
            }
            MediaKind::Audio => "Audio",
            MediaKind::Image => "Standbild",
            MediaKind::Generator => "Generator",
            MediaKind::Title => "Titel",
            MediaKind::Compound => "Zusammengesetzter Clip",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bin {
    pub id: Id,
    pub name: String,
    pub parent: Option<Id>,
    #[serde(default)]
    pub smart: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackKind {
    Video,
    Audio,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Eq3 {
    pub low_db: f32,
    pub mid_db: f32,
    pub high_db: f32,
    pub enabled: bool,
}
impl Default for Eq3 {
    fn default() -> Self {
        Eq3 { low_db: 0.0, mid_db: 0.0, high_db: 0.0, enabled: false }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dynamics {
    pub enabled: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub makeup_db: f32,
}
impl Default for Dynamics {
    fn default() -> Self {
        Dynamics { enabled: false, threshold_db: -18.0, ratio: 3.0, makeup_db: 0.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Track {
    pub id: Id,
    pub name: String,
    pub kind: TrackKind,
    pub clips: Vec<Clip>,
    pub enabled: bool,
    pub locked: bool,
    pub mute: bool,
    pub solo: bool,
    pub armed: bool,
    pub volume_db: f32,
    pub pan: f32,
    pub eq: Eq3,
    pub dynamics: Dynamics,
    pub height: f32,
    pub color: ClipColor,
    #[serde(default)]
    pub ext: TrackExt,
}

impl Track {
    pub fn new(id: Id, kind: TrackKind, index: usize) -> Self {
        Track {
            id,
            name: match kind {
                TrackKind::Video => format!("Video {}", index + 1),
                TrackKind::Audio => format!("Audio {}", index + 1),
            },
            kind,
            clips: vec![],
            enabled: true,
            locked: false,
            mute: false,
            solo: false,
            armed: false,
            volume_db: 0.0,
            pan: 0.0,
            eq: Eq3::default(),
            dynamics: Dynamics::default(),
            height: if kind == TrackKind::Video { 46.0 } else { 40.0 },
            color: ClipColor::None,
            ext: TrackExt::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionKind {
    CrossDissolve,
    DipToBlack,
    DipToWhite,
    WipeLeft,
    WipeRight,
    WipeUp,
    PushLeft,
    SlideLeft,
    IrisCircle,
    SmoothCut,
    AudioCrossfade,
    AdditiveDissolve,
    BlurDissolve,
    WipeDown,
    WipeDiagonal,
    WipeClock,
    BarnDoor,
    Blinds,
    Checker,
    PushRight,
    PushUp,
    PushDown,
    SlideRight,
    IrisDiamond,
    IrisRect,
    ZoomCross,
    Spin,
}

impl TransitionKind {
    pub const VIDEO: [TransitionKind; 26] = [
        TransitionKind::CrossDissolve,
        TransitionKind::DipToBlack,
        TransitionKind::DipToWhite,
        TransitionKind::WipeLeft,
        TransitionKind::WipeRight,
        TransitionKind::WipeUp,
        TransitionKind::PushLeft,
        TransitionKind::SlideLeft,
        TransitionKind::IrisCircle,
        TransitionKind::SmoothCut,
        TransitionKind::AdditiveDissolve,
        TransitionKind::BlurDissolve,
        TransitionKind::WipeDown,
        TransitionKind::WipeDiagonal,
        TransitionKind::WipeClock,
        TransitionKind::BarnDoor,
        TransitionKind::Blinds,
        TransitionKind::Checker,
        TransitionKind::PushRight,
        TransitionKind::PushUp,
        TransitionKind::PushDown,
        TransitionKind::SlideRight,
        TransitionKind::IrisDiamond,
        TransitionKind::IrisRect,
        TransitionKind::ZoomCross,
        TransitionKind::Spin,
    ];
    pub fn name(self) -> &'static str {
        match self {
            TransitionKind::CrossDissolve => "Überblendung",
            TransitionKind::DipToBlack => "Abblende über Schwarz",
            TransitionKind::DipToWhite => "Abblende über Weiß",
            TransitionKind::WipeLeft => "Wischen nach links",
            TransitionKind::WipeRight => "Wischen nach rechts",
            TransitionKind::WipeUp => "Wischen nach oben",
            TransitionKind::PushLeft => "Schieben",
            TransitionKind::SlideLeft => "Hineingleiten",
            TransitionKind::IrisCircle => "Kreisblende",
            TransitionKind::SmoothCut => "Weicher Schnitt",
            TransitionKind::AudioCrossfade => "Audio-Kreuzblende",
            TransitionKind::AdditiveDissolve => "Additive Blende",
            TransitionKind::BlurDissolve => "Unscharfe Blende",
            TransitionKind::WipeDown => "Wischen nach unten",
            TransitionKind::WipeDiagonal => "Wischen diagonal",
            TransitionKind::WipeClock => "Uhrzeiger-Blende",
            TransitionKind::BarnDoor => "Türen-Blende",
            TransitionKind::Blinds => "Jalousie",
            TransitionKind::Checker => "Schachbrett",
            TransitionKind::PushRight => "Schieben nach rechts",
            TransitionKind::PushUp => "Schieben nach oben",
            TransitionKind::PushDown => "Schieben nach unten",
            TransitionKind::SlideRight => "Hineingleiten von links",
            TransitionKind::IrisDiamond => "Rautenblende",
            TransitionKind::IrisRect => "Rechteckblende",
            TransitionKind::ZoomCross => "Zoom-Blende",
            TransitionKind::Spin => "Drehblende",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    /// length in frames; the transition plays over the first `frames` of the clip
    pub frames: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompositeMode {
    Normal,
    Add,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Difference,
    Subtract,
    Divide,
    ColorDodge,
    ColorBurn,
    LinearBurn,
    HardLight,
    SoftLight,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}
impl CompositeMode {
    pub const ALL: [CompositeMode; 20] = [
        CompositeMode::Normal,
        CompositeMode::Add,
        CompositeMode::Multiply,
        CompositeMode::Screen,
        CompositeMode::Overlay,
        CompositeMode::Darken,
        CompositeMode::Lighten,
        CompositeMode::Difference,
        CompositeMode::Subtract,
        CompositeMode::Divide,
        CompositeMode::ColorDodge,
        CompositeMode::ColorBurn,
        CompositeMode::LinearBurn,
        CompositeMode::HardLight,
        CompositeMode::SoftLight,
        CompositeMode::Exclusion,
        CompositeMode::Hue,
        CompositeMode::Saturation,
        CompositeMode::Color,
        CompositeMode::Luminosity,
    ];
    pub fn name(self) -> &'static str {
        match self {
            CompositeMode::Normal => "Normal",
            CompositeMode::Add => "Addieren",
            CompositeMode::Multiply => "Multiplizieren",
            CompositeMode::Screen => "Negativ multiplizieren",
            CompositeMode::Overlay => "Ineinanderkopieren",
            CompositeMode::Darken => "Abdunkeln",
            CompositeMode::Lighten => "Aufhellen",
            CompositeMode::Difference => "Differenz",
            CompositeMode::Subtract => "Subtrahieren",
            CompositeMode::Divide => "Dividieren",
            CompositeMode::ColorDodge => "Farbig abwedeln",
            CompositeMode::ColorBurn => "Farbig nachbelichten",
            CompositeMode::LinearBurn => "Linear nachbelichten",
            CompositeMode::HardLight => "Hartes Licht",
            CompositeMode::SoftLight => "Weiches Licht",
            CompositeMode::Exclusion => "Ausschluss",
            CompositeMode::Hue => "Farbton",
            CompositeMode::Saturation => "Sättigung",
            CompositeMode::Color => "Farbe",
            CompositeMode::Luminosity => "Luminanz",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transform {
    pub zoom_x: f32,
    pub zoom_y: f32,
    pub pos_x: f32,
    pub pos_y: f32,
    pub rotation: f32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub crop_left: f32,
    pub crop_right: f32,
    pub crop_top: f32,
    pub crop_bottom: f32,
    pub opacity: f32,
    pub composite: CompositeMode,
}
impl Default for Transform {
    fn default() -> Self {
        Transform {
            zoom_x: 1.0,
            zoom_y: 1.0,
            pos_x: 0.0,
            pos_y: 0.0,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            crop_left: 0.0,
            crop_right: 0.0,
            crop_top: 0.0,
            crop_bottom: 0.0,
            opacity: 1.0,
            composite: CompositeMode::Normal,
        }
    }
}
impl Transform {
    pub fn is_identity(&self) -> bool {
        (self.zoom_x - 1.0).abs() < 1e-4
            && (self.zoom_y - 1.0).abs() < 1e-4
            && self.pos_x.abs() < 1e-4
            && self.pos_y.abs() < 1e-4
            && self.rotation.abs() < 1e-4
            && !self.flip_h
            && !self.flip_v
            && self.crop_left == 0.0
            && self.crop_right == 0.0
            && self.crop_top == 0.0
            && self.crop_bottom == 0.0
    }
}

/// Clip effects (from the effects library)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FxKind {
    GaussianBlur,
    Sharpen,
    Vignette,
    BlackWhite,
    Invert,
    Mosaic,
    FilmGrain,
    MirrorH,
    Glow,
    Sepia,
    Posterize,
    EdgeDetect,
    ChromaKey,
    LumaKey,
    DirectionalBlur,
    RadialBlur,
    LensDistortion,
    ChromaticAberration,
    Halation,
    SkinSmooth,
    Dehaze,
    TiltShift,
    Emboss,
    Kaleidoscope,
    Waves,
    Scanlines,
    Glitch,
    FilmDamage,
    CameraShake,
    Outline,
    RoundCorners,
    DropShadow,
    Flicker,
    Thermal,
    /// OpenFX plugin, see Fx::ofx
    Plugin,
}
impl FxKind {
    pub const ALL: [FxKind; 34] = [
        FxKind::GaussianBlur,
        FxKind::Sharpen,
        FxKind::Vignette,
        FxKind::BlackWhite,
        FxKind::Invert,
        FxKind::Mosaic,
        FxKind::FilmGrain,
        FxKind::MirrorH,
        FxKind::Glow,
        FxKind::Sepia,
        FxKind::Posterize,
        FxKind::EdgeDetect,
        FxKind::ChromaKey,
        FxKind::LumaKey,
        FxKind::DirectionalBlur,
        FxKind::RadialBlur,
        FxKind::LensDistortion,
        FxKind::ChromaticAberration,
        FxKind::Halation,
        FxKind::SkinSmooth,
        FxKind::Dehaze,
        FxKind::TiltShift,
        FxKind::Emboss,
        FxKind::Kaleidoscope,
        FxKind::Waves,
        FxKind::Scanlines,
        FxKind::Glitch,
        FxKind::FilmDamage,
        FxKind::CameraShake,
        FxKind::Outline,
        FxKind::RoundCorners,
        FxKind::DropShadow,
        FxKind::Flicker,
        FxKind::Thermal,
    ];
    pub fn name(self) -> &'static str {
        match self {
            FxKind::GaussianBlur => "Weichzeichner",
            FxKind::Sharpen => "Schärfen",
            FxKind::Vignette => "Vignette",
            FxKind::BlackWhite => "Schwarzweiß",
            FxKind::Invert => "Invertieren",
            FxKind::Mosaic => "Mosaik (Verpixeln)",
            FxKind::FilmGrain => "Filmkorn",
            FxKind::MirrorH => "Spiegeln",
            FxKind::Glow => "Leuchten",
            FxKind::Sepia => "Sepia",
            FxKind::Posterize => "Tontrennung",
            FxKind::EdgeDetect => "Kantenerkennung",
            FxKind::ChromaKey => "Farbstanze (Greenscreen)",
            FxKind::LumaKey => "Helligkeitsstanze",
            FxKind::DirectionalBlur => "Bewegungsunschärfe",
            FxKind::RadialBlur => "Zoom-Unschärfe",
            FxKind::LensDistortion => "Objektiv-Verzeichnung",
            FxKind::ChromaticAberration => "Farbsäume",
            FxKind::Halation => "Lichthof",
            FxKind::SkinSmooth => "Haut glätten",
            FxKind::Dehaze => "Dunst entfernen",
            FxKind::TiltShift => "Miniatur-Effekt",
            FxKind::Emboss => "Relief",
            FxKind::Kaleidoscope => "Kaleidoskop",
            FxKind::Waves => "Wellen",
            FxKind::Scanlines => "Fernsehzeilen",
            FxKind::Glitch => "Bildstörung",
            FxKind::FilmDamage => "Alter Film",
            FxKind::CameraShake => "Kamerawackeln",
            FxKind::Outline => "Rahmen",
            FxKind::RoundCorners => "Runde Ecken",
            FxKind::DropShadow => "Schlagschatten",
            FxKind::Flicker => "Lichtflackern",
            FxKind::Thermal => "Wärmebild",
            FxKind::Plugin => "Plugin",
        }
    }
    pub fn default_amount(self) -> f32 {
        match self {
            FxKind::GaussianBlur => 4.0,
            FxKind::Sharpen => 0.5,
            FxKind::Vignette => 0.5,
            FxKind::BlackWhite => 1.0,
            FxKind::Invert => 1.0,
            FxKind::Mosaic => 16.0,
            FxKind::FilmGrain => 0.15,
            FxKind::MirrorH => 1.0,
            FxKind::Glow => 0.5,
            FxKind::Sepia => 1.0,
            FxKind::Posterize => 6.0,
            FxKind::EdgeDetect => 1.0,
            FxKind::ChromaKey => 0.35,
            FxKind::LumaKey => 0.2,
            FxKind::DirectionalBlur => 20.0,
            FxKind::RadialBlur => 0.2,
            FxKind::LensDistortion => 0.1,
            FxKind::ChromaticAberration => 0.3,
            FxKind::Halation => 0.4,
            FxKind::SkinSmooth => 0.5,
            FxKind::Dehaze => 0.4,
            FxKind::TiltShift => 12.0,
            FxKind::Emboss => 1.0,
            FxKind::Kaleidoscope => 6.0,
            FxKind::Waves => 0.2,
            FxKind::Scanlines => 0.4,
            FxKind::Glitch => 0.4,
            FxKind::FilmDamage => 0.5,
            FxKind::CameraShake => 0.2,
            FxKind::Outline => 0.01,
            FxKind::RoundCorners => 0.1,
            FxKind::DropShadow => 0.6,
            FxKind::Flicker => 0.3,
            FxKind::Thermal => 1.0,
            FxKind::Plugin => 1.0,
        }
    }
    pub fn amount_range(self) -> (f32, f32) {
        match self {
            FxKind::GaussianBlur => (0.0, 40.0),
            FxKind::Mosaic => (2.0, 128.0),
            FxKind::Posterize => (2.0, 32.0),
            FxKind::DirectionalBlur => (0.0, 120.0),
            FxKind::LensDistortion => (-1.0, 1.0),
            FxKind::TiltShift => (0.0, 40.0),
            FxKind::Kaleidoscope => (2.0, 16.0),
            FxKind::Outline => (0.0, 0.1),
            FxKind::RoundCorners => (0.0, 0.5),
            _ => (0.0, 1.0),
        }
    }
    /// further parameters: (name, from, to, default)
    pub fn params(self) -> &'static [(&'static str, f32, f32, f32)] {
        match self {
            FxKind::Vignette => &[("Größe", 0.1, 1.0, 0.35), ("Weichheit", 0.05, 1.0, 0.65)],
            FxKind::FilmGrain => &[("Korngröße", 1.0, 6.0, 1.0), ("Farbanteil", 0.0, 1.0, 0.0)],
            FxKind::Glow => &[("Schwelle", 0.0, 1.0, 0.6), ("Radius", 1.0, 80.0, 12.0)],
            FxKind::ChromaKey => &[("Farbton (°)", 0.0, 360.0, 120.0), ("Weichheit", 0.01, 0.6, 0.12), ("Farbsaum entfernen", 0.0, 1.0, 0.8), ("Nur Maske zeigen", 0.0, 1.0, 0.0)],
            FxKind::LumaKey => &[("Weichheit", 0.01, 0.5, 0.1), ("Umkehren", 0.0, 1.0, 0.0)],
            FxKind::DirectionalBlur => &[("Winkel (°)", -180.0, 180.0, 0.0)],
            FxKind::RadialBlur => &[("Mitte X", 0.0, 1.0, 0.5), ("Mitte Y", 0.0, 1.0, 0.5)],
            FxKind::Halation => &[("Schwelle", 0.0, 1.0, 0.65), ("Radius", 1.0, 80.0, 18.0)],
            FxKind::SkinSmooth => &[("Radius", 1.0, 20.0, 6.0), ("Farbton Haut (°)", 0.0, 60.0, 22.0)],
            FxKind::TiltShift => &[("Lage der Schärfe", 0.0, 1.0, 0.5), ("Höhe der Schärfe", 0.02, 1.0, 0.25)],
            FxKind::Kaleidoscope => &[("Drehung (°)", -180.0, 180.0, 0.0)],
            FxKind::Waves => &[("Wellenlänge", 0.02, 1.0, 0.15), ("Tempo", 0.0, 5.0, 1.0)],
            FxKind::Scanlines => &[("Zeilenabstand", 2.0, 12.0, 3.0)],
            FxKind::CameraShake => &[("Tempo", 0.1, 5.0, 1.0)],
            FxKind::Outline => &[("Rot", 0.0, 1.0, 1.0), ("Grün", 0.0, 1.0, 1.0), ("Blau", 0.0, 1.0, 1.0)],
            FxKind::DropShadow => &[("Abstand", 0.0, 0.2, 0.02), ("Winkel (°)", -180.0, 180.0, -45.0), ("Weichheit", 0.0, 60.0, 14.0)],
            FxKind::Flicker => &[("Tempo", 0.1, 5.0, 1.0)],
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fx {
    pub kind: FxKind,
    pub amount: f32,
    pub enabled: bool,
    /// values of `FxKind::params` (missing ones use the default)
    #[serde(default)]
    pub p: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ofx: Option<Box<crate::ofx::OfxFx>>,
}
impl Fx {
    pub fn new(kind: FxKind) -> Self {
        Fx { kind, amount: kind.default_amount(), enabled: true, p: kind.params().iter().map(|d| d.3).collect(), ofx: None }
    }
    pub fn plugin(p: &crate::ofx::PluginInfo) -> Self {
        Fx { ofx: Some(Box::new(crate::ofx::OfxFx { file: p.file.clone(), id: p.id.clone(), label: p.label.clone(), vals: Default::default() })), ..Fx::new(FxKind::Plugin) }
    }
    pub fn name(&self) -> String {
        self.ofx.as_ref().map_or_else(|| self.kind.name().to_string(), |o| o.label.clone())
    }
    pub fn get(&self, i: usize) -> f32 {
        self.p.get(i).copied().unwrap_or_else(|| self.kind.params().get(i).map(|d| d.3).unwrap_or(0.0))
    }
    pub fn set(&mut self, i: usize, v: f32) {
        while self.p.len() < self.kind.params().len() {
            self.p.push(self.kind.params()[self.p.len()].3);
        }
        if let Some(x) = self.p.get_mut(i) {
            *x = v;
        }
    }
}

/// Title text settings
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TitleSettings {
    pub text: String,
    pub size: f32,
    pub color: [u8; 4],
    pub bg_color: [u8; 4],
    pub background: bool,
    pub pos_x: f32,
    pub pos_y: f32,
    pub bold: bool,
    pub tracking: f32,
    #[serde(default)]
    pub x: TitleStyle,
}
impl Default for TitleSettings {
    fn default() -> Self {
        TitleSettings {
            text: "Titel".into(),
            size: 0.08,
            color: [255, 255, 255, 255],
            bg_color: [0, 0, 0, 160],
            background: false,
            pos_x: 0.0,
            pos_y: 0.0,
            bold: false,
            tracking: 0.0,
            x: TitleStyle::default(),
        }
    }
}

/// font, outline, shadow and animation of a title
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TitleStyle {
    /// font family, empty = Segoe UI
    pub font: String,
    /// 0 left, 1 centre, 2 right
    pub align: u8,
    pub line_spacing: f32,
    /// outline width as a fraction of the text size
    pub outline: f32,
    pub outline_color: [u8; 4],
    pub shadow: f32,
    pub shadow_blur: f32,
    pub shadow_color: [u8; 4],
    /// index into TitleStyle::ANIM
    pub anim_in: u8,
    pub anim_out: u8,
    pub anim_frames: i64,
}
impl Default for TitleStyle {
    fn default() -> Self {
        TitleStyle {
            font: String::new(),
            align: 1,
            line_spacing: 1.0,
            outline: 0.0,
            outline_color: [0, 0, 0, 255],
            shadow: 0.0,
            shadow_blur: 0.1,
            shadow_color: [0, 0, 0, 200],
            anim_in: 0,
            anim_out: 0,
            anim_frames: 15,
        }
    }
}
impl TitleStyle {
    pub const ANIM: [&'static str; 8] = ["Keine", "Einblenden", "Von unten", "Von links", "Von rechts", "Aufziehen", "Schreibmaschine", "Unscharf"];
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GeneratorSettings {
    pub color_a: [u8; 3],
    pub color_b: [u8; 3],
    pub color_c: [u8; 3],
    pub color_d: [u8; 3],
    pub angle: f32,
}
impl Default for GeneratorSettings {
    fn default() -> Self {
        GeneratorSettings {
            color_a: [20, 60, 140],
            color_b: [230, 120, 40],
            color_c: [40, 160, 90],
            color_d: [200, 40, 120],
            angle: 0.0,
        }
    }
}

// ---------------------------------------------------------------- Color grading

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Wheel {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub y: f32,
}
impl Wheel {
    pub fn zero() -> Self {
        Wheel { r: 0.0, g: 0.0, b: 0.0, y: 0.0 }
    }
    pub fn one() -> Self {
        Wheel { r: 1.0, g: 1.0, b: 1.0, y: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowShape {
    Circle,
    Linear,
    Rectangle,
    Polygon,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PowerWindow {
    pub enabled: bool,
    pub shape: WindowShape,
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    pub angle: f32,
    pub softness: f32,
    pub invert: bool,
    /// tracking data: (frame relative to clip start, dx, dy)
    #[serde(default)]
    pub track: Vec<[f32; 3]>,
    /// polygon points relative to the centre (fractions of width/height)
    #[serde(default)]
    pub poly: Vec<[f32; 2]>,
}
impl Default for PowerWindow {
    fn default() -> Self {
        PowerWindow {
            enabled: false,
            shape: WindowShape::Circle,
            cx: 0.5,
            cy: 0.5,
            w: 0.4,
            h: 0.5,
            angle: 0.0,
            softness: 0.15,
            invert: false,
            track: vec![],
            poly: vec![],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Qualifier {
    pub enabled: bool,
    pub hue_center: f32,
    pub hue_width: f32,
    pub sat_low: f32,
    pub sat_high: f32,
    pub lum_low: f32,
    pub lum_high: f32,
    pub softness: f32,
    pub invert: bool,
    pub show_matte: bool,
}
impl Default for Qualifier {
    fn default() -> Self {
        Qualifier {
            enabled: false,
            hue_center: 25.0,
            hue_width: 40.0,
            sat_low: 0.1,
            sat_high: 1.0,
            lum_low: 0.05,
            lum_high: 0.95,
            softness: 0.1,
            invert: false,
            show_matte: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GradeNode {
    pub label: String,
    pub enabled: bool,
    pub lift: Wheel,
    pub gamma: Wheel,
    pub gain: Wheel,
    pub offset: Wheel,
    pub contrast: f32,
    pub pivot: f32,
    pub saturation: f32,
    pub hue: f32,
    pub temperature: f32,
    pub tint: f32,
    pub lum_mix: f32,
    pub shadows: f32,
    pub highlights: f32,
    pub midtone_detail: f32,
    pub color_boost: f32,
    /// custom curves: control points (x,y) in 0..1 for Y, R, G, B
    pub curve_y: Vec<[f32; 2]>,
    pub curve_r: Vec<[f32; 2]>,
    pub curve_g: Vec<[f32; 2]>,
    pub curve_b: Vec<[f32; 2]>,
    pub lut: Option<String>,
    pub window: PowerWindow,
    pub qualifier: Qualifier,
    pub blur: f32,
    pub sharpen: f32,
    pub noise_reduction: f32,
    /// RGB mixer rows (out r = r.r*R + r.g*G + r.b*B ...)
    pub mixer: [[f32; 3]; 3],
    pub mixer_enabled: bool,
    pub key_output_gain: f32,
    #[serde(default)]
    pub x: NodeExt,
}

/// how a node is connected to the one before it
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeMix {
    /// works on the result of the nodes before it
    #[default]
    Serial,
    /// same input as the previous node, the changes are added up
    Parallel,
    /// same input as the previous node, laid over it (with its mask)
    Layer,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NodeExt {
    pub mix: NodeMix,
    /// hue vs hue/sat/lum, lum vs sat, sat vs sat, sat vs lum: points (x, y), y 0.5 = unchanged; empty = off
    pub hc: [Vec<[f32; 2]>; 6],
    /// log wheels: shadows, midtones, highlights
    pub log: [Wheel; 3],
    pub log_low: f32,
    pub log_high: f32,
    /// zones (black, dark, shadow, light, highlight, specular): exposure in stops, saturation
    pub zones: [[f32; 2]; 6],
    pub cst: Cst,
    /// soft clip of the highlights / shadows
    pub clip_high: f32,
    pub clip_low: f32,
    /// mask found by the computer (person, clicked object)
    pub ai: AiMask,
}

/// mask pictures computed in advance, one per picture of the source
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AiMask {
    pub enabled: bool,
    /// file in the mask folder (see ai_mask.rs), empty = not computed yet
    pub file: String,
    pub invert: bool,
    /// moves the edge outwards (+) or inwards (-), -1..1
    pub grow: f32,
    /// softness of the edge 0..1
    pub soft: f32,
    /// 0 = people, 1 = the clicked thing
    pub kind: u8,
    pub points: Vec<AiPoint>,
    /// medium the mask was made for
    pub of: Id,
    /// the mask of the picture being rendered, filled in by the renderer
    #[serde(skip)]
    pub live: LiveMask,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct AiPoint {
    /// picture of the source
    pub frame: i64,
    pub x: f32,
    pub y: f32,
    /// belongs to it, or explicitly does not
    pub add: bool,
}
impl AiMask {
    pub fn active(&self) -> Option<&MaskPic> {
        self.live.0.as_deref().filter(|_| self.enabled)
    }
}
#[derive(Debug)]
pub struct MaskPic {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}
impl MaskPic {
    /// value at a position 0..1, smoothly between the points
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let (u, v) = (x * self.w as f32 - 0.5, y * self.h as f32 - 0.5);
        let (x0, y0) = (u.floor(), v.floor());
        let (fx, fy) = (u - x0, v - y0);
        let g = |x: f32, y: f32| self.v[y.clamp(0.0, self.h as f32 - 1.0) as usize * self.w + x.clamp(0.0, self.w as f32 - 1.0) as usize];
        let a = g(x0, y0) + (g(x0 + 1.0, y0) - g(x0, y0)) * fx;
        let b = g(x0, y0 + 1.0) + (g(x0 + 1.0, y0 + 1.0) - g(x0, y0 + 1.0)) * fx;
        a + (b - a) * fy
    }
}
/// only a helper of the renderer: never compared, never saved
#[derive(Clone, Debug, Default)]
pub struct LiveMask(pub Option<std::sync::Arc<MaskPic>>);
impl PartialEq for LiveMask {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Default for NodeExt {
    fn default() -> Self {
        NodeExt {
            mix: NodeMix::Serial,
            hc: Default::default(),
            log: [Wheel::zero(), Wheel::zero(), Wheel::zero()],
            log_low: 0.333,
            log_high: 0.55,
            zones: [[0.0, 1.0]; 6],
            cst: Cst::default(),
            clip_high: 0.0,
            clip_low: 0.0,
            ai: AiMask::default(),
        }
    }
}
impl NodeExt {
    pub const HC: [&'static str; 6] = ["Farbton → Farbton", "Farbton → Sättigung", "Farbton → Luminanz", "Luminanz → Sättigung", "Sättigung → Sättigung", "Sättigung → Luminanz"];
    pub const ZONES: [&'static str; 6] = ["Schwarz", "Dunkel", "Schatten", "Licht", "Lichter", "Spitzen"];
}

/// colour space transform (index into color::GAMUTS / color::CURVES)
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Cst {
    pub enabled: bool,
    pub gamut_in: u8,
    pub curve_in: u8,
    pub gamut_out: u8,
    pub curve_out: u8,
    /// compress highlights into the output range
    pub tonemap: bool,
}

pub fn default_curve() -> Vec<[f32; 2]> {
    vec![[0.0, 0.0], [1.0, 1.0]]
}

impl GradeNode {
    pub fn new(label: &str) -> Self {
        GradeNode {
            label: label.into(),
            enabled: true,
            lift: Wheel::zero(),
            gamma: Wheel::zero(),
            gain: Wheel::one(),
            offset: Wheel::zero(),
            contrast: 1.0,
            pivot: 0.435,
            saturation: 1.0,
            hue: 0.0,
            temperature: 0.0,
            tint: 0.0,
            lum_mix: 1.0,
            shadows: 0.0,
            highlights: 0.0,
            midtone_detail: 0.0,
            color_boost: 0.0,
            curve_y: default_curve(),
            curve_r: default_curve(),
            curve_g: default_curve(),
            curve_b: default_curve(),
            lut: None,
            window: PowerWindow::default(),
            qualifier: Qualifier::default(),
            blur: 0.0,
            sharpen: 0.0,
            noise_reduction: 0.0,
            mixer: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mixer_enabled: false,
            key_output_gain: 1.0,
            x: NodeExt::default(),
        }
    }
    pub fn is_identity(&self) -> bool {
        let mut d = GradeNode::new(&self.label);
        d.x.mix = self.x.mix;
        d.enabled = self.enabled;
        *self == d || !self.enabled
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Grade {
    pub nodes: Vec<GradeNode>,
    pub bypass: bool,
}
impl Default for Grade {
    fn default() -> Self {
        Grade { nodes: vec![GradeNode::new("01")], bypass: false }
    }
}
/// blend two nodes (grade keyframes)
fn lerp_node(a: &GradeNode, b: &GradeNode, t: f32) -> GradeNode {
    let l = |x: f32, y: f32| x + (y - x) * t;
    let w = |x: &Wheel, y: &Wheel| Wheel { r: l(x.r, y.r), g: l(x.g, y.g), b: l(x.b, y.b), y: l(x.y, y.y) };
    let cv = |x: &Vec<[f32; 2]>, y: &Vec<[f32; 2]>| -> Vec<[f32; 2]> {
        if x.len() == y.len() {
            x.iter().zip(y).map(|(p, q)| [l(p[0], q[0]), l(p[1], q[1])]).collect()
        } else if t < 1.0 {
            x.clone()
        } else {
            y.clone()
        }
    };
    let mut o = if t < 1.0 { a.clone() } else { b.clone() };
    o.lift = w(&a.lift, &b.lift);
    o.gamma = w(&a.gamma, &b.gamma);
    o.gain = w(&a.gain, &b.gain);
    o.offset = w(&a.offset, &b.offset);
    macro_rules! f { ($($n:ident),*) => { $( o.$n = l(a.$n, b.$n); )* } }
    f!(contrast, pivot, saturation, hue, temperature, tint, lum_mix, shadows, highlights, midtone_detail, color_boost, blur, sharpen, noise_reduction, key_output_gain);
    o.curve_y = cv(&a.curve_y, &b.curve_y);
    o.curve_r = cv(&a.curve_r, &b.curve_r);
    o.curve_g = cv(&a.curve_g, &b.curve_g);
    o.curve_b = cv(&a.curve_b, &b.curve_b);
    for r in 0..3 {
        for c in 0..3 {
            o.mixer[r][c] = l(a.mixer[r][c], b.mixer[r][c]);
        }
        o.x.log[r] = w(&a.x.log[r], &b.x.log[r]);
    }
    for i in 0..6 {
        o.x.hc[i] = cv(&a.x.hc[i], &b.x.hc[i]);
        o.x.zones[i] = [l(a.x.zones[i][0], b.x.zones[i][0]), l(a.x.zones[i][1], b.x.zones[i][1])];
    }
    let (p, q) = (&a.window, &b.window);
    o.window.cx = l(p.cx, q.cx);
    o.window.cy = l(p.cy, q.cy);
    o.window.w = l(p.w, q.w);
    o.window.h = l(p.h, q.h);
    o.window.angle = l(p.angle, q.angle);
    o.window.softness = l(p.softness, q.softness);
    o.window.poly = cv(&p.poly, &q.poly);
    let (p, q) = (&a.qualifier, &b.qualifier);
    o.qualifier.hue_center = l(p.hue_center, q.hue_center);
    o.qualifier.hue_width = l(p.hue_width, q.hue_width);
    o.qualifier.sat_low = l(p.sat_low, q.sat_low);
    o.qualifier.sat_high = l(p.sat_high, q.sat_high);
    o.qualifier.lum_low = l(p.lum_low, q.lum_low);
    o.qualifier.lum_high = l(p.lum_high, q.lum_high);
    o.qualifier.softness = l(p.softness, q.softness);
    o
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GradeKey {
    /// frame relative to the clip start
    pub frame: i64,
    pub grade: Grade,
}

impl Grade {
    pub fn is_identity(&self) -> bool {
        self.bypass || self.nodes.iter().all(|n| n.is_identity())
    }
}

// ---------------------------------------------------------------- Compositing node graph (Effekte page)

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompNodeKind {
    MediaIn,
    MediaOut,
    Transform,
    Blur,
    ColorCorrect,
    Text,
    Background,
    Merge,
    Ellipse,
    Rectangle,
    Glow,
    Brightness,
    /// any effect of the effects library
    Effect,
    /// another item of the media pool
    Media,
    /// plane turned in space
    Plane3D,
    Noise,
    Particles,
    /// bodies, lights and a camera
    Scene3D,
}
impl CompNodeKind {
    pub const ADDABLE: [CompNodeKind; 16] = [
        CompNodeKind::Transform,
        CompNodeKind::Blur,
        CompNodeKind::ColorCorrect,
        CompNodeKind::Brightness,
        CompNodeKind::Glow,
        CompNodeKind::Text,
        CompNodeKind::Background,
        CompNodeKind::Merge,
        CompNodeKind::Ellipse,
        CompNodeKind::Rectangle,
        CompNodeKind::Effect,
        CompNodeKind::Media,
        CompNodeKind::Plane3D,
        CompNodeKind::Scene3D,
        CompNodeKind::Noise,
        CompNodeKind::Particles,
    ];
    pub fn name(self) -> &'static str {
        match self {
            CompNodeKind::MediaIn => "Medien-Eingang",
            CompNodeKind::MediaOut => "Medien-Ausgang",
            CompNodeKind::Transform => "Transformieren",
            CompNodeKind::Blur => "Weichzeichnen",
            CompNodeKind::ColorCorrect => "Farbkorrektur",
            CompNodeKind::Text => "Text",
            CompNodeKind::Background => "Hintergrund",
            CompNodeKind::Merge => "Zusammenführen",
            CompNodeKind::Ellipse => "Ellipsen-Maske",
            CompNodeKind::Rectangle => "Rechteck-Maske",
            CompNodeKind::Glow => "Leuchten",
            CompNodeKind::Brightness => "Helligkeit/Kontrast",
            CompNodeKind::Effect => "Effekt",
            CompNodeKind::Media => "Weiteres Medium",
            CompNodeKind::Plane3D => "Bild im Raum drehen",
            CompNodeKind::Noise => "Wolken (Rauschen)",
            CompNodeKind::Particles => "Partikel",
            CompNodeKind::Scene3D => "3D-Szene",
        }
    }
    pub fn short(self) -> &'static str {
        match self {
            CompNodeKind::MediaIn => "MIn",
            CompNodeKind::MediaOut => "MOut",
            CompNodeKind::Transform => "Xf",
            CompNodeKind::Blur => "Blur",
            CompNodeKind::ColorCorrect => "CC",
            CompNodeKind::Text => "Txt",
            CompNodeKind::Background => "BG",
            CompNodeKind::Merge => "Mrg",
            CompNodeKind::Ellipse => "Ell",
            CompNodeKind::Rectangle => "Rect",
            CompNodeKind::Glow => "Glow",
            CompNodeKind::Brightness => "BC",
            CompNodeKind::Effect => "FX",
            CompNodeKind::Media => "Med",
            CompNodeKind::Plane3D => "3D",
            CompNodeKind::Noise => "Wol",
            CompNodeKind::Particles => "Part",
            CompNodeKind::Scene3D => "Szene",
        }
    }
    /// number of image inputs (the last one of Merge is foreground, masks are optional third)
    pub fn inputs(self) -> usize {
        match self {
            CompNodeKind::MediaIn | CompNodeKind::Background | CompNodeKind::Ellipse | CompNodeKind::Rectangle => 0,
            CompNodeKind::Merge => 3,
            CompNodeKind::Text | CompNodeKind::Media | CompNodeKind::Noise | CompNodeKind::Particles => 0,
            _ => 2, // image + effect mask
        }
    }
    pub fn input_names(self) -> &'static [&'static str] {
        match self {
            CompNodeKind::Merge => &["Hintergrund", "Vordergrund", "Maske"],
            CompNodeKind::MediaOut => &["Bild", ""],
            CompNodeKind::Scene3D => &["Hintergrund", "Bild auf Körpern"],
            k if k.inputs() == 2 => &["Bild", "Maske"],
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CompNode {
    pub id: Id,
    pub kind: CompNodeKind,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub inputs: Vec<Option<Id>>,
    pub enabled: bool,
    // parameters (shared bag; each kind uses some)
    pub p_size: f32,
    pub p_x: f32,
    pub p_y: f32,
    pub p_angle: f32,
    pub p_amount: f32,
    pub p_soft: f32,
    pub p_color: [u8; 4],
    pub p_text: String,
    pub p_blend: f32,
    pub p_invert: bool,
    pub p_w: f32,
    pub p_h: f32,
    #[serde(default)]
    pub fx: Option<Fx>,
    #[serde(default)]
    pub media: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<Box<crate::scene3d::Scene>>,
    /// keyframes (parameter number, frame relative to the clip, value)
    #[serde(default)]
    pub keys: Vec<CompKey>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CompKey {
    pub param: u8,
    pub frame: i64,
    pub value: f32,
}

impl CompNode {
    pub fn new(id: Id, kind: CompNodeKind, x: f32, y: f32) -> Self {
        let mut n = CompNode {
            id,
            kind,
            name: format!("{}{}", kind.short(), id % 100),
            x,
            y,
            inputs: vec![None; kind.inputs()],
            enabled: true,
            p_size: 1.0,
            p_x: 0.0,
            p_y: 0.0,
            p_angle: 0.0,
            p_amount: 0.0,
            p_soft: 0.05,
            p_color: [255, 255, 255, 255],
            p_text: String::new(),
            p_blend: 1.0,
            p_invert: false,
            p_w: 0.5,
            p_h: 0.5,
            fx: None,
            media: None,
            scene: (kind == CompNodeKind::Scene3D).then(Default::default),
            keys: vec![],
        };
        match kind {
            CompNodeKind::Blur => n.p_amount = 5.0,
            CompNodeKind::Glow => n.p_amount = 0.5,
            CompNodeKind::Text => {
                n.p_text = "Text".into();
                n.p_size = 0.1;
            }
            CompNodeKind::Background => n.p_color = [20, 20, 60, 255],
            CompNodeKind::ColorCorrect => {
                n.p_amount = 1.0; // saturation
                n.p_size = 1.0; // gain
            }
            CompNodeKind::Brightness => {
                n.p_amount = 0.0;
                n.p_size = 1.0;
            }
            CompNodeKind::Effect => n.fx = Some(Fx::new(FxKind::GaussianBlur)),
            CompNodeKind::Noise => {
                n.p_size = 4.0;
                n.p_amount = 0.5;
            }
            CompNodeKind::Particles => {
                n.p_size = 0.012;
                n.p_amount = 120.0;
                n.p_angle = 90.0;
                n.p_blend = 0.4;
                n.p_y = -0.4;
            }
            CompNodeKind::MediaIn => n.name = "MediaIn1".into(),
            CompNodeKind::MediaOut => n.name = "MediaOut1".into(),
            _ => {}
        }
        n
    }
}

impl CompNode {
    /// number, value access for the animatable parameters
    pub fn pv(&mut self, i: u8) -> &mut f32 {
        match i {
            0 => &mut self.p_size,
            1 => &mut self.p_x,
            2 => &mut self.p_y,
            3 => &mut self.p_angle,
            4 => &mut self.p_amount,
            5 => &mut self.p_soft,
            6 => &mut self.p_blend,
            7 => &mut self.p_w,
            _ => &mut self.p_h,
        }
    }
    /// copy of the node with its keyframes applied
    pub fn at(&self, rel: f64) -> CompNode {
        let mut n = self.clone();
        for p in 0..9u8 {
            let mut ks: Vec<&CompKey> = self.keys.iter().filter(|k| k.param == p).collect();
            if ks.is_empty() {
                continue;
            }
            ks.sort_by_key(|k| k.frame);
            let v = if rel <= ks[0].frame as f64 {
                ks[0].value
            } else if let Some(w) = ks.windows(2).find(|w| rel < w[1].frame as f64) {
                let t = ((rel - w[0].frame as f64) / (w[1].frame - w[0].frame).max(1) as f64) as f32;
                let t = t * t * (3.0 - 2.0 * t);
                w[0].value + (w[1].value - w[0].value) * t
            } else {
                ks[ks.len() - 1].value
            };
            *n.pv(p) = v;
        }
        n
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CompGraph {
    pub nodes: Vec<CompNode>,
    pub next_id: Id,
}

impl Default for CompGraph {
    fn default() -> Self {
        let mut i = CompNode::new(1, CompNodeKind::MediaIn, 60.0, 120.0);
        i.name = "MediaIn1".into();
        let mut o = CompNode::new(2, CompNodeKind::MediaOut, 360.0, 120.0);
        o.inputs[0] = Some(1);
        o.name = "MediaOut1".into();
        CompGraph { nodes: vec![i, o], next_id: 3 }
    }
}
impl CompGraph {
    pub fn is_trivial(&self) -> bool {
        self.nodes.len() == 2
            && self.nodes.iter().any(|n| n.kind == CompNodeKind::MediaOut && n.inputs.first() == Some(&Some(1)))
    }
    pub fn node(&self, id: Id) -> Option<&CompNode> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

// ---------------------------------------------------------------- Clips

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Clip {
    pub id: Id,
    pub media: Id,
    pub name: String,
    /// timeline start frame
    pub start: i64,
    /// duration in timeline frames
    pub duration: i64,
    /// source in point in seconds
    pub source_in: f64,
    pub speed: f64,
    pub reverse: bool,
    pub freeze: bool,
    pub enabled: bool,
    pub color: ClipColor,
    pub link: Option<Id>,
    pub transform: Transform,
    pub grade: Grade,
    pub fx: Vec<Fx>,
    pub comp: CompGraph,
    pub transition_in: Option<Transition>,
    pub transition_out: Option<Transition>,
    pub volume_db: f32,
    pub pan: f32,
    pub fade_in: i64,
    pub fade_out: i64,
    pub title: Option<TitleSettings>,
    pub generator: Option<GeneratorSettings>,
    pub markers: Vec<Marker>,
    pub flagged: bool,
    #[serde(default)]
    pub audio_channel: u32,
    /// animation keyframes (frames relative to the clip start)
    #[serde(default)]
    pub keys: Vec<Keyframe>,
    /// multicam: which angle (track of the multicam timeline) is shown
    #[serde(default)]
    pub angle: usize,
    #[serde(default)]
    pub ext: ClipExt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyParam {
    ZoomX,
    ZoomY,
    PosX,
    PosY,
    Rotation,
    Opacity,
    CropLeft,
    CropRight,
    CropTop,
    CropBottom,
    Volume,
    /// playback speed (speed ramps)
    Speed,
    /// strength of effect number n
    Fx(u8),
}
impl KeyParam {
    pub const ALL: [KeyParam; 11] = [
        KeyParam::ZoomX,
        KeyParam::ZoomY,
        KeyParam::PosX,
        KeyParam::PosY,
        KeyParam::Rotation,
        KeyParam::Opacity,
        KeyParam::CropLeft,
        KeyParam::CropRight,
        KeyParam::CropTop,
        KeyParam::CropBottom,
        KeyParam::Volume,
    ];
    pub fn name(self) -> &'static str {
        match self {
            KeyParam::ZoomX => "Zoom X",
            KeyParam::ZoomY => "Zoom Y",
            KeyParam::PosX => "Position X",
            KeyParam::PosY => "Position Y",
            KeyParam::Rotation => "Drehwinkel",
            KeyParam::Opacity => "Deckkraft",
            KeyParam::CropLeft => "Beschneiden links",
            KeyParam::CropRight => "Beschneiden rechts",
            KeyParam::CropTop => "Beschneiden oben",
            KeyParam::CropBottom => "Beschneiden unten",
            KeyParam::Volume => "Lautstärke",
            KeyParam::Speed => "Tempo",
            KeyParam::Fx(_) => "Effektstärke",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Keyframe {
    pub param: KeyParam,
    /// frame relative to clip start
    pub frame: i64,
    pub value: f32,
    /// smooth (ease in/out) instead of linear
    pub ease: bool,
    /// static keyframe: value holds until the next keyframe
    #[serde(default)]
    pub hold: bool,
}

impl Clip {
    pub fn base_value(&self, p: KeyParam) -> f32 {
        let t = &self.transform;
        match p {
            KeyParam::ZoomX => t.zoom_x,
            KeyParam::ZoomY => t.zoom_y,
            KeyParam::PosX => t.pos_x,
            KeyParam::PosY => t.pos_y,
            KeyParam::Rotation => t.rotation,
            KeyParam::Opacity => t.opacity,
            KeyParam::CropLeft => t.crop_left,
            KeyParam::CropRight => t.crop_right,
            KeyParam::CropTop => t.crop_top,
            KeyParam::CropBottom => t.crop_bottom,
            KeyParam::Volume => self.volume_db,
            KeyParam::Speed => self.speed as f32,
            KeyParam::Fx(i) => self.fx.get(i as usize).map(|f| f.amount).unwrap_or(0.0),
        }
    }
    pub fn set_base_value(&mut self, p: KeyParam, v: f32) {
        let t = &mut self.transform;
        match p {
            KeyParam::ZoomX => t.zoom_x = v,
            KeyParam::ZoomY => t.zoom_y = v,
            KeyParam::PosX => t.pos_x = v,
            KeyParam::PosY => t.pos_y = v,
            KeyParam::Rotation => t.rotation = v,
            KeyParam::Opacity => t.opacity = v,
            KeyParam::CropLeft => t.crop_left = v,
            KeyParam::CropRight => t.crop_right = v,
            KeyParam::CropTop => t.crop_top = v,
            KeyParam::CropBottom => t.crop_bottom = v,
            KeyParam::Volume => self.volume_db = v,
            KeyParam::Speed => self.speed = v.max(0.0) as f64,
            KeyParam::Fx(i) => {
                if let Some(f) = self.fx.get_mut(i as usize) {
                    f.amount = v;
                }
            }
        }
    }
    pub fn is_animated(&self, p: KeyParam) -> bool {
        self.keys.iter().any(|k| k.param == p)
    }
    /// keyframes of one parameter, sorted by frame
    pub fn keys_of(&self, p: KeyParam) -> Vec<&Keyframe> {
        let mut v: Vec<&Keyframe> = self.keys.iter().filter(|k| k.param == p).collect();
        v.sort_by_key(|k| k.frame);
        v
    }
    /// value of a parameter at a relative frame (keyframes interpolated)
    pub fn value_rel(&self, p: KeyParam, rel: f64) -> f32 {
        let ks = self.keys_of(p);
        if ks.is_empty() {
            return self.base_value(p);
        }
        if rel <= ks[0].frame as f64 {
            return ks[0].value;
        }
        for w in ks.windows(2) {
            let (a, b) = (w[0], w[1]);
            if rel <= b.frame as f64 {
                if a.hold && rel < b.frame as f64 {
                    return a.value;
                }
                let span = (b.frame - a.frame).max(1) as f64;
                let mut t = ((rel - a.frame as f64) / span).clamp(0.0, 1.0) as f32;
                if a.ease || b.ease {
                    t = t * t * (3.0 - 2.0 * t);
                }
                return a.value + (b.value - a.value) * t;
            }
        }
        ks[ks.len() - 1].value
    }
    pub fn value_at(&self, p: KeyParam, frame: i64) -> f32 {
        self.value_rel(p, (frame - self.start) as f64)
    }
    /// transform at an absolute timeline frame, keyframes applied
    pub fn transform_at(&self, frame: i64) -> Transform {
        let mut t = self.transform.clone();
        if self.keys.is_empty() {
            return t;
        }
        t.zoom_x = self.value_at(KeyParam::ZoomX, frame);
        t.zoom_y = self.value_at(KeyParam::ZoomY, frame);
        t.pos_x = self.value_at(KeyParam::PosX, frame);
        t.pos_y = self.value_at(KeyParam::PosY, frame);
        t.rotation = self.value_at(KeyParam::Rotation, frame);
        t.opacity = self.value_at(KeyParam::Opacity, frame);
        t.crop_left = self.value_at(KeyParam::CropLeft, frame);
        t.crop_right = self.value_at(KeyParam::CropRight, frame);
        t.crop_top = self.value_at(KeyParam::CropTop, frame);
        t.crop_bottom = self.value_at(KeyParam::CropBottom, frame);
        t
    }
    pub fn key_at(&self, p: KeyParam, rel: i64) -> Option<usize> {
        self.keys.iter().position(|k| k.param == p && k.frame == rel)
    }
    /// set (or add) a keyframe at a relative frame
    pub fn set_key(&mut self, p: KeyParam, rel: i64, value: f32) {
        match self.key_at(p, rel) {
            Some(i) => self.keys[i].value = value,
            None => self.keys.push(Keyframe { param: p, frame: rel, value, ease: false, hold: false }),
        }
    }
    /// Change a parameter as the user would in the inspector: when the parameter is
    /// animated, the keyframe at the playhead is set (or added); otherwise the static value.
    pub fn edit_value(&mut self, p: KeyParam, playhead: i64, value: f32) {
        if self.is_animated(p) {
            let rel = (playhead - self.start).clamp(0, self.duration - 1);
            self.set_key(p, rel, value);
        } else {
            self.set_base_value(p, value);
        }
    }
    /// shift keyframes after a head trim of `d` frames (positive = clip got shorter at the head)
    pub fn shift_keys(&mut self, d: i64) {
        for k in self.keys.iter_mut() {
            k.frame -= d;
        }
        for k in self.ext.grade_keys.iter_mut() {
            k.frame -= d;
        }
        for k in self.comp.nodes.iter_mut().flat_map(|n| n.keys.iter_mut()) {
            k.frame -= d;
        }
    }
    /// replace the whole grade (also removes grade keyframes)
    pub fn set_grade(&mut self, g: Grade) {
        self.grade = g;
        self.ext.grade_keys.clear();
    }
    /// grade at an absolute frame, keyframes applied
    pub fn grade_at(&self, frame: i64) -> Grade {
        let ks = &self.ext.grade_keys;
        if ks.is_empty() {
            return self.grade.clone();
        }
        let rel = frame - self.start;
        let mut v: Vec<&GradeKey> = ks.iter().collect();
        v.sort_by_key(|k| k.frame);
        let (a, b, t) = if rel <= v[0].frame {
            (v[0], v[0], 0.0)
        } else if let Some(w) = v.windows(2).find(|w| rel < w[1].frame) {
            (w[0], w[1], (rel - w[0].frame) as f32 / (w[1].frame - w[0].frame).max(1) as f32)
        } else {
            (v[v.len() - 1], v[v.len() - 1], 0.0)
        };
        let mut g = self.grade.clone();
        for (i, n) in g.nodes.iter_mut().enumerate() {
            if let (Some(p), Some(q)) = (a.grade.nodes.get(i), b.grade.nodes.get(i)) {
                let on = n.enabled;
                *n = lerp_node(p, q, t);
                n.enabled = on;
            }
        }
        g
    }
    /// source seconds that pass between the clip start and `rel` timeline frames
    pub fn src_offset(&self, rel: f64, fps: f64) -> f64 {
        if !self.is_animated(KeyParam::Speed) {
            return rel / fps * self.speed;
        }
        let ks = self.keys_of(KeyParam::Speed);
        // integral of the speed curve from the first keyframe to x
        let int = |x: f64| -> f64 {
            let (f0, v0) = (ks[0].frame as f64, ks[0].value as f64);
            if x <= f0 {
                return (x - f0) * v0;
            }
            let mut acc = 0.0;
            for w in ks.windows(2) {
                let (a, b) = (w[0].frame as f64, w[1].frame as f64);
                let (va, vb) = (w[0].value as f64, w[1].value as f64);
                let span = (b - a).max(1e-9);
                let t = ((x - a) / span).clamp(0.0, 1.0);
                acc += if w[0].hold {
                    va * t * span
                } else if w[0].ease || w[1].ease {
                    (va * t + (vb - va) * (t * t * t - t * t * t * t / 2.0)) * span
                } else {
                    (va * t + (vb - va) * t * t / 2.0) * span
                };
                if x <= b {
                    return acc;
                }
            }
            let l = ks[ks.len() - 1];
            acc + (x - l.frame as f64) * l.value as f64
        };
        (int(rel) - int(0.0)) / fps
    }
    pub fn end(&self) -> i64 {
        self.start + self.duration
    }
    /// map a timeline frame (within the clip) to source seconds
    pub fn source_time(&self, frame: i64, fps: f64) -> f64 {
        if self.freeze {
            return self.source_in;
        }
        let rel = self.src_offset((frame - self.start) as f64, fps);
        if self.reverse {
            let len = self.source_len(fps);
            self.source_in + (len - rel - 1.0 / fps).max(0.0)
        } else {
            self.source_in + rel
        }
    }
    pub fn source_len(&self, fps: f64) -> f64 {
        self.src_offset(self.duration as f64, fps)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Timeline {
    pub id: Id,
    pub name: String,
    pub video: Vec<Track>,
    pub audio: Vec<Track>,
    pub markers: Vec<Marker>,
    pub mark_in: Option<i64>,
    pub mark_out: Option<i64>,
    pub playhead: i64,
    pub start_tc: i64,
    pub master_db: f32,
    pub bin: Id,
    pub created: String,
    #[serde(default)]
    pub subtitles: Vec<Subtitle>,
    #[serde(default)]
    pub sub_style: SubStyle,
    #[serde(default)]
    pub ext: TimelineExt,
    /// output blanking: aspect ratio of the visible picture (0 = off)
    #[serde(default)]
    pub blanking: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Subtitle {
    pub id: Id,
    /// timeline frames [start, end)
    pub start: i64,
    pub end: i64,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubStyle {
    pub show: bool,
    /// text height as fraction of the frame height
    pub size: f32,
    pub color: [u8; 4],
    pub background: bool,
    pub bg_color: [u8; 4],
    /// vertical centre of the text block (0 = top, 1 = bottom)
    pub pos_y: f32,
    pub bold: bool,
}
impl Default for SubStyle {
    fn default() -> Self {
        SubStyle { show: true, size: 0.045, color: [255, 255, 255, 255], background: true, bg_color: [0, 0, 0, 150], pos_y: 0.88, bold: false }
    }
}

/// SubRip time "hh:mm:ss,mmm"
pub fn srt_time(secs: f64) -> String {
    let ms = (secs.max(0.0) * 1000.0).round() as i64;
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, (ms / 60_000) % 60, (ms / 1000) % 60, ms % 1000)
}

pub fn parse_srt_time(s: &str) -> Option<f64> {
    let s = s.trim().replace('.', ",");
    let (hms, ms) = s.split_once(',').unwrap_or((&s, "0"));
    let parts: Vec<&str> = hms.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: f64 = parts[0].trim().parse().ok()?;
    let m: f64 = parts[1].trim().parse().ok()?;
    let sec: f64 = parts[2].trim().parse().ok()?;
    let ms: f64 = ms.trim().parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + sec + ms / 1000.0)
}

/// subtitles → SRT text; `from` is the first frame of the exported range
pub fn subtitles_to_srt(subs: &[Subtitle], fps: f64, from: i64, to: i64) -> String {
    let mut v: Vec<&Subtitle> = subs.iter().filter(|s| s.end > from && s.start < to).collect();
    v.sort_by_key(|s| s.start);
    let mut out = String::new();
    for (i, s) in v.iter().enumerate() {
        let a = (s.start.max(from) - from) as f64 / fps;
        let b = (s.end.min(to) - from) as f64 / fps;
        out += &format!("{}\r\n{} --> {}\r\n{}\r\n\r\n", i + 1, srt_time(a), srt_time(b), s.text.trim());
    }
    out
}

/// parse SRT text into (start secs, end secs, text)
pub fn parse_srt(text: &str) -> Vec<(f64, f64, String)> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut out = vec![];
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().filter(|l| !l.trim().is_empty() || true).collect();
        let Some(ti) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let (a, b) = lines[ti].split_once("-->").unwrap();
        let (Some(a), Some(b)) = (parse_srt_time(a), parse_srt_time(b.split_whitespace().next().unwrap_or(""))) else { continue };
        let body: Vec<&str> = lines[ti + 1..].iter().map(|l| l.trim_end()).filter(|l| !l.is_empty()).collect();
        // strip simple tags like <i>
        let mut t = body.join("\n");
        while let (Some(i), Some(j)) = (t.find('<'), t.find('>')) {
            if j > i {
                t.replace_range(i..=j, "");
            } else {
                break;
            }
        }
        out.push((a, b, t));
    }
    out
}

impl Timeline {
    pub fn end(&self) -> i64 {
        self.video
            .iter()
            .chain(self.audio.iter())
            .flat_map(|t| t.clips.iter().map(|c| c.end()))
            .max()
            .unwrap_or(0)
    }
    pub fn track(&self, kind: TrackKind, idx: usize) -> Option<&Track> {
        match kind {
            TrackKind::Video => self.video.get(idx),
            TrackKind::Audio => self.audio.get(idx),
        }
    }
    pub fn tracks_mut(&mut self, kind: TrackKind) -> &mut Vec<Track> {
        match kind {
            TrackKind::Video => &mut self.video,
            TrackKind::Audio => &mut self.audio,
        }
    }
    pub fn tracks(&self, kind: TrackKind) -> &Vec<Track> {
        match kind {
            TrackKind::Video => &self.video,
            TrackKind::Audio => &self.audio,
        }
    }
    pub fn find_clip(&self, id: Id) -> Option<(TrackKind, usize, usize)> {
        for (ti, t) in self.video.iter().enumerate() {
            if let Some(ci) = t.clips.iter().position(|c| c.id == id) {
                return Some((TrackKind::Video, ti, ci));
            }
        }
        for (ti, t) in self.audio.iter().enumerate() {
            if let Some(ci) = t.clips.iter().position(|c| c.id == id) {
                return Some((TrackKind::Audio, ti, ci));
            }
        }
        None
    }
    pub fn clip(&self, id: Id) -> Option<&Clip> {
        let (k, t, c) = self.find_clip(id)?;
        Some(&self.tracks(k)[t].clips[c])
    }
    pub fn clip_mut(&mut self, id: Id) -> Option<&mut Clip> {
        let (k, t, c) = self.find_clip(id)?;
        Some(&mut self.tracks_mut(k)[t].clips[c])
    }
    pub fn all_clips(&self) -> impl Iterator<Item = &Clip> {
        self.video.iter().chain(self.audio.iter()).flat_map(|t| t.clips.iter())
    }
    /// topmost enabled video clip at frame
    pub fn top_video_clip_at(&self, frame: i64) -> Option<&Clip> {
        for t in self.video.iter().rev() {
            if !t.enabled {
                continue;
            }
            if let Some(c) = t.clips.iter().find(|c| c.enabled && frame >= c.start && frame < c.end()) {
                return Some(c);
            }
        }
        None
    }
    pub fn sort_clips(&mut self) {
        for t in self.video.iter_mut().chain(self.audio.iter_mut()) {
            t.clips.sort_by_key(|c| c.start);
        }
    }
    /// all video clips in timeline order (for the color page strip)
    pub fn video_clips_ordered(&self) -> Vec<&Clip> {
        let mut v: Vec<&Clip> = self.video.iter().flat_map(|t| t.clips.iter()).collect();
        v.sort_by_key(|c| (c.start, c.id));
        v
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Still {
    pub id: Id,
    pub name: String,
    pub grade: Grade,
    pub thumb_rgb: Vec<u8>,
    pub tw: u32,
    pub th: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderFormat {
    Mp4H264,
    Mp4H265,
    MovProRes,
    MovDnxhr,
    MkvH264,
    PngSequence,
    TiffSequence,
    WavAudio,
    Mp3Audio,
    Gif,
    MovProRes422,
    MovProResLt,
    MovProResProxy,
    MovProRes4444,
    MovDnxhrHqx,
    Mp4H265Ten,
    MkvAv1,
    WebmVp9,
    FlacAudio,
    AacAudio,
}
impl RenderFormat {
    /// formats with enough steps for HDR
    pub fn can_hdr(self) -> bool {
        use RenderFormat::*;
        matches!(self, Mp4H265Ten | MkvAv1 | MovProRes | MovProRes422 | MovProResLt | MovProResProxy | MovProRes4444 | MovDnxhrHqx)
    }
    pub const ALL: [RenderFormat; 20] = [
        RenderFormat::Mp4H264,
        RenderFormat::Mp4H265,
        RenderFormat::MovProRes,
        RenderFormat::MovDnxhr,
        RenderFormat::MkvH264,
        RenderFormat::PngSequence,
        RenderFormat::TiffSequence,
        RenderFormat::WavAudio,
        RenderFormat::Mp3Audio,
        RenderFormat::Gif,
        RenderFormat::MovProRes422,
        RenderFormat::MovProResLt,
        RenderFormat::MovProResProxy,
        RenderFormat::MovProRes4444,
        RenderFormat::MovDnxhrHqx,
        RenderFormat::Mp4H265Ten,
        RenderFormat::MkvAv1,
        RenderFormat::WebmVp9,
        RenderFormat::FlacAudio,
        RenderFormat::AacAudio,
    ];
    pub fn name(self) -> &'static str {
        match self {
            RenderFormat::Mp4H264 => "MP4 – H.264",
            RenderFormat::Mp4H265 => "MP4 – H.265",
            RenderFormat::MovProRes => "QuickTime – ProRes 422 HQ",
            RenderFormat::MovDnxhr => "QuickTime – DNxHR HQ",
            RenderFormat::MkvH264 => "Matroska – H.264",
            RenderFormat::PngSequence => "PNG-Einzelbilder",
            RenderFormat::TiffSequence => "TIFF-Einzelbilder",
            RenderFormat::WavAudio => "Nur Audio – WAV",
            RenderFormat::Mp3Audio => "Nur Audio – MP3",
            RenderFormat::Gif => "Animiertes GIF",
            RenderFormat::MovProRes422 => "QuickTime – ProRes 422",
            RenderFormat::MovProResLt => "QuickTime – ProRes 422 LT",
            RenderFormat::MovProResProxy => "QuickTime – ProRes 422 Proxy",
            RenderFormat::MovProRes4444 => "QuickTime – ProRes 4444 (mit Transparenz)",
            RenderFormat::MovDnxhrHqx => "QuickTime – DNxHR HQX (10 Bit)",
            RenderFormat::Mp4H265Ten => "MP4 – H.265 (10 Bit)",
            RenderFormat::MkvAv1 => "Matroska – AV1 (10 Bit)",
            RenderFormat::WebmVp9 => "WebM – VP9",
            RenderFormat::FlacAudio => "Nur Audio – FLAC",
            RenderFormat::AacAudio => "Nur Audio – AAC",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            RenderFormat::Mp4H264 | RenderFormat::Mp4H265 => "mp4",
            RenderFormat::MovProRes | RenderFormat::MovDnxhr => "mov",
            RenderFormat::MkvH264 => "mkv",
            RenderFormat::PngSequence => "png",
            RenderFormat::TiffSequence => "tif",
            RenderFormat::WavAudio => "wav",
            RenderFormat::Mp3Audio => "mp3",
            RenderFormat::Gif => "gif",
            RenderFormat::MovProRes422 => "mov",
            RenderFormat::MovProResLt => "mov",
            RenderFormat::MovProResProxy => "mov",
            RenderFormat::MovProRes4444 => "mov",
            RenderFormat::MovDnxhrHqx => "mov",
            RenderFormat::Mp4H265Ten => "mp4",
            RenderFormat::MkvAv1 => "mkv",
            RenderFormat::WebmVp9 => "webm",
            RenderFormat::FlacAudio => "flac",
            RenderFormat::AacAudio => "m4a",
        }
    }
    pub fn has_video(self) -> bool {
        !matches!(self, RenderFormat::WavAudio | RenderFormat::Mp3Audio | RenderFormat::FlacAudio | RenderFormat::AacAudio)
    }
    pub fn has_audio(self) -> bool {
        !matches!(self, RenderFormat::PngSequence | RenderFormat::TiffSequence | RenderFormat::Gif)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RenderSettings {
    pub preset: String,
    pub file_name: String,
    pub location: String,
    pub format: RenderFormat,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub quality: u8,
    pub bitrate_kbps: u32,
    pub use_bitrate: bool,
    pub export_video: bool,
    pub export_audio: bool,
    pub audio_bitrate: u32,
    pub range_in_out: bool,
    pub add_to_queue_on_render: bool,
    pub open_folder_after: bool,
    #[serde(default)]
    pub burn_subtitles: bool,
    #[serde(default)]
    pub export_srt: bool,
    #[serde(default)]
    pub burn_timecode: bool,
    #[serde(default)]
    pub burn_clipname: bool,
    /// integrated loudness target in LUFS (0 = off)
    #[serde(default)]
    pub loudness_target: f32,
    /// one file per clip of the lowest video track
    #[serde(default)]
    pub individual_clips: bool,
    /// explicit frame range (used for "individual clips" jobs)
    #[serde(default)]
    pub range: Option<(i64, i64)>,
    /// use the graphics card's encoder (NVENC) for H.264 / H.265 / AV1
    #[serde(default)]
    pub hardware: bool,
    /// write timeline markers as chapters
    #[serde(default)]
    pub chapters: bool,
}

impl Default for RenderSettings {
    fn default() -> Self {
        RenderSettings {
            preset: "Benutzerdefiniert".into(),
            file_name: "Timeline 1".into(),
            location: dirs_videos(),
            format: RenderFormat::Mp4H264,
            width: 1920,
            height: 1080,
            fps: 25.0,
            quality: 80,
            bitrate_kbps: 20000,
            use_bitrate: false,
            export_video: true,
            export_audio: true,
            audio_bitrate: 320,
            range_in_out: false,
            add_to_queue_on_render: true,
            open_folder_after: false,
            burn_subtitles: false,
            export_srt: false,
            burn_timecode: false,
            burn_clipname: false,
            loudness_target: 0.0,
            individual_clips: false,
            range: None,
            hardware: false,
            chapters: false,
        }
    }
}

pub fn dirs_videos() -> String {
    if let Ok(h) = std::env::var("USERPROFILE") {
        let p = std::path::Path::new(&h).join("Videos");
        return p.to_string_lossy().to_string();
    }
    if let Ok(h) = std::env::var("HOME") {
        return h;
    }
    ".".into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobStatus {
    Queued,
    Rendering,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RenderJob {
    pub id: Id,
    pub timeline: Id,
    pub settings: RenderSettings,
    pub status: JobStatus,
    pub progress: f32,
    pub message: String,
    pub output: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectSettings {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub playback_fps: f64,
    pub color_science: String,
    pub timeline_colorspace: String,
    pub output_colorspace: String,
    pub audio_sample_rate: u32,
    pub audio_bit_depth: u32,
    pub cache_mode: String,
    pub proxy_res: String,
    pub default_still_secs: f64,
    pub default_transition_frames: i64,
    pub start_timecode: String,
    pub mismatch: String,
    /// brightest point of an HDR timeline in nits
    #[serde(default = "thousand")]
    pub hdr_nits: u32,
}
fn thousand() -> u32 {
    1000
}
pub const TL_SPACES: [&str; 3] = ["Rec.709 Gamma 2.4", "HDR: Rec.2020 PQ (HDR10)", "HDR: Rec.2020 HLG"];
impl ProjectSettings {
    /// 0 = ordinary, 1 = PQ, 2 = HLG
    pub fn hdr(&self) -> u8 {
        TL_SPACES.iter().position(|s| *s == self.timeline_colorspace).unwrap_or(0) as u8
    }
}

impl Default for ProjectSettings {
    fn default() -> Self {
        ProjectSettings {
            width: 1920,
            height: 1080,
            fps: 25.0,
            playback_fps: 25.0,
            color_science: "YRGB".into(),
            timeline_colorspace: "Rec.709 Gamma 2.4".into(),
            output_colorspace: "Wie Timeline".into(),
            audio_sample_rate: 48000,
            audio_bit_depth: 24,
            cache_mode: "Smart".into(),
            proxy_res: "Halb".into(),
            default_still_secs: 5.0,
            default_transition_frames: 25,
            start_timecode: "01:00:00:00".into(),
            hdr_nits: 1000,
            mismatch: "Bildfüllend, an Ränder einpassen".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub settings: ProjectSettings,
    pub media: Vec<MediaItem>,
    pub bins: Vec<Bin>,
    pub timelines: Vec<Timeline>,
    pub current_timeline: Id,
    pub stills: Vec<Still>,
    pub render: RenderSettings,
    pub jobs: Vec<RenderJob>,
    pub next_id: Id,
    pub notes: String,
    pub modified: String,
    #[serde(default)]
    pub ext: ProjectExt,
}

impl Project {
    pub fn new(name: &str) -> Self {
        let mut p = Project {
            name: name.into(),
            settings: ProjectSettings::default(),
            media: vec![],
            bins: vec![Bin { id: 1, name: "Master".into(), parent: None, smart: false }],
            timelines: vec![],
            current_timeline: 0,
            stills: vec![],
            render: RenderSettings::default(),
            jobs: vec![],
            next_id: 10,
            notes: String::new(),
            modified: now_string(),
            ext: ProjectExt::default(),
        };
        let id = p.new_timeline("Timeline 1");
        p.current_timeline = id;
        p
    }
    pub fn id(&mut self) -> Id {
        self.next_id += 1;
        self.next_id
    }
    pub fn new_timeline(&mut self, name: &str) -> Id {
        let id = self.id();
        let vt = self.id();
        let at = self.id();
        let at2 = self.id();
        let start_tc = parse_tc(&self.settings.start_timecode, self.settings.fps).unwrap_or(0);
        self.timelines.push(Timeline {
            id,
            name: name.into(),
            video: vec![Track::new(vt, TrackKind::Video, 0)],
            audio: vec![Track::new(at, TrackKind::Audio, 0), Track::new(at2, TrackKind::Audio, 1)],
            markers: vec![],
            mark_in: None,
            mark_out: None,
            playhead: 0,
            start_tc,
            master_db: 0.0,
            bin: 1,
            created: now_string(),
            subtitles: vec![],
            blanking: 0.0,
            sub_style: SubStyle::default(),
            ext: TimelineExt::default(),
        });
        id
    }
    pub fn timeline(&self) -> Option<&Timeline> {
        self.timelines.iter().find(|t| t.id == self.current_timeline)
    }
    pub fn timeline_mut(&mut self) -> Option<&mut Timeline> {
        let id = self.current_timeline;
        self.timelines.iter_mut().find(|t| t.id == id)
    }
    pub fn media(&self, id: Id) -> Option<&MediaItem> {
        self.media.iter().find(|m| m.id == id)
    }
    pub fn media_mut(&mut self, id: Id) -> Option<&mut MediaItem> {
        self.media.iter_mut().find(|m| m.id == id)
    }
    pub fn fps(&self) -> f64 {
        self.settings.fps
    }
}

pub fn now_string() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let secs = secs + local_offset_secs(secs);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{:02}.{:02}.{} {:02}:{:02}", d, m, y, rem / 3600, (rem % 3600) / 60)
}

/// Central European time: UTC+1, summer time UTC+2 from the last Sunday of March
/// to the last Sunday of October (01:00 UTC each).
fn local_offset_secs(utc: i64) -> i64 {
    let (y, _, _) = civil_from_days(utc.div_euclid(86400));
    let last_sunday = |month: u32| -> i64 {
        // days of the last day of the month
        let last = days_from_civil(y, month, 31);
        // 1970-01-01 was a Thursday (weekday 4, Sunday = 0)
        let wd = (last + 4).rem_euclid(7);
        (last - wd) * 86400 + 3600
    };
    if utc >= last_sunday(3) && utc < last_sunday(10) {
        7200
    } else {
        3600
    }
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn fmt_tc(frame: i64, fps: f64) -> String {
    let fpsi = fps.round().max(1.0) as i64;
    let neg = frame < 0;
    let f = frame.abs();
    let ff = f % fpsi;
    let s = f / fpsi;
    format!(
        "{}{:02}:{:02}:{:02}:{:02}",
        if neg { "-" } else { "" },
        s / 3600,
        (s / 60) % 60,
        s % 60,
        ff
    )
}

pub fn parse_tc(s: &str, fps: f64) -> Option<i64> {
    let fpsi = fps.round().max(1.0) as i64;
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split(|c| c == ':' || c == ';' || c == '.').collect();
    let nums: Option<Vec<i64>> = parts.iter().map(|p| p.trim().parse::<i64>().ok()).collect();
    let nums = nums?;
    let mut v = [0i64; 4];
    let n = nums.len().min(4);
    for i in 0..n {
        v[4 - n + i] = nums[nums.len() - n + i];
    }
    Some(((v[0] * 60 + v[1]) * 60 + v[2]) * fpsi + v[3])
}

pub fn fmt_secs(s: f64) -> String {
    let t = s.max(0.0);
    let h = (t / 3600.0) as i64;
    let m = ((t / 60.0) as i64) % 60;
    let sec = t % 60.0;
    if h > 0 {
        format!("{}:{:02}:{:04.1}", h, m, sec)
    } else {
        format!("{:02}:{:04.1}", m, sec)
    }
}


// ---------------------------------------------------------------- extensions (all optional in saved projects)

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PhotoAdjust {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub tint: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub vignette: f32,
    pub sharpen: f32,
    /// quarter turns clockwise
    pub rotate: u8,
    pub flip_h: bool,
    pub bw: bool,
    /// crop in fractions (left, top, right, bottom)
    pub crop: [f32; 4],
    pub rating: u8,
}
impl PhotoAdjust {
    pub fn is_identity(&self) -> bool {
        *self == PhotoAdjust::default()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaExt {
    pub flags: Vec<ClipColor>,
    pub people: Vec<String>,
    pub photo: PhotoAdjust,
    /// photo album the still belongs to (Foto page)
    pub album: String,
    pub subclip_of: Option<Id>,
    /// input colour space: index into color::INPUTS (0 = as is)
    pub input_cs: u8,
    /// 0 = from the file, 1 = BT.601, 2 = BT.709, 3 = BT.2020
    pub matrix: u8,
    pub full_range: bool,
    /// sensor data (DNG): how it is developed
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<RawDev>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RawDev {
    /// stops
    pub exposure: f32,
    /// colour temperature of the light, 0 = as the camera was set
    pub kelvin: f32,
    /// -100 (magenta light) to 100 (green light)
    pub tint: f32,
    /// rebuild bright parts in which one colour is already full
    pub recover: bool,
    /// leave the wide log picture for grading by hand
    pub log: bool,
}
impl Default for RawDev {
    fn default() -> Self {
        RawDev { exposure: 0.0, kelvin: 0.0, tint: 0.0, recover: true, log: false }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ClipExt {
    pub flags: Vec<ClipColor>,
    /// alternative takes (media ids) for the take selector
    pub takes: Vec<Id>,
    /// stored grade versions
    pub versions: Vec<(String, Grade)>,
    pub version: String,
    /// "Conform-Zwang": clip keeps its media when relinking/reconforming
    pub conform_lock: bool,
    /// animated grade
    pub grade_keys: Vec<GradeKey>,
    /// colour group (ProjectExt::groups)
    pub group: Option<Id>,
    /// in-between frames: 0 nearest, 1 blend, 2 motion estimation
    pub retime: u8,
    /// speed changes also change the pitch (tape effect)
    pub tape_pitch: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackExt {
    /// track does not move with ripple edits (sync lock off)
    pub no_sync_lock: bool,
    /// track is ignored by In/Out range deletes (auto select off)
    pub no_auto_select: bool,
    /// fader group (linked faders)
    pub group: Option<u8>,
    /// not routed to the master bus
    pub unrouted: bool,
    pub fx: AudioFx,
}

/// one band of the parametric equalizer
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct EqBand {
    pub on: bool,
    pub freq: f32,
    pub db: f32,
    pub q: f32,
}

/// channel strip: filters, gate, de-esser, limiter, reverb, delay, ducking
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AudioFx {
    /// low cut / high cut in Hz, 0 = off
    pub low_cut: f32,
    pub high_cut: f32,
    pub bands: [EqBand; 4],
    pub gate: bool,
    pub gate_db: f32,
    pub deess: bool,
    pub deess_db: f32,
    pub limiter: bool,
    pub ceiling_db: f32,
    pub reverb: f32,
    pub reverb_size: f32,
    pub delay: f32,
    pub delay_ms: f32,
    /// lower this track while another one (index) is speaking
    pub duck_by: Option<usize>,
    pub duck_db: f32,
    /// effects of other makers, in this order after the built-in ones
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub vst: Vec<crate::vst::VstCfg>,
}
impl Default for AudioFx {
    fn default() -> Self {
        let b = |freq| EqBand { on: false, freq, db: 0.0, q: 1.0 };
        AudioFx {
            low_cut: 0.0,
            high_cut: 0.0,
            bands: [b(120.0), b(500.0), b(2500.0), b(8000.0)],
            gate: false,
            gate_db: -45.0,
            deess: false,
            deess_db: -30.0,
            limiter: false,
            ceiling_db: -1.0,
            reverb: 0.0,
            reverb_size: 0.5,
            delay: 0.0,
            delay_ms: 300.0,
            duck_by: None,
            duck_db: -12.0,
            vst: vec![],
        }
    }
}
impl AudioFx {
    pub fn is_off(&self) -> bool {
        self.vst.is_empty() && self.low_cut <= 0.0 && self.high_cut <= 0.0 && !self.bands.iter().any(|b| b.on) && !self.gate && !self.deess && !self.limiter && self.reverb <= 0.0 && self.delay <= 0.0 && self.duck_by.is_none()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelineExt {
    /// grade of the finished timeline picture
    pub grade: Grade,
    pub master_fx: AudioFx,
}

/// colour group: its grades run before / after the grades of the clips in it
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GradeGroup {
    pub id: Id,
    pub name: String,
    pub pre: Grade,
    pub post: Grade,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SmartBin {
    pub id: Id,
    pub name: String,
    /// 0 name, 1 keywords, 2 comments, 3 person, 4 scene, 5 codec, 6 clip colour name
    pub field: u8,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectExt {
    pub smart_bins: Vec<SmartBin>,
    pub collab: bool,
    pub people: Vec<String>,
    pub mono_master: bool,
    pub batch_fade_frames: i64,
    pub batch_fade_mode: u8,
    pub albums: Vec<String>,
    pub groups: Vec<GradeGroup>,
}

impl SmartBin {
    pub fn matches(&self, m: &MediaItem) -> bool {
        let t = self.text.to_lowercase();
        if t.is_empty() {
            return true;
        }
        let hay = match self.field {
            0 => m.name.clone(),
            1 => m.keywords.clone(),
            2 => m.comments.clone(),
            3 => m.ext.people.join(" "),
            4 => m.scene.clone(),
            5 => format!("{} {}", m.codec, m.audio_codec),
            _ => m.color.name().to_string(),
        };
        hay.to_lowercase().contains(&t)
    }
}
