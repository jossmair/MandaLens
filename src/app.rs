use crate::language::{activate, tr, Language};
use crate::{
    annotations::Annotations,
    capture::{self, android, Camera, Capture, Mode},
    config::{self, Config},
    direct::{self, PROFILE as DIRECT_PROFILE},
    gpu::{Engine, Gpu},
    icons::{self, Icon},
    ocr,
    pipeline::{self, Noise, Pipeline, Settings, Threshold},
    projection::{
        self, sub_rect, Curtain, FocusMask, Framing, MaskOverlay, Navigation, CENTER, UV,
    },
    toolbars::{self, Bar},
    Options,
};
use eframe::egui::{self, Color32, Context, Key, Pos2, Rect, TextureHandle};
use image::RgbaImage;
use std::{
    borrow::Cow,
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver},
        Arc, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Comparison {
    #[default]
    Amelioree,
    Originale,
    Juxtaposee,
    Separateur,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Export {
    Originale,
    #[default]
    Amelioree,
    Annotee,
    Comparaison,
    #[serde(skip)]
    Selection,
}

#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Source,
    Android,
    Photo,
    Image,
    Advanced,
    Ocr,
}

#[derive(Clone, Copy, PartialEq)]
enum SettingsPage {
    Updates,
    Bars,
    Panel(Pane),
    System,
    Appearance,
    Projection,
}

#[derive(Clone, Copy)]
enum Action {
    Standard(Icon),
    Frozen(FrozenTool),
    Annotation(crate::annotations::Glyph),
}

type ToolbarButton = toolbars::Button<Action>;

fn toolbar_catalogue() -> &'static [ToolbarButton] {
    static BUTTONS: OnceLock<Vec<ToolbarButton>> = OnceLock::new();
    BUTTONS.get_or_init(|| {
        let mut buttons = Vec::new();
        for (home, group) in [
            (
                Bar::Top,
                &[
                    ("capture", "Démarrer / arrêter la caméra", Icon::Play),
                    ("phone", "Téléphone Android", Icon::Phone),
                    ("open", "Ouvrir une image", Icon::Folder),
                    ("photo", "Prendre une photo", Icon::Camera),
                    ("fullscreen", "Plein écran", Icon::Fullscreen),
                ][..],
            ),
            (
                Bar::Left,
                &[
                    ("freeze", "Figer / reprendre le direct", Icon::Pause),
                    ("selection", "Capturer une zone", Icon::Crop),
                    ("annotate", "Annoter", Icon::Pen),
                    ("ai", "Améliorer l’image", Icon::Ai),
                    ("image", "Réglages d’image", Icon::ImageSettings),
                    ("rotate", "Tourner l’image de 90°", Icon::Rotate),
                    ("compare", "Comparer à l’original", Icon::Compare),
                    ("loupe", "Loupe pédagogique", Icon::Loupe),
                    ("focus-mask", "Isoler un rectangle", Icon::FocusMask),
                    ("reveal", "Cache progressif", Icon::Reveal),
                    ("source", "Caméra et résolution", Icon::Screen),
                    ("photo-options", "Options photo", Icon::PhotoOptions),
                ][..],
            ),
        ] {
            buttons.extend(group.iter().map(|&(id, label, icon)| ToolbarButton {
                id,
                label,
                home,
                visible_by_default: !matches!(id, "source" | "photo-options"),
                action: Action::Standard(icon),
            }));
        }
        buttons.extend(
            FROZEN_TOOLS
                .into_iter()
                .map(|(id, tool, _, label)| ToolbarButton {
                    id,
                    label,
                    home: Bar::Frozen,
                    visible_by_default: !matches!(
                        tool,
                        FrozenTool::Contrast
                            | FrozenTool::Denoise
                            | FrozenTool::Grayscale
                            | FrozenTool::RegionRestore
                    ),
                    action: Action::Frozen(tool),
                }),
        );
        buttons.extend(
            crate::annotations::COMMANDS
                .iter()
                .map(|&(id, label, glyph)| ToolbarButton {
                    id,
                    label,
                    home: Bar::Annotation,
                    visible_by_default: true,
                    action: Action::Annotation(glyph),
                }),
        );
        buttons
    })
}

fn compact_frozen_layout(placements: &mut [toolbars::Placement]) {
    let catalogue = toolbar_catalogue()
        .iter()
        .filter(|button| button.home == Bar::Frozen);
    let palette = placements.iter().filter(|entry| entry.bar == Bar::Frozen);
    let old_default = palette.clone().all(|entry| entry.visible)
        && palette
            .map(|entry| entry.id.as_str())
            .eq(catalogue.clone().map(|button| button.id));
    if old_default {
        for entry in placements
            .iter_mut()
            .filter(|entry| entry.bar == Bar::Frozen)
        {
            if let Some(button) = catalogue.clone().find(|button| button.id == entry.id) {
                entry.visible = button.visible_by_default;
            }
        }
    }
}

const COMPACT_COMMAND_HEIGHT: f32 = 42.0;

const QUALITY_MODES: [(&str, &str, &str, Icon); 3] = [
    (
        DIRECT_PROFILE,
        "Direct net",
        "Pour écrire ou bouger sous la caméra.",
        Icon::Live,
    ),
    (
        "hd-paper",
        "Cahier HD",
        "Papier blanc, encre et carreaux bien visibles.",
        Icon::Document,
    ),
    (
        "hd-ultra",
        "Ultra HD",
        "Fige la page pour mieux lire les détails.",
        Icon::Fusion,
    ),
];

fn change_quality_profile(config: &mut Config, clicked: &str) {
    let next = if config.profile == clicked {
        "original"
    } else {
        clicked
    };
    let old = &config.filters;
    config.filters = Settings {
        intensity: old.intensity,
        rotation: old.rotation,
        rotation_degrees: old.rotation_degrees,
        zoom: old.zoom,
        perspective: old.perspective,
        auto_document: old.auto_document,
        corners: old.corners,
        anti_flicker: old.anti_flicker,
        student_paper: next == "hd-ultra" || next == "hd-paper",
        classic_paper: next == "hd-paper",
        grid_strength: if next == "hd-paper" { 20 } else { 0 },
        fusion_frames: match next {
            "hd-paper" => 4,
            "hd-ultra" => config
                .burst_size
                .filter(|v| matches!(v, 4 | 8 | 16 | 32))
                .unwrap_or(8),
            _ => 0,
        },
        ..pipeline::profile(next).unwrap_or_default()
    };
    config.profile = next.into();
    config.comparison = Comparison::Amelioree;
}

fn migrate_quality_profile(config: &mut Config) {
    if config.profile == "hd-paper" {
        config.filters.classic_paper = true;
    }
    let canonical = direct::canonical_profile(&config.profile);
    if canonical != config.profile {
        config.profile = canonical.into();
        config.filters.direct_net = true;
        config.filters.natural_paper = false;
        config.filters.fusion_frames = 0;
        config.filters.engine_mode = crate::engine::Mode::Manuel;
        config.filters.neural = false;
        config.filters.neural_live = false;
        config.filters.neural_model = crate::sr::Model::Aucun;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FrozenTool {
    Polish,
    Paper,
    Shadows,
    Contrast,
    Deblur,
    Denoise,
    Straighten,
    Flatten,
    Angle,
    Upscale,
    Grayscale,
    Reset,
    Ocr,
    Handwriting,
    Math,
    RegionUpscale,
    RegionRestore,
}

#[derive(Clone, Copy)]
enum RegionAction {
    Text,
    Handwriting,
    Formula,
    Upscale,
    Restore,
}

#[derive(Clone, Copy)]
enum PhoneAction {
    Freeze,
    Save(Export),
}

enum PhonePhoto {
    Waiting {
        action: PhoneAction,
        serial: String,
        options: android::Options,
        focus: android::PhotoFocus,
    },
    Taking {
        action: PhoneAction,
        result: Receiver<Result<RgbaImage, String>>,
        cancel: Arc<std::sync::atomic::AtomicBool>,
    },
    Rendering {
        action: PhoneAction,
        generation: u64,
    },
}

impl FrozenTool {
    fn model(self) -> crate::restoration::Model {
        use crate::restoration::Model;
        match self {
            Self::Deblur => Model::HurrDeblur,
            Self::Denoise => Model::DocumentDenoise,
            Self::Flatten => Model::UvDoc,
            Self::Upscale => Model::Span,
            _ => Model::Aucun,
        }
    }

    fn apply(self, settings: &mut Settings) {
        match self {
            Self::Paper => {
                settings.student_paper = true;
                settings.classic_paper = false;
                settings.auto_document = false;
                settings.paper_style = 3;
                settings.grid_strength = settings.grid_strength.max(14);
            }
            Self::Shadows => {
                settings.student_paper = false;
                settings.natural_paper = true;
                settings.shadows = settings.shadows.max(0.42);
            }
            Self::Contrast => {
                settings.contrast = settings.contrast.max(1.14);
                settings.highlight_recovery = settings.highlight_recovery.max(0.27);
            }
            Self::Grayscale => settings.grayscale = true,
            Self::Upscale => {
                settings.engine_mode = crate::engine::Mode::Manuel;
                settings.neural_model = crate::sr::Model::Span;
                settings.neural = false;
                settings.threshold = Threshold::Aucun;
                settings.output_height = 0;
                settings.upscale = 1.0;
            }
            Self::Deblur | Self::Denoise | Self::Flatten => {
                settings.engine_mode = crate::engine::Mode::Manuel;
                settings.restoration = self.model();
            }
            Self::Polish
            | Self::Straighten
            | Self::Angle
            | Self::Reset
            | Self::Ocr
            | Self::Handwriting
            | Self::Math
            | Self::RegionUpscale
            | Self::RegionRestore => {}
        }
    }
}

#[derive(Default, PartialEq)]
struct FrozenEdits {
    tool: Option<FrozenTool>,
    editor: Option<FrozenTool>,
    angle: Option<u16>,
    corners: Option<crate::perspective::Corners>,
    corner_draft: Option<crate::perspective::Corners>,
    region: Option<Arc<RgbaImage>>,
}

impl FrozenEdits {
    fn apply(&self, settings: &mut Settings) {
        if let Some(tool) = self.tool {
            tool.apply(settings);
        }
        if let Some(corners) = self.corners {
            settings.perspective = true;
            settings.corners = corners;
        }
        if let Some(angle) = self.angle {
            settings.set_rotation_angle(angle);
        }
    }
}

const FROZEN_TOOLS: [(&str, FrozenTool, Icon, &str); 17] = [
    (
        "polish",
        FrozenTool::Polish,
        Icon::FrozenPolish,
        "Éclaircir et affiner",
    ),
    (
        "paper",
        FrozenTool::Paper,
        Icon::FrozenPaper,
        "Blanchir le papier",
    ),
    (
        "shadows",
        FrozenTool::Shadows,
        Icon::FrozenShadows,
        "Atténuer les ombres",
    ),
    (
        "contrast",
        FrozenTool::Contrast,
        Icon::FrozenContrast,
        "Relever le contraste",
    ),
    (
        "straighten",
        FrozenTool::Straighten,
        Icon::FrozenStraighten,
        "Redresser et recadrer la feuille",
    ),
    (
        "flatten",
        FrozenTool::Flatten,
        Icon::FrozenFlatten,
        "Aplatir une page courbée · IA",
    ),
    (
        "angle",
        FrozenTool::Angle,
        Icon::FrozenAngle,
        "Tourner au degré près",
    ),
    (
        "upscale",
        FrozenTool::Upscale,
        Icon::FrozenUpscale,
        "Agrandir ×2 · IA",
    ),
    (
        "deblur",
        FrozenTool::Deblur,
        Icon::FrozenDeblur,
        "Déflouter les traits · IA",
    ),
    (
        "denoise",
        FrozenTool::Denoise,
        Icon::FrozenDenoise,
        "Nettoyer le bruit du papier · IA",
    ),
    (
        "grayscale",
        FrozenTool::Grayscale,
        Icon::FrozenGrayscale,
        "Passer en niveaux de gris",
    ),
    (
        "reset-edits",
        FrozenTool::Reset,
        Icon::FrozenReset,
        "Annuler les retouches de l’image figée",
    ),
    (
        "ocr",
        FrozenTool::Ocr,
        Icon::TextWord,
        "Lire le texte · OCR",
    ),
    (
        "handwriting",
        FrozenTool::Handwriting,
        Icon::Handwriting,
        "Lire l’écriture manuscrite",
    ),
    (
        "formula",
        FrozenTool::Math,
        Icon::Document,
        "Lire une formule · LaTeX",
    ),
    (
        "zone-zoom",
        FrozenTool::RegionUpscale,
        Icon::Resolution,
        "Agrandir une zone",
    ),
    (
        "zone-restore",
        FrozenTool::RegionRestore,
        Icon::ImageSettings,
        "Améliorer une zone · IA",
    ),
];

enum Discovery {
    Cameras(Result<Vec<Camera>, String>),
    Modes(Result<Vec<Mode>, String>),
    DirectShow(Result<Vec<String>, String>),
}

struct Work {
    generation: u64,
    source: Arc<RgbaImage>,
    raw: Arc<RgbaImage>,
    samples: Vec<Arc<RgbaImage>>,
    settings: Settings,
    engine: Engine,
    still: bool,
    capture_ultra: bool,
    finish_ultra: bool,
    held_views: u32,
    enhance_frozen: bool,
    stream: u64,
    received: Instant,
    displayed_original: Option<Arc<RgbaImage>>,
    preview_limit: u32,
}

struct Processed {
    base: Arc<RgbaImage>,
    observations: u32,
    gpu: bool,
    gpu_error: Option<String>,
    analysis: crate::engine::Analysis,
    model: Option<String>,
    restored: bool,
    upscaled: bool,
    student_paper: bool,
    page_cropped: bool,
    original: Arc<RgbaImage>,
    output: Arc<RgbaImage>,
    output_height: u32,
    original_preview: Option<egui::ColorImage>,
    output_preview: Option<egui::ColorImage>,
    time: Duration,
    latency: Duration,
    generation: u64,
}

struct CaptureEntry {
    image: Arc<RgbaImage>,
    thumbnail: TextureHandle,
}

pub struct App {
    cfg: Config,
    ctx: Context,
    adapter: String,
    dir: Option<PathBuf>,
    saved: Vec<u8>,
    changed: Instant,
    discovery: Option<Receiver<Discovery>>,
    cameras: Vec<Camera>,
    camera: usize,
    modes: Vec<Mode>,
    directshow: Option<Result<Vec<String>, String>>,
    mode: usize,
    pane: Option<Pane>,
    last_pane: Pane,
    selecting: bool,
    selecting_text: bool,
    region_action: Option<RegionAction>,
    text_base: Option<Arc<RgbaImage>>,
    selection: Option<Rect>,
    selection_start: Option<Pos2>,
    capture: Option<Capture>,
    using_phone: bool,
    phone_status: Option<String>,
    phone_photo: Option<PhonePhoto>,
    android_help: bool,
    focus_sweep: Option<android::FocusSweep>,
    wanted: bool,
    stream: u64,
    generation: u64,
    latest_generation: Arc<AtomicU64>,
    send: mpsc::SyncSender<Work>,
    receive: Receiver<Option<Processed>>,
    busy: bool,
    burst: Option<crate::ultra::Burst>,
    held: Option<(Arc<RgbaImage>, u32)>,
    samples: Vec<Arc<RgbaImage>>,
    last: Option<(Arc<RgbaImage>, Instant)>,
    output: Option<Processed>,
    before: Option<TextureHandle>,
    corner_preview: Option<TextureHandle>,
    after: Option<TextureHandle>,
    display_uv: Rect,
    zoom_center: Pos2,
    pending: bool,
    frozen: bool,
    frozen_edits: FrozenEdits,
    test: Option<PathBuf>,
    split: f32,
    fullscreen: bool,
    diagnostic: bool,
    updates: crate::updates::Updates,
    settings_open: bool,
    settings_page: SettingsPage,
    status: String,
    notice: String,
    events: Vec<String>,
    captured: u64,
    dropped: u64,
    presented: u64,
    rate_sample: (Instant, u64, u64),
    rates: (f64, f64),
    annotations: Annotations,
    projection: bool,
    projection_started: bool,
    projection_hold: Option<(TextureHandle, Rect)>,
    projection_zoom: f32,
    curtain: Curtain,
    displays: Vec<projection::Display>,
    profile_name: String,
    clipboard: Option<arboard::Clipboard>,
    history: VecDeque<CaptureEntry>,
    history_index: usize,
    history_bytes: usize,
    pdf_status: Option<Receiver<Result<PathBuf, String>>>,
    ocr_result: Option<Receiver<Result<ocr::Reading, String>>>,
    ocr_text: String,
    ocr_status: String,
    loupe: bool,
    reveal: Option<f32>,
    focus_mask: FocusMask,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: Options) -> Self {
        let ctx = &cc.egui_ctx;
        let mut notice = String::new();
        let dir = config::directory(opts.portable)
            .map_err(|error| {
                notice = format!("Enregistrement des réglages indisponible · {error}");
            })
            .ok();
        let mut cfg = dir
            .as_deref()
            .map(config::load)
            .transpose()
            .unwrap_or_else(|error| {
                notice = format!("Configuration illisible · {error}");
                None
            })
            .unwrap_or_default();
        if cfg.profile.is_empty() && cfg.filters == Settings::default() {
            cfg.profile = DIRECT_PROFILE.into();
            cfg.filters.direct_net = true;
        }
        migrate_quality_profile(&mut cfg);
        if cfg.filters.restoration != crate::restoration::Model::Aucun
            && !cfg.filters.restoration.installed()
        {
            cfg.filters.restoration = crate::restoration::Model::Aucun;
        }
        let add_mask = !cfg.toolbars.iter().any(|entry| entry.id == "focus-mask");
        let add_handwriting = !cfg.toolbars.iter().any(|entry| entry.id == "handwriting");
        let follows_previous_layout = |bar, ids: &[&str]| {
            cfg.toolbars
                .iter()
                .filter(|item| item.bar == bar)
                .all(|item| item.visible)
                && cfg
                    .toolbars
                    .iter()
                    .filter(|item| item.bar == bar)
                    .map(|item| item.id.as_str())
                    .eq(ids.iter().copied())
        };
        if follows_previous_layout(
            Bar::Top,
            &["capture", "phone", "photo", "ai", "image", "fullscreen"],
        ) && follows_previous_layout(
            Bar::Left,
            &[
                "source",
                "open",
                "photo-options",
                "selection",
                "freeze",
                "rotate",
                "compare",
                "annotate",
                "loupe",
                "focus-mask",
                "reveal",
            ],
        ) {
            cfg.toolbars
                .retain(|entry| !matches!(entry.bar, Bar::Top | Bar::Left));
        }
        toolbars::reconcile(&mut cfg.toolbars, toolbar_catalogue());
        if add_handwriting {
            toolbars::move_button(
                &mut cfg.toolbars,
                "handwriting",
                Bar::Frozen,
                Some("formula"),
            );
        }
        if !cfg.compact_frozen_layout {
            compact_frozen_layout(&mut cfg.toolbars);
            cfg.compact_frozen_layout = true;
        }
        if add_mask {
            toolbars::move_button(&mut cfg.toolbars, "focus-mask", Bar::Left, Some("reveal"));
        }
        if let Some(id) = opts.profile {
            if let Some(settings) = pipeline::profile(&id) {
                cfg.filters = settings;
                cfg.profile = direct::canonical_profile(&id).into();
            }
        }
        if let Some(index) = opts.projector {
            cfg.projector = index;
        }
        let projection_zoom = cfg.projection_zoom.unwrap_or(1.0).clamp(1.0, 3.0);
        let saved = serde_json::to_vec(&cfg).unwrap_or_default();
        let (send, jobs) = mpsc::sync_channel::<Work>(1);
        let (results, receive) = mpsc::sync_channel(1);
        let latest_generation = Arc::new(AtomicU64::new(0));
        let current_generation = latest_generation.clone();
        let repaint = ctx.clone();
        let gpu = cc.wgpu_render_state.clone().map(Gpu::new).transpose();
        let adapter = match &gpu {
            Ok(Some(gpu)) => gpu.name.clone(),
            Ok(None) => "Calcul GPU indisponible".into(),
            Err(error) => format!("Calcul GPU indisponible · {error}"),
        };
        let mut gpu = gpu.ok().flatten();
        thread::spawn(move || {
            let mut pipeline = Pipeline::default();
            let mut restoration = crate::restoration::Restorer::default();
            let mut high_resolution = crate::restoration::Restorer::default();
            let mut page = crate::perspective::Detector::default();
            let mut fusion = crate::fusion_hd::FusionHd::default();
            let mut last_stamp = None;
            let mut generation = None;
            let mut mean_ms = 0.0_f32;
            let mut limited = false;
            let mut blocked_live = None;
            let mut live = crate::sr::LiveDetail::default();
            'render: while let Ok(work) = jobs.recv() {
                let cancelled = || current_generation.load(Relaxed) != work.generation;
                macro_rules! skip_stale {
                    () => {
                        if cancelled() {
                            if results.send(None).is_err() {
                                break 'render;
                            }
                            repaint.request_repaint();
                            continue 'render;
                        }
                    };
                }
                skip_stale!();
                let source = (work.generation, work.stream);
                if generation != Some(source) {
                    fusion = Default::default();
                    last_stamp = None;
                    pipeline = Pipeline::default();
                    page = Default::default();
                    restoration.reset_stream();
                    generation = Some(source);
                    limited = false;
                    blocked_live = None;
                    live = Default::default();
                    mean_ms = 0.0;
                }
                let start = Instant::now();
                let analysis = crate::engine::analyze(&work.source);
                let mut settings = work.settings;
                if work.capture_ultra {
                    // Keep the preview and fusion quick while collecting camera frames.
                    settings.student_paper = false;
                    settings.natural_paper = false;
                    settings.sharpen = 0.0;
                    settings.restoration = crate::restoration::Model::Aucun;
                    settings.neural_model = crate::sr::Model::Aucun;
                    settings.neural = false;
                } else if work.finish_ultra {
                    settings.sharpen = settings.sharpen.max(0.33);
                    settings.edge = settings.edge.max(3.0);
                }
                if !work.still {
                    limited = mean_ms > if limited { 26.0 } else { 42.0 };
                }
                let requested = (settings.shadows, settings.sharpen);
                crate::engine::tune(&mut settings, analysis, limited && !work.still);
                if settings.engine_mode == crate::engine::Mode::Eco {
                    settings.shadows = requested.0;
                    settings.sharpen = requested.1;
                }
                if work.still {
                    settings.temporal = 0.0;
                    settings.anti_flicker = false;
                }
                let (base, observations) = if !work.still
                    && settings.fusion_frames > 0
                    && last_stamp != Some(work.received)
                {
                    if last_stamp.is_some_and(|t| {
                        work.received.saturating_duration_since(t) > Duration::from_secs(1)
                    }) {
                        fusion = Default::default();
                    }
                    last_stamp = Some(work.received);
                    let (img, n) = fusion.push(&work.source, settings.fusion_frames);
                    settings.temporal = 0.;
                    (Arc::new(img), n)
                } else {
                    if settings.fusion_frames == 0 {
                        fusion = Default::default();
                    }
                    (Arc::clone(&work.source), work.held_views.max(1))
                };
                let auto_crop =
                    settings.student_paper && settings.auto_document && !settings.perspective;
                let classic_still = work.still && !work.finish_ultra && settings.fusion_frames > 0;
                if auto_crop && (!settings.classic_paper || classic_still) {
                    let corners = if work.still {
                        crate::perspective::detect(&work.raw)
                    } else {
                        page.update(&work.raw, work.received)
                    };
                    if let Some(corners) = corners {
                        settings.corners = corners;
                        settings.perspective = true;
                    }
                } else {
                    page = Default::default();
                }
                let mut page_cropped =
                    settings.perspective && settings.corners != crate::perspective::FRAME;
                if settings.natural_paper {
                    settings.natural_paper = (work.still || observations >= 3)
                        && analysis.detail > 1.0
                        && analysis.high > 140
                        && analysis.low < 150;
                }
                use crate::restoration::Model as Restore;
                let restore = restoration_model(&settings);
                let page_source = if restore == Restore::UvDoc && page_cropped {
                    crate::perspective::rectify(&base, settings.corners).map(Arc::new)
                } else {
                    None
                };
                let (mut restored, restoration_status) = restoration.apply(
                    restore,
                    work.engine,
                    page_source.as_ref().unwrap_or(&base),
                    work.received,
                    work.still,
                    cancelled,
                );
                skip_stale!();
                if let Some((image, reference, _)) = &mut restored {
                    match restore {
                        Restore::UvDoc => {
                            settings.perspective = false;
                            page_cropped = true;
                        }
                        Restore::DocumentDenoise => crate::paper::protect_strokes(reference, image),
                        Restore::HurrDeblur => {}
                        _ if settings.student_paper => crate::paper::keep_ink(reference, image),
                        _ => {}
                    }
                }
                let (processed_source, original, stamp) = match &restored {
                    Some((restored, original, stamp)) => (restored, original, *stamp),
                    None => (base.as_ref(), &work.raw, work.received),
                };
                let (mut output, used, error) =
                    pipeline.process_with(processed_source, &settings, gpu.as_mut(), work.engine);
                if settings.intensity < 100 {
                    use rayon::prelude::*;
                    let reference = if restore == Restore::UvDoc {
                        processed_source
                    } else {
                        &work.raw
                    };
                    let raw = pipeline::geometry(reference.clone(), &settings);
                    if raw.dimensions() == output.dimensions() {
                        let pct = u16::from(settings.intensity);
                        output
                            .par_iter_mut()
                            .zip(raw.par_iter())
                            .for_each(|(a, b)| {
                                *a = ((u16::from(*a) * pct + u16::from(*b) * (100 - pct) + 50)
                                    / 100) as u8
                            });
                    }
                }
                if work.enhance_frozen {
                    let paper_already_corrected =
                        settings.student_paper && settings.intensity >= 95;
                    pipeline.enhance_frozen(&mut output, paper_already_corrected);
                }
                skip_stale!();
                let selected = neural_model(&settings);
                let (width, height) = output.dimensions();
                let request = (selected, width, height);
                let pixels = u64::from(width) * u64::from(height);
                let mut upscaled = false;
                let network_gpu = gpu
                    .as_mut()
                    .filter(|gpu| gpu.neural_available(work.engine) && error.is_none());
                let limit = if !work.still && network_gpu.is_some() {
                    selected.pixel_limit(true)
                } else {
                    selected.pixel_limit(work.still)
                };
                let model = if selected == crate::sr::Model::Aucun {
                    blocked_live = None;
                    None
                } else if settings.threshold != Threshold::Aucun
                    || settings.output_height != 0
                    || settings.upscale > 1.0
                {
                    Some(
                        "Sélectionne la sortie native, sans seuillage ni agrandissement classique"
                            .into(),
                    )
                } else if settings.direct_net
                    && settings.neural_live
                    && matches!(
                        selected,
                        crate::sr::Model::Fsrcnn | crate::sr::Model::EspcnX2
                    )
                {
                    let gpu_available = network_gpu.is_some();
                    Some(
                        match live.apply(
                            &mut output,
                            selected,
                            gpu_available,
                            settings.intensity,
                            |sample| upscale(sample, selected, network_gpu),
                        ) {
                            Ok(Some(backend)) => {
                                format!("{} · {backend} · définition caméra", selected.name())
                            }
                            Ok(None) => "Amélioration à 0 %".into(),
                            Err(error) => format!("{} · {error}", selected.name()),
                        },
                    )
                } else if !work.still
                    && (!settings.neural_live
                        || matches!(
                            selected,
                            crate::sr::Model::RealEsrgan | crate::sr::Model::Span
                        ))
                {
                    blocked_live = None;
                    Some(format!(
                        "{} · fige l’image pour lancer le traitement",
                        selected.name()
                    ))
                } else if pixels > limit
                    && (!work.still || selected == crate::sr::Model::RealEsrgan)
                {
                    Some(format!(
                        "{} · limite de {} pixels en entrée",
                        selected.name(),
                        selected.pixel_limit(work.still)
                    ))
                } else if selected == crate::sr::Model::Span {
                    if pixels * 4 > crate::ultra::MAX_OUTPUT_PIXELS {
                        Some("SPAN ×2 · image trop grande".into())
                    } else {
                        let source = Arc::new(output);
                        let (result, status) = high_resolution.apply(
                            Restore::Span,
                            work.engine,
                            &source,
                            work.received,
                            work.still,
                            cancelled,
                        );
                        upscaled = result.is_some();
                        output = result.map_or_else(
                            || Arc::try_unwrap(source).unwrap_or_else(|image| (*image).clone()),
                            |(enhanced, _, _)| enhanced,
                        );
                        status
                    }
                } else if !work.still && blocked_live == Some(request) {
                    output = crate::sr::bicubic(&output, selected);
                    Some("Direct · bicubique, budget neuronal dépassé".into())
                } else {
                    match upscale(&output, selected, network_gpu) {
                        Ok((enhanced, backend)) => {
                            let ms = start.elapsed().as_secs_f32() * 1000.0;
                            if !work.still && ms > 35.0 {
                                blocked_live = Some(request);
                            } else {
                                blocked_live = None;
                            }
                            output = enhanced;
                            upscaled = true;
                            Some(format!("{} · {backend} · {ms:.0} ms", selected.name()))
                        }
                        Err(reason) => {
                            if !work.still {
                                blocked_live = Some(request);
                                output = crate::sr::bicubic(&output, selected);
                            }
                            Some(reason)
                        }
                    }
                };
                skip_stale!();
                let model = if work.finish_ultra && !upscaled {
                    let available_gpu = gpu
                        .as_mut()
                        .filter(|gpu| gpu.neural_available(work.engine) && error.is_none());
                    let (enhanced, method, doubled) = enhance_ultra_output(
                        &work.raw,
                        output,
                        &work.samples,
                        &settings,
                        available_gpu,
                    );
                    output = enhanced;
                    upscaled = doubled;
                    Some(model.map_or_else(
                        || method.to_owned(),
                        |failure| format!("{failure} · {method}"),
                    ))
                } else {
                    model
                };
                let model = match (restoration_status, model) {
                    (Some(a), Some(b)) => Some(format!("{a} · {b}")),
                    (a, b) => a.or(b),
                };
                let elapsed = start.elapsed();
                let elapsed_ms = elapsed.as_secs_f32() * 1000.0;
                mean_ms = if mean_ms == 0.0 {
                    elapsed_ms
                } else {
                    mean_ms + 0.10 * (elapsed_ms - mean_ms)
                };
                if error.is_some() {
                    gpu = None;
                }
                skip_stale!();
                let original = if settings.fusion_frames > 0 || restore == Restore::UvDoc {
                    Arc::clone(&work.raw)
                } else {
                    Arc::clone(original)
                };
                let original_preview = work
                    .displayed_original
                    .as_ref()
                    .is_none_or(|displayed| !Arc::ptr_eq(displayed, &original))
                    .then(|| preview_image(&original, work.preview_limit));
                let output_preview = Some(preview_image(&output, work.preview_limit));
                skip_stale!();
                if results
                    .send(Some(Processed {
                        observations,
                        base: Arc::clone(&base),
                        gpu: used,
                        gpu_error: error,
                        analysis,
                        model,
                        restored: restored.is_some(),
                        upscaled,
                        student_paper: settings.student_paper,
                        page_cropped,
                        generation: work.generation,
                        original,
                        output: Arc::new(output),
                        output_height: settings.output_height,
                        original_preview,
                        output_preview,
                        time: start.elapsed(),
                        latency: stamp.elapsed(),
                    }))
                    .is_err()
                {
                    break;
                }
                repaint.request_repaint();
            }
        });
        theme(ctx, cfg.light);
        let mut app = Self {
            cfg,
            ctx: ctx.clone(),
            adapter,
            dir,
            saved,
            changed: Instant::now(),
            discovery: None,
            cameras: vec![],
            camera: 0,
            modes: vec![],
            directshow: None,
            mode: 0,
            pane: None,
            last_pane: Pane::Source,
            selecting: false,
            selecting_text: false,
            region_action: None,
            text_base: None,
            selection: None,
            selection_start: None,
            capture: None,
            using_phone: false,
            phone_status: None,
            phone_photo: None,
            android_help: false,
            focus_sweep: None,
            wanted: false,
            stream: 0,
            generation: 0,
            latest_generation,
            send,
            receive,
            busy: false,
            burst: None,
            held: None,
            samples: Vec::new(),
            last: None,
            output: None,
            before: None,
            corner_preview: None,
            after: None,
            display_uv: UV,
            zoom_center: CENTER,
            pending: false,
            frozen: false,
            frozen_edits: FrozenEdits::default(),
            test: None,
            split: 0.5,
            fullscreen: opts.fullscreen,
            diagnostic: opts.diagnostic,
            updates: Default::default(),
            settings_open: false,
            settings_page: SettingsPage::Panel(Pane::Source),
            status: "Recherche des périphériques…".into(),
            notice,
            events: vec![],
            captured: 0,
            dropped: 0,
            presented: 0,
            rate_sample: (Instant::now(), 0, 0),
            rates: (0.0, 0.0),
            annotations: Annotations::new(),
            projection: opts.projector.is_some(),
            projection_started: false,
            projection_hold: None,
            projection_zoom,
            curtain: Curtain::default(),
            displays: projection::displays(),
            profile_name: String::new(),
            clipboard: None,
            history: VecDeque::new(),
            history_index: 0,
            history_bytes: 0,
            pdf_status: None,
            ocr_result: None,
            ocr_text: String::new(),
            ocr_status: String::new(),
            loupe: false,
            reveal: None,
            focus_mask: FocusMask::default(),
        };
        app.discover(ctx, None);
        if let Some(path) = opts.image {
            app.open_test(path);
        }
        app
    }

    fn event(&mut self, text: String) {
        if self.status != text {
            if self.events.len() >= 100 {
                self.events.remove(0);
            }
            self.events.push(text.clone());
            self.status = text;
        }
    }

    fn discover(&mut self, ctx: &Context, id: Option<String>) {
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        self.discovery = Some(receive);
        thread::spawn(move || {
            let result = match id {
                Some(id) => Discovery::Modes(capture::modes(&id)),
                None => Discovery::Cameras(capture::cameras()),
            };
            let _ = send.send(result);
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ctx: &Context) {
        if let Some(result) = self.discovery.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.discovery = None;
            match result {
                Discovery::Cameras(Ok(cameras)) => {
                    self.cameras = cameras;
                    self.camera = self
                        .cameras
                        .iter()
                        .position(|c| c.id == self.cfg.camera)
                        .or_else(|| {
                            self.cameras.iter().position(|c| {
                                let name = c.name.to_ascii_lowercase();
                                name.contains("elpdc07") || name.contains("dc-07")
                            })
                        })
                        .unwrap_or(0);
                    self.modes.clear();
                    if let Some(camera) = self.cameras.get(self.camera) {
                        self.discover(ctx, Some(camera.id.clone()));
                    } else {
                        self.event("Aucun périphérique vidéo Media Foundation".into());
                    }
                }
                Discovery::Modes(Ok(modes)) => {
                    self.modes = modes;
                    self.mode = self
                        .modes
                        .iter()
                        .position(|m| m.label() == self.cfg.mode)
                        .map_or(0, |i| i + 1);
                    self.event(format!(
                        "Media Foundation · {} mode(s) vidéo détecté(s)",
                        self.modes.len()
                    ));
                }
                Discovery::DirectShow(result) => {
                    self.directshow = Some(result);
                }
                Discovery::Cameras(Err(error)) | Discovery::Modes(Err(error)) => self.event(error),
            }
        }
        if let Some(capture) = self.capture.as_ref().filter(|capture| capture.finished()) {
            let failure = capture
                .mailbox
                .lock()
                .ok()
                .and_then(|mut state| state.terminal_error.take());
            self.capture = None;
            if self.wanted && self.using_phone && self.phone_photo.is_none() {
                if let Some(error) = failure {
                    self.wanted = false;
                    self.burst = None;
                    self.phone_status = Some(error.clone());
                    self.event(error);
                }
            }
        }
        if matches!(&self.phone_photo, Some(PhonePhoto::Rendering { generation, .. }) if *generation != self.generation)
        {
            self.phone_photo = None;
        }
        self.poll_phone_photo(ctx);
        if self.wanted
            && self.capture.is_none()
            && self.phone_photo.is_none()
            && (!self.using_phone || !self.frozen)
        {
            if self.using_phone {
                self.event("Connexion USB au téléphone…".into());
                self.capture = Some(Capture::start_android(self.cfg.android_camera, ctx.clone()));
            } else if let Some(camera) = self
                .cameras
                .get(self.camera)
                .filter(|_| self.discovery.is_none())
                .cloned()
            {
                let mode = self
                    .mode
                    .checked_sub(1)
                    .and_then(|i| self.modes.get(i))
                    .cloned();
                self.cfg.mode = mode.as_ref().map(Mode::label).unwrap_or_default();
                self.cfg.camera = camera.id.clone();
                self.event(format!("Ouverture · {}", camera.name));
                self.capture = Some(Capture::start(
                    camera,
                    mode,
                    self.cfg.auto_controls.unwrap_or(true),
                    ctx.clone(),
                ));
            }
        }
        if let Ok(result) = self.receive.try_recv() {
            self.busy = false;
            if let Some(mut result) = result.filter(|result| result.generation == self.generation) {
                let after = self.after.take();
                if let Some(image) = result.original_preview.take() {
                    let previous = self.before.take().filter(|before| {
                        after.as_ref().is_none_or(|after| before.id() != after.id())
                    });
                    self.before = Some(upload_texture(ctx, previous, "originale", image));
                }
                self.after = result
                    .output_preview
                    .take()
                    .map(|image| upload_texture(ctx, after, "améliorée", image));
                self.display_uv = UV;
                if let Some(error) = &result.gpu_error {
                    self.adapter = format!("Calcul GPU interrompu · {error}");
                }
                if self.burst.is_some() && result.observations <= 1 {
                    self.samples.clear();
                    self.samples.push(Arc::clone(&result.original));
                }
                if self.frozen {
                    if let Some(tool) = self
                        .frozen_edits
                        .tool
                        .filter(|tool| *tool != FrozenTool::RegionUpscale)
                    {
                        self.notice = if tool == FrozenTool::Polish {
                            "Image figée améliorée".into()
                        } else {
                            result
                                .model
                                .clone()
                                .unwrap_or_else(|| "Image traitée".into())
                        };
                    }
                }
                self.output = Some(result);
                self.presented += 1;
                if matches!(&self.phone_photo, Some(PhonePhoto::Rendering { generation, .. }) if *generation == self.generation)
                {
                    if let Some(PhonePhoto::Rendering { action, .. }) = self.phone_photo.take() {
                        let (width, height) = self.last.as_ref().unwrap().0.dimensions();
                        let label = format!("Photo du téléphone · {width} × {height}");
                        match action {
                            PhoneAction::Freeze => self.notice = label,
                            PhoneAction::Save(export) => {
                                self.save_capture_as(false, export);
                                self.notice = format!("{label} · {}", self.notice);
                                self.frozen = false;
                            }
                        }
                    }
                }
            }
        }
        if self.cfg.profile != "hd-ultra" && self.burst.take().is_some() {
            self.samples.clear();
        }
        if self.burst.as_ref().is_some_and(|burst| {
            let count = self
                .output
                .as_ref()
                .filter(|result| result.generation == self.generation)
                .map_or(0, |result| result.observations);
            burst.ready(count, Instant::now())
        }) {
            self.finish_ultra_capture();
        }
        if self.burst.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        let incoming = self.capture.as_ref().and_then(|capture| {
            let mut state = capture.mailbox.lock().ok()?;
            let frame = if self.wanted && !self.frozen && !self.busy && !capture.stopping() {
                state.latest.take()
            } else {
                None
            };
            let status = if capture.stopping() {
                String::new()
            } else {
                state.status.clone()
            };
            Some((frame, status, state.captured, state.dropped))
        });
        if self.focus_sweep.is_some() && (!self.wanted || !self.using_phone || self.frozen) {
            self.focus_sweep = None;
            if let Some(focus) = self
                .capture
                .as_ref()
                .and_then(|capture| capture.focus.as_ref())
            {
                focus.request(self.cfg.android_camera);
            }
        }
        if let Some((frame, status, captured, dropped)) = incoming {
            self.captured = captured;
            self.dropped = dropped;
            if self.wanted && !status.is_empty() {
                if self.using_phone && status.starts_with("Flux actif · Téléphone") {
                    self.phone_status = Some(status.clone());
                }
                self.event(status);
            }
            if let Some(frame) = frame {
                if self.stream != frame.stream {
                    self.samples.clear();
                }
                self.stream = frame.stream;
                let image = Arc::new(frame.image);
                if self.burst.is_some() {
                    let limit = (72 * 1024 * 1024 / image.len().max(1)).min(8);
                    if limit >= 4 {
                        if self.samples.len() >= limit {
                            self.samples.remove(0);
                        }
                        self.samples.push(Arc::clone(&image));
                    }
                }
                if let Some(sweep) = &mut self.focus_sweep {
                    if let Some(focus) = self
                        .capture
                        .as_ref()
                        .and_then(|capture| capture.focus.as_ref())
                    {
                        match sweep.measure(&image, frame.received) {
                            android::FocusStep::Wait => {}
                            android::FocusStep::Try(focus_value) => {
                                focus.request(android::Options {
                                    autofocus: false,
                                    focus: focus_value,
                                    ..self.cfg.android_camera
                                })
                            }
                            android::FocusStep::Done(best) => {
                                if let Some(focus_value) = best {
                                    self.cfg.android_camera.autofocus = false;
                                    self.cfg.android_camera.focus = focus_value;
                                    self.notice = "Mise au point sur l’écriture effectuée".into();
                                } else {
                                    self.notice = "Mise au point inchangée · placez la feuille au centre et gardez-la immobile".into();
                                }
                                focus.request(self.cfg.android_camera);
                                self.focus_sweep = None;
                            }
                        }
                    }
                }
                self.last = Some((image, frame.received));
                self.pending = true;
            }
        }
        if self.pending && !self.busy {
            if let Some((source, received)) = &self.last {
                let still = self.frozen || !self.wanted;
                let sensor_photo = matches!(self.phone_photo, Some(PhonePhoto::Rendering { .. }));
                let finish_ultra = still && self.cfg.profile == "hd-ultra" && !sensor_photo;
                let held = self
                    .held
                    .as_ref()
                    .filter(|(image, _)| image.dimensions() == source.dimensions());
                let frozen_tool = self.frozen.then_some(self.frozen_edits.tool).flatten();
                let region = self.frozen_edits.region.as_ref().filter(|_| self.frozen);
                let mut filters = if region.is_some() {
                    Settings::default()
                } else {
                    self.cfg.filters.clone()
                };
                // Keep the whole frame available so panning only changes what the GPU draws.
                filters.zoom = 1.0;
                let retouching = self.frozen
                    && (frozen_tool.is_some()
                        || self.frozen_edits.angle.is_some()
                        || self.frozen_edits.corners.is_some());
                if retouching {
                    // A retouch selects its own model. It must not rerun the camera's AI preset.
                    filters.restoration = crate::restoration::Model::Aucun;
                    filters.neural_model = crate::sr::Model::Aucun;
                    filters.neural = false;
                }
                if self.frozen {
                    self.frozen_edits.apply(&mut filters);
                }
                if sensor_photo {
                    filters.output_height = 0;
                    filters.upscale = 1.0;
                    filters.neural = false;
                    filters.neural_model = crate::sr::Model::Aucun;
                }
                let finish_ultra = finish_ultra && !retouching && region.is_none();
                let work = Work {
                    generation: self.generation,
                    samples: if finish_ultra {
                        self.samples.clone()
                    } else {
                        vec![]
                    },
                    raw: Arc::clone(region.unwrap_or(source)),
                    source: Arc::clone(region.or(held.map(|(image, _)| image)).unwrap_or(source)),
                    settings: filters,
                    engine: self.cfg.engine,
                    still,
                    capture_ultra: self.burst.is_some(),
                    finish_ultra,
                    held_views: held.map_or(0, |(_, views)| *views),
                    enhance_frozen: frozen_tool == Some(FrozenTool::Polish),
                    stream: self.stream,
                    received: *received,
                    displayed_original: self
                        .output
                        .as_ref()
                        .filter(|_| {
                            self.display_uv == UV
                                && self.before.as_ref().is_some_and(|before| {
                                    self.after
                                        .as_ref()
                                        .is_none_or(|after| before.id() != after.id())
                                })
                        })
                        .map(|frame| Arc::clone(&frame.original)),
                    preview_limit: ctx
                        .input(|input| input.max_texture_side as u32)
                        .clamp(1, 2560),
                };
                match self.send.try_send(work) {
                    Ok(()) => {
                        self.busy = true;
                        self.pending = false;
                    }
                    Err(error) => self.notice = error.to_string(),
                }
            }
        }
        if self.capture.is_some() {
            let elapsed = self.rate_sample.0.elapsed().as_secs_f64();
            if elapsed >= 1.0 {
                let (_, incoming, displayed) = self.rate_sample;
                self.rates = (
                    self.captured.saturating_sub(incoming) as f64 / elapsed,
                    self.presented.saturating_sub(displayed) as f64 / elapsed,
                );
                self.rate_sample = (Instant::now(), self.captured, self.presented);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn start_ultra_capture(&mut self) {
        let target = self
            .cfg
            .burst_size
            .filter(|v| matches!(v, 4 | 8 | 16 | 32))
            .unwrap_or(8);
        self.cfg.filters.fusion_frames = target;
        self.invalidate_render();
        self.samples.clear();
        self.held = None;
        self.frozen_edits = FrozenEdits::default();
        self.cfg.comparison = Comparison::Amelioree;
        if self.wanted && !self.frozen {
            self.burst = Some(crate::ultra::Burst::new(target, Instant::now()));
            self.pending = false;
            self.notice = "Ultra HD · acquisition en cours".into();
        } else {
            self.burst = None;
            self.pending = self.last.is_some();
            if self.pending {
                self.notice = "Ultra HD · traitement de l’image".into();
            }
        }
    }

    fn finish_ultra_capture(&mut self) {
        self.burst = None;
        let frame = self
            .output
            .as_ref()
            .filter(|result| result.generation == self.generation);
        let (image, raw, count) = if let Some(frame) = frame {
            (
                Arc::clone(&frame.base),
                Arc::clone(&frame.original),
                frame.observations.max(1),
            )
        } else if let Some((raw, _)) = &self.last {
            (Arc::clone(raw), Arc::clone(raw), 1)
        } else {
            self.samples.clear();
            self.notice = "Ultra HD · aucune image reçue. Vérifiez la caméra puis relancez.".into();
            return;
        };
        if count <= 1 {
            self.samples.clear();
        }
        self.frozen = true;
        self.held = Some((image, count));
        self.last = Some((raw, Instant::now()));
        self.invalidate_render();
        self.pending = true;
        self.notice = if count == 1 {
            "Ultra HD · traitement d’une vue".into()
        } else {
            format!("Ultra HD · traitement de {count} vues")
        };
    }

    fn reset_source(&mut self) {
        self.cancel_phone_photo();
        self.ocr_result = None;
        self.ocr_text.clear();
        self.ocr_status.clear();
        self.frozen_edits = FrozenEdits::default();
        self.clear_selection();
        self.burst = None;
        self.held = None;
        self.samples.clear();
        self.text_base = None;
        self.invalidate_render();
        self.last = None;
        self.output = None;
        self.before = None;
        self.corner_preview = None;
        self.after = None;
        self.display_uv = UV;
        self.zoom_center = CENTER;
        self.pending = false;
    }

    fn stop(&mut self) {
        self.cancel_phone_photo();
        self.burst = None;
        self.wanted = false;
        self.phone_status = None;
        if let Some(capture) = &self.capture {
            capture.stop();
        }
        self.event("Acquisition arrêtée".into());
    }

    fn capture_start_blocker(&self) -> Option<&'static str> {
        if self.discovery.is_some() {
            Some("Recherche des caméras…")
        } else if self.capture.is_some() {
            Some("Arrêt de la caméra…")
        } else if self.cameras.get(self.camera).is_none() {
            Some("Aucune caméra détectée")
        } else {
            None
        }
    }

    fn toggle_capture(&mut self) {
        if self.wanted {
            self.stop();
            return;
        }
        if self.capture_start_blocker().is_some() {
            return;
        }
        self.begin_source(false);
    }

    fn begin_source(&mut self, phone: bool) {
        self.reset_source();
        self.test = None;
        self.frozen = false;
        self.using_phone = phone;
        self.wanted = true;
        self.captured = 0;
        self.dropped = 0;
        self.rate_sample = (Instant::now(), 0, self.presented);
        self.rates = (0.0, 0.0);
        if self.cfg.profile == "hd-ultra" {
            self.start_ultra_capture();
        }
    }

    fn open_test(&mut self, path: PathBuf) {
        match image::open(&path) {
            Ok(input) => {
                self.stop();
                self.reset_source();
                self.test = Some(path);
                self.last = Some((Arc::new(input.into_rgba8()), Instant::now()));
                self.pending = true;
                self.frozen = false;
                self.notice.clear();
            }
            Err(error) => self.notice = format!("Image de test · {error}"),
        }
    }

    fn set_profile(&mut self, id: &str) {
        if let Some(settings) = pipeline::profile(id) {
            let anti_flicker = self.cfg.filters.anti_flicker;
            self.cfg.filters = settings;
            self.cfg.filters.anti_flicker = anti_flicker;
            self.cfg.profile = id.into();
        }
    }

    fn fullscreen(&mut self, ctx: &Context) {
        self.fullscreen = !self.fullscreen;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        ctx.request_repaint();
    }

    fn cancel_phone_photo(&mut self) {
        if let Some(PhonePhoto::Taking { cancel, .. }) = self.phone_photo.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn request_phone_photo(&mut self, action: PhoneAction) -> bool {
        if self.phone_photo.is_some() {
            return true;
        }
        if self.frozen
            || !self.wanted
            || !self.using_phone
            || self.selecting
            || !self.cfg.phone_full_resolution.unwrap_or(true)
        {
            return false;
        }
        let Some(capture) = &self.capture else {
            return false;
        };
        let Some(control) = &capture.focus else {
            return false;
        };
        let Some(serial) = control.serial() else {
            return false;
        };
        let options = self.cfg.android_camera;
        let focus = control.photo_focus(options);
        capture.stop();
        self.focus_sweep = None;
        self.burst = None;
        self.held = None;
        self.samples.clear();
        self.clear_selection();
        self.phone_photo = Some(PhonePhoto::Waiting {
            action,
            serial,
            options,
            focus,
        });
        self.notice = "Prise de vue haute définition sur le téléphone…".into();
        self.ctx.request_repaint();
        true
    }

    fn poll_phone_photo(&mut self, ctx: &Context) {
        match self.phone_photo.take() {
            Some(PhonePhoto::Waiting {
                action,
                serial,
                options,
                focus,
            }) if self.capture.is_none() => {
                let (send, result) = mpsc::channel();
                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let token = Arc::clone(&cancel);
                let repaint = ctx.clone();
                thread::spawn(move || {
                    let _ = send.send(android::photo(options, focus, serial, &token));
                    repaint.request_repaint();
                });
                self.phone_photo = Some(PhonePhoto::Taking {
                    action,
                    result,
                    cancel,
                });
            }
            Some(PhonePhoto::Taking {
                action,
                result,
                cancel,
            }) => match result.try_recv() {
                Ok(Ok(frame)) => {
                    self.frozen = true;
                    self.frozen_edits = FrozenEdits::default();
                    self.last = Some((Arc::new(frame), Instant::now()));
                    self.invalidate_render();
                    self.pending = true;
                    self.phone_photo = Some(PhonePhoto::Rendering {
                        action,
                        generation: self.generation,
                    });
                }
                Ok(Err(error)) => self.fallback_phone_photo(action, &error),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.fallback_phone_photo(action, "Capture interrompue")
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.phone_photo = Some(PhonePhoto::Taking {
                        action,
                        result,
                        cancel,
                    });
                }
            },
            current => self.phone_photo = current,
        }
        if self.phone_photo.is_some() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
    }

    fn fallback_phone_photo(&mut self, action: PhoneAction, error: &str) {
        let fallback = match action {
            _ if self.output.is_none() => String::new(),
            PhoneAction::Freeze => {
                self.freeze();
                " · Image figée à la définition du direct".into()
            }
            PhoneAction::Save(export) => {
                self.save_capture_as(false, export);
                format!(" · Image vidéo utilisée · {}", self.notice)
            }
        };
        self.notice = format!("Photo HD indisponible · {error}{fallback}");
    }

    fn freeze_or_phone(&mut self) {
        if !self.request_phone_photo(PhoneAction::Freeze) {
            self.freeze();
        }
    }

    fn freeze(&mut self) {
        self.burst = None;
        self.held = None;
        self.samples.clear();
        if let Some(output) = &self.output {
            if !self.frozen {
                self.last = Some((Arc::clone(&output.original), Instant::now()));
                self.invalidate_render();
                self.pending = false;
            }
            self.frozen = !self.frozen;
            if !self.frozen {
                self.return_text_document();
                if std::mem::take(&mut self.frozen_edits) != FrozenEdits::default() {
                    self.invalidate_render();
                    self.pending = !self.wanted;
                    self.notice.clear();
                }
            }
            if (self.frozen && self.cfg.profile == "hd-ultra")
                || neural_model(&self.cfg.filters) != crate::sr::Model::Aucun
                || restoration_model(&self.cfg.filters) != crate::restoration::Model::Aucun
            {
                self.pending = true;
            }
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let pressed = |key| ctx.input(|input| input.key_pressed(key));
        if pressed(Key::F11) || (self.fullscreen && pressed(Key::Escape)) {
            self.fullscreen(ctx);
        }
        if pressed(Key::F5) {
            self.set_profile("automatique");
        }
        if pressed(Key::F2) {
            self.toggle_pane(Pane::Source);
        }
        if pressed(Key::F3) {
            self.toggle_pane(Pane::Photo);
        }
        if pressed(Key::F4) && self.output.is_some() {
            self.start_selection();
        }
        if pressed(Key::F6) {
            self.toggle_comparison();
        }
        if pressed(Key::F7) {
            self.projection = !self.projection;
        }
        if pressed(Key::F9) {
            self.toggle_pane(Pane::Advanced);
        }
        if pressed(Key::F10) && self.output.is_some() {
            self.toggle_reveal();
        }
        if let Some(reveal) = &mut self.reveal {
            if pressed(Key::ArrowDown) {
                *reveal = (*reveal + 0.05).min(1.0);
            }
            if pressed(Key::ArrowUp) {
                *reveal = (*reveal - 0.05).max(0.0);
            }
        }
        if pressed(Key::F8) {
            self.save_capture(false);
        }
        if ctx.wants_keyboard_input() {
            return;
        }
        if pressed(Key::Space) {
            self.freeze_or_phone();
        }
        if ctx.input(|i| i.modifiers.ctrl) {
            if pressed(Key::Z) {
                self.annotations.undo();
            }
            if pressed(Key::Y) {
                self.annotations.redo();
            }
            if pressed(Key::Num0) {
                self.cfg.filters.zoom = 1.0;
            }
        }
    }

    fn toggle_reveal(&mut self) {
        self.reveal = self.reveal.is_none().then_some(0.0);
        if self.reveal.is_some() {
            self.loupe = false;
            self.focus_mask = FocusMask::default();
        }
    }

    fn toggle_focus_mask(&mut self) {
        let active = !self.focus_mask.active;
        self.focus_mask = FocusMask::default();
        if active {
            self.focus_mask.active = true;
            self.reveal = None;
            self.loupe = false;
            self.clear_selection();
            self.frozen_edits.corner_draft = None;
            self.notice = "Tracez le rectangle à laisser visible".into();
        }
    }

    fn visible_uv(&self) -> Rect {
        projection::zoomed(self.cfg.filters.zoom, self.zoom_center)
    }

    fn can_pan(&self) -> bool {
        self.cfg.filters.zoom > 1.0
            && !self.selecting
            && !self.annotations.enabled
            && self.reveal.is_none()
            && !self.focus_mask.selecting()
            && self.frozen_edits.corner_draft.is_none()
    }

    fn toggle_pane(&mut self, pane: Pane) {
        self.pane = (self.pane != Some(pane)).then_some(pane);
        self.last_pane = pane;
    }

    fn open_local_image(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "bmp", "webp"])
            .pick_file()
        {
            self.open_test(path);
        }
    }

    fn header(&mut self, ctx: &Context) {
        let collapsed = self.cfg.toolbar_collapsed;
        let open = ctx.animate_bool_with_time(egui::Id::new("barre-repliable"), !collapsed, 0.18);
        let controls = header_bar(ctx, collapsed, open, |ui| self.header_controls(ctx, ui));
        if self.updates.tick(ctx, self.cfg.auto_updates) {
            ctx.layer_painter(controls.settings.layer_id).circle_filled(
                controls.settings.rect.right_top() + egui::vec2(-3., 3.),
                4.,
                icons::ACCENT,
            );
        }
        if controls.settings.clicked() {
            self.settings_open = !self.settings_open;
        }
        if controls.chevron.clicked() {
            self.cfg.toolbar_collapsed = !collapsed;
            ctx.request_repaint();
        }
    }

    fn header_controls(&mut self, ctx: &Context, ui: &mut egui::Ui) {
        title_drag(ctx, brand(ui));
        ui.separator();
        let buttons = self.buttons_for(Bar::Top);
        let default = self.original_layout(Bar::Top);
        let width = ui.available_width();
        if !buttons.is_empty() && width > 0.0 {
            egui::ScrollArea::horizontal()
                .max_width(width)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for button in buttons {
                            if button.id == "photo" && default {
                                ui.separator();
                            }
                            self.toolbar_button(ctx, ui, button, 39.0);
                        }
                    });
                });
        }
        if let Some(frame) = &self.output {
            let (label, dot) = if self.frozen {
                ("Figée", Color32::from_rgb(241, 189, 112))
            } else if self.status.contains("Reconnexion") {
                ("Reconnexion", Color32::from_rgb(241, 189, 112))
            } else if self.wanted {
                ("Direct", Color32::from_rgb(78, 225, 179))
            } else {
                ("Image", icons::ACCENT)
            };
            let (w, h) = frame.original.dimensions();
            connection_badge(ui, label, &format!("{w} × {h}"), dot);
        }
        let free = ui.available_rect_before_wrap();
        if free.width() >= 4.0 && free.height() > 0.0 {
            let drag = ui.interact(
                free,
                ui.id().with("déplacement-fenêtre"),
                egui::Sense::click_and_drag(),
            );
            title_drag(ctx, drag);
        }
    }

    fn toggle_comparison(&mut self) {
        self.selecting = false;
        self.cfg.comparison = if self.cfg.comparison == Comparison::Amelioree {
            Comparison::Separateur
        } else {
            Comparison::Amelioree
        };
    }

    fn annotation_controls(&mut self, ctx: &Context) {
        if self.annotations.enabled {
            let buttons = self.buttons_for(Bar::Annotation);
            let default = self.original_layout(Bar::Annotation);
            annotation_column(ctx, self.cfg.toolbar_collapsed, |ui| {
                crate::annotations::toolbar_frame(ui, |ui| {
                    for (index, row) in buttons.chunks(2).enumerate() {
                        if default && index == 4 {
                            ui.separator();
                            self.annotations.controls(ui);
                        }
                        ui.horizontal(|ui| {
                            for &button in row {
                                self.toolbar_button(ctx, ui, button, 29.0);
                            }
                        });
                    }
                    if !default {
                        ui.separator();
                        self.annotations.controls(ui);
                    }
                });
            });
        }
    }

    fn window_controls(ctx: &Context, ui: &mut egui::Ui) {
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        for (symbol, label, command) in [
            ("×", "Fermer", egui::ViewportCommand::Close),
            (
                if maximized { "❐" } else { "□" },
                if maximized { "Restaurer" } else { "Agrandir" },
                egui::ViewportCommand::Maximized(!maximized),
            ),
            ("−", "Réduire", egui::ViewportCommand::Minimized(true)),
        ] {
            if ui
                .add_sized(
                    [30.0, 32.0],
                    egui::Button::new(egui::RichText::new(symbol).size(17.0)),
                )
                .on_hover_text(tr(label))
                .clicked()
            {
                ctx.send_viewport_cmd(command);
            }
        }
    }

    fn toast(&self, ctx: &Context) {
        let id = egui::Id::new("notification");
        let now = ctx.input(|i| i.time);
        let elapsed = ctx.data_mut(|data| {
            let (last, start) = data.get_temp_mut_or_insert_with(id, || (String::new(), now));
            if *last != self.notice {
                last.clone_from(&self.notice);
                *start = now;
            }
            now - *start
        });
        if self.notice.is_empty() || elapsed >= 3.0 {
            return;
        }
        ctx.request_repaint_after(Duration::from_secs_f64(3.0 - elapsed));
        egui::Area::new(id)
            .anchor(egui::Align2::LEFT_BOTTOM, [14.0, -14.0])
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                chrome(ctx, 10, 6).corner_radius(7).show(ui, |ui| {
                    ui.set_max_width((ctx.screen_rect().width() - 40.0).min(470.0));
                    ui.label(tr(&self.notice));
                });
            });
    }

    fn tools_sidebar(&mut self, ctx: &Context) {
        let collapsed = self.cfg.rail_collapsed;
        let mut anchor = None;
        tools_column(ctx, |ui| {
            chrome(ctx, 4, 5)
                .fill(backdrop_panel_fill(ctx))
                .corner_radius(19)
                .show(ui, |ui| {
                    ui.set_width(40.0);
                    ui.vertical_centered(|ui| {
                        use std::f32::consts::FRAC_PI_2;
                        let (angle, label) = if collapsed {
                            (FRAC_PI_2, "Afficher les outils")
                        } else {
                            (-FRAC_PI_2, "Replier les outils")
                        };
                        if icons::chevron(ui, angle, label).clicked() {
                            self.cfg.rail_collapsed = !collapsed;
                            if !collapsed {
                                self.frozen_edits.editor = None;
                                self.frozen_edits.corner_draft = None;
                            }
                        }
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let max_height = (ui.available_height() - 126.0).max(24.0);
                        let mut state =
                            egui::collapsing_header::CollapsingState::load_with_default_open(
                                ctx,
                                ui.id().with("outils-repliables"),
                                !collapsed,
                            );
                        state.set_open(!self.cfg.rail_collapsed);
                        state.show_body_unindented(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(max_height)
                                .scroll_bar_visibility(
                                    egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                )
                                .show(ui, |ui| {
                                    anchor = self.tools_actions(ctx, ui);
                                });
                            if anchor.is_none() && self.frozen && self.output.is_some() {
                                anchor = Some(self.frozen_chevron(ui).rect);
                            }
                            ui.separator();
                            zoom_control(ui, &mut self.cfg.filters.zoom, self.output.is_some());
                        });
                    });
                });
        });
        let show_frozen_tools = !self.cfg.rail_collapsed && !self.cfg.frozen_tools_collapsed;
        self.frozen_tools(ctx, anchor.filter(|_| show_frozen_tools));
    }

    fn buttons_for(&self, bar: Bar) -> Vec<ToolbarButton> {
        let catalogue = toolbar_catalogue();
        self.cfg
            .toolbars
            .iter()
            .filter(|entry| entry.bar == bar && entry.visible)
            .filter_map(|entry| {
                catalogue
                    .iter()
                    .find(|button| button.id == entry.id)
                    .copied()
            })
            .filter(|button| match button.action {
                Action::Frozen(FrozenTool::Math) => ocr::available(ocr::Mode::Formula),
                Action::Frozen(FrozenTool::Handwriting) => ocr::available(ocr::Mode::Handwriting),
                Action::Frozen(tool) => {
                    let model = tool.model();
                    model == crate::restoration::Model::Aucun || model.installed()
                }
                _ => true,
            })
            .collect()
    }

    fn original_layout(&self, bar: Bar) -> bool {
        self.cfg
            .toolbars
            .iter()
            .filter(|entry| entry.bar == bar && entry.visible)
            .map(|entry| entry.id.as_str())
            .eq(toolbar_catalogue()
                .iter()
                .filter(|button| button.home == bar && button.visible_by_default)
                .map(|button| button.id))
    }

    fn toolbar_button(
        &mut self,
        ctx: &Context,
        ui: &mut egui::Ui,
        button: ToolbarButton,
        side: f32,
    ) -> Option<Rect> {
        match button.action {
            Action::Standard(icon) => {
                let ready = self.output.is_some();
                let panel = match icon {
                    Icon::Phone => Some(Pane::Android),
                    Icon::Screen => Some(Pane::Source),
                    Icon::PhotoOptions => Some(Pane::Photo),
                    Icon::Ai => Some(Pane::Advanced),
                    Icon::ImageSettings => Some(Pane::Image),
                    _ => None,
                };
                let visual = if matches!(icon, Icon::Play) && self.wanted {
                    Icon::Stop
                } else {
                    icon
                };
                let ai_label;
                let label = match icon {
                    Icon::Play if self.wanted => "Arrêter la caméra",
                    Icon::Play => "Démarrer la caméra",
                    Icon::Camera => "Prendre une photo · F8",
                    Icon::Fullscreen => "Plein écran · F11",
                    Icon::Screen => "Caméra et résolution · F2",
                    Icon::PhotoOptions => "Options photo · F3",
                    Icon::Crop => "Capturer une zone · F4",
                    Icon::Compare => "Comparer à l’original · F6",
                    Icon::Ai => {
                        ai_label = QUALITY_MODES
                            .iter()
                            .find(|(id, _, _, _)| *id == self.cfg.profile)
                            .map_or_else(
                                || "Améliorer l’image · F9".into(),
                                |(_, title, _, _)| format!("MandaLens A.I. · {title} · F9"),
                            );
                        &ai_label
                    }
                    Icon::Reveal => "Cache progressif · F10",
                    Icon::Pause if self.frozen => "Reprendre le direct",
                    Icon::Pause => "Figer l’image",
                    _ => button.label,
                };
                let enabled = match icon {
                    Icon::Play => self.wanted || self.capture_start_blocker().is_none(),
                    Icon::Camera
                    | Icon::Crop
                    | Icon::Pause
                    | Icon::Rotate
                    | Icon::Compare
                    | Icon::Pen
                    | Icon::Loupe
                    | Icon::FocusMask
                    | Icon::Reveal => ready,
                    _ => true,
                };
                let selected = match icon {
                    Icon::Phone => self.pane == panel || (self.wanted && self.using_phone),
                    Icon::Crop => self.selecting,
                    Icon::Pause => self.frozen,
                    Icon::Compare => self.cfg.comparison != Comparison::Amelioree,
                    Icon::Pen => self.annotations.enabled,
                    Icon::Loupe => self.loupe,
                    Icon::FocusMask => self.focus_mask.active,
                    Icon::Reveal => self.reveal.is_some(),
                    Icon::Fullscreen => self.fullscreen,
                    _ => panel.is_some() && self.pane == panel,
                };
                let response = icons::button_sized(ui, visual, label, enabled, selected, side);
                if response.clicked() {
                    if let Some(panel) = panel {
                        self.toggle_pane(panel);
                    } else {
                        match icon {
                            Icon::Play => self.toggle_capture(),
                            Icon::Camera => self.save_capture(false),
                            Icon::Fullscreen => self.fullscreen(ctx),
                            Icon::Folder => self.open_local_image(),
                            Icon::Crop => self.start_selection(),
                            Icon::Pause => self.freeze_or_phone(),
                            Icon::Rotate => {
                                let angle = self.cfg.filters.rotation_angle();
                                self.cfg.filters.set_rotation_angle(angle + 90);
                                self.clear_selection();
                            }
                            Icon::Compare => self.toggle_comparison(),
                            Icon::Pen => {
                                self.clear_selection();
                                self.annotations.enabled = !self.annotations.enabled;
                            }
                            Icon::Loupe => {
                                self.loupe = !self.loupe;
                                if self.loupe {
                                    self.reveal = None;
                                    self.focus_mask = FocusMask::default();
                                }
                            }
                            Icon::FocusMask => self.toggle_focus_mask(),
                            Icon::Reveal => self.toggle_reveal(),
                            _ => {}
                        }
                    }
                }
                matches!(icon, Icon::Pause).then_some(response.rect)
            }
            Action::Frozen(tool) => {
                self.frozen_button(ui, tool, side);
                None
            }
            Action::Annotation(glyph) => {
                let clicked = ui
                    .add_enabled_ui(self.output.is_some(), |ui| {
                        self.annotations.command(ui, glyph, button.label)
                    })
                    .inner;
                if clicked && matches!(glyph, crate::annotations::Glyph::Tool(_)) {
                    self.clear_selection();
                }
                None
            }
        }
    }

    fn tools_actions(&mut self, ctx: &Context, ui: &mut egui::Ui) -> Option<Rect> {
        let mut pause = None;
        let default = self.original_layout(Bar::Left);
        for button in self.buttons_for(Bar::Left) {
            if default && matches!(button.id, "ai" | "loupe") {
                ui.separator();
            }
            if let Some(rect) = self.toolbar_button(ctx, ui, button, 39.0) {
                if ui.clip_rect().contains(rect.center()) {
                    pause = Some(rect);
                }
                if self.frozen && self.output.is_some() {
                    self.frozen_chevron(ui);
                }
            }
        }
        pause
    }

    fn frozen_chevron(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let angle = std::f32::consts::FRAC_PI_2;
        let (angle, label) = if self.cfg.frozen_tools_collapsed {
            (angle, "Déplier les outils de l’image figée")
        } else {
            (-angle, "Replier les outils de l’image figée")
        };
        let response = icons::chevron(ui, angle, label);
        if response.clicked() {
            self.cfg.frozen_tools_collapsed = !self.cfg.frozen_tools_collapsed;
            if self.cfg.frozen_tools_collapsed {
                self.frozen_edits.editor = None;
                self.frozen_edits.corner_draft = None;
            }
        }
        response
    }

    fn frozen_button(&mut self, ui: &mut egui::Ui, tool: FrozenTool, side: f32) {
        let &(_, _, icon, label) = FROZEN_TOOLS
            .iter()
            .find(|(_, choice, _, _)| *choice == tool)
            .expect("Outil figé référencé");
        let runtime_installed = crate::restoration::runtime_installed();
        let model = tool.model();
        let installed = match tool {
            FrozenTool::RegionRestore => crate::restoration::Model::HurrDeblur.installed(),
            FrozenTool::Math => ocr::available(ocr::Mode::Formula),
            FrozenTool::Handwriting => ocr::available(ocr::Mode::Handwriting),
            FrozenTool::Ocr => {
                ocr::available(ocr::Mode::Text) || ocr::available(ocr::Mode::Formula)
            }
            _ => model == crate::restoration::Model::Aucun || model.installed(),
        };
        let uses_ocr = matches!(
            tool,
            FrozenTool::Ocr | FrozenTool::Handwriting | FrozenTool::Math
        );
        let needs_runtime = uses_ocr
            || model != crate::restoration::Model::Aucun
            || tool == FrozenTool::RegionRestore;
        let unavailable = if !installed {
            Some(if uses_ocr {
                "Modèle absent du dossier ocr. Extrais le ZIP portable au complet."
            } else {
                "Modèle absent du dossier neural. Extrais le ZIP portable au complet."
            })
        } else if needs_runtime && !runtime_installed {
            Some("Moteur local absent. Extrais le ZIP portable au complet.")
        } else {
            None
        };
        let tooltip = unavailable.map(|reason| format!("{label} · {reason}"));
        let selected = self.frozen_edits.tool == Some(tool)
            || self.frozen_edits.editor == Some(tool)
            || (tool == FrozenTool::Straighten && self.frozen_edits.corners.is_some())
            || (tool == FrozenTool::Angle && self.frozen_edits.angle.is_some());
        let response = icons::button_sized(
            ui,
            icon,
            tooltip.as_deref().unwrap_or(label),
            self.frozen && self.output.is_some() && unavailable.is_none(),
            selected,
            side,
        );
        if self.frozen_edits.tool == Some(tool)
            && tool != FrozenTool::RegionUpscale
            && (self.pending || self.busy)
        {
            let spot = Rect::from_center_size(
                response.rect.right_top() + egui::vec2(-8.0, 8.0),
                egui::Vec2::splat(11.0),
            );
            egui::Spinner::new().color(icons::ACCENT).paint_at(ui, spot);
        }
        if response.clicked() {
            self.select_frozen_tool(tool, label);
        }
    }

    fn frozen_tools(&mut self, ctx: &Context, anchor: Option<Rect>) {
        let visible = self.frozen && self.output.is_some() && anchor.is_some();
        let id = egui::Id::new("palette-image-figee");
        let progress =
            ctx.animate_bool_with_time_and_easing(id, visible, 0.22, |t| 1.0 - (1.0 - t).powi(3));
        if visible {
            ctx.data_mut(|data| data.insert_temp(id, anchor));
        }
        let Some(anchor) = ctx.data(|data| data.get_temp::<Option<Rect>>(id)).flatten() else {
            return;
        };
        if progress <= 0.0 {
            return;
        }

        let buttons = self.buttons_for(Bar::Frozen);
        let default = self.original_layout(Bar::Frozen);
        let bounds = ctx.available_rect();
        let left = anchor.right() + 9.0;
        let rows = buttons.len().div_ceil(2);
        let height =
            (rows as f32 * 45.0 + 12.0).min(378.0_f32.min((bounds.height() - 10.0).max(1.0)));
        let top = anchor
            .top()
            .min(bounds.bottom() - height - 5.0)
            .max(bounds.top());
        let rail = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(left - 88.0 * (1.0 - progress), top))
            .interactable(visible)
            .show(ctx, |ui| {
                ui.set_clip_rect(
                    ui.clip_rect()
                        .intersect(Rect::from_min_max(Pos2::new(left - 2.0, top), bounds.max)),
                );
                ui.set_opacity(progress);
                chrome(ctx, 5, 5).corner_radius(15).show(ui, |ui| {
                    ui.set_max_width(91.0);
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 3.0);
                    egui::ScrollArea::vertical()
                        .max_height((height - 10.0).max(1.0))
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .show(ui, |ui| {
                            for (index, row) in buttons.chunks(2).enumerate() {
                                if default && index > 0 && index % 2 == 0 {
                                    ui.separator();
                                }
                                ui.horizontal(|ui| {
                                    for &button in row {
                                        self.toolbar_button(ctx, ui, button, 39.0);
                                    }
                                });
                            }
                        });
                });
            });
        if visible {
            if let Some(editor) = self.frozen_edits.editor {
                let origin = Pos2::new(rail.response.rect.right() + 7.0, top);
                self.frozen_editor(ctx, editor, origin);
            }
        }
    }

    fn select_frozen_tool(&mut self, tool: FrozenTool, label: &str) {
        self.return_text_document();
        self.frozen_edits.corner_draft = None;
        let old_editor = self.frozen_edits.editor.take();
        match tool {
            FrozenTool::Ocr => {
                self.pane = Some(Pane::Ocr);
                self.last_pane = Pane::Ocr;
            }
            FrozenTool::Handwriting => self.start_frozen_region(RegionAction::Handwriting),
            FrozenTool::Math => self.start_frozen_region(RegionAction::Formula),
            FrozenTool::RegionUpscale => self.start_frozen_region(RegionAction::Upscale),
            FrozenTool::RegionRestore => self.start_frozen_region(RegionAction::Restore),
            FrozenTool::Reset => {
                self.frozen_edits = FrozenEdits::default();
                self.render_frozen("Retouches annulées");
            }
            FrozenTool::Straighten | FrozenTool::Angle => {
                if old_editor == Some(tool) {
                    return;
                }
                self.frozen_edits.editor = Some(tool);
                if tool == FrozenTool::Straighten {
                    self.detect_frozen_page();
                }
            }
            _ => {
                let active = self.frozen_edits.tool != Some(tool);
                self.frozen_edits.tool = active.then_some(tool);
                if active {
                    self.render_frozen(&format!("{label} · calcul en cours…"));
                } else {
                    self.render_frozen("Effet retiré");
                }
            }
        }
    }

    fn render_frozen(&mut self, notice: &str) {
        self.clear_selection();
        self.cfg.comparison = Comparison::Amelioree;
        self.invalidate_render();
        self.pending = self.last.is_some();
        self.notice = notice.into();
    }

    fn invalidate_render(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.latest_generation.store(self.generation, Relaxed);
    }

    fn detect_frozen_page(&mut self) {
        let source = self
            .frozen_edits
            .region
            .as_ref()
            .or_else(|| self.last.as_ref().map(|(frame, _)| frame));
        if let Some(source) = source {
            let suggestion = crate::perspective::suggest(source);
            self.frozen_edits.corner_draft = Some(
                suggestion
                    .or(self.frozen_edits.corners)
                    .unwrap_or(crate::perspective::FRAME),
            );
            self.corner_preview = Some(self.ctx.load_texture(
                "Feuille avant redressement",
                preview_image(source, 2560),
                egui::TextureOptions::LINEAR,
            ));
            self.notice = if suggestion.is_some() {
                "Coins de la feuille proposés".into()
            } else {
                "Place les poignées sur les coins de la feuille".into()
            };
        }
    }

    fn frozen_editor(&mut self, ctx: &Context, tool: FrozenTool, origin: Pos2) {
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("reglage-image-figee"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(
                origin.x.min(screen.right() - 212.0).max(screen.left()),
                origin.y.min(screen.bottom() - 220.0).max(screen.top()),
            ))
            .show(ctx, |ui| {
                chrome(ctx, 12, 10).corner_radius(15).show(ui, |ui| {
                    ui.set_width(178.0);
                    if tool == FrozenTool::Angle {
                        control_label(ui, Icon::FrozenAngle, "Inclinaison");
                        let initial = self
                            .frozen_edits
                            .angle
                            .unwrap_or_else(|| self.cfg.filters.rotation_angle());
                        let mut angle = initial;
                        rotation_dial(ui, &mut angle);
                        if angle != initial {
                            self.frozen_edits.angle = Some(angle);
                            self.render_frozen("");
                        }
                        if tool_row(ui, Icon::FrozenAngle, "Tourner de 90°", true, false).clicked()
                        {
                            self.frozen_edits.angle = Some((angle + 90) % 360);
                            self.render_frozen("");
                        }
                    } else {
                        control_label(ui, Icon::FrozenStraighten, "Redresser la feuille");
                        if let Some(corners) = self.frozen_edits.corner_draft {
                            ui.label(tr("Vérifie les coins, puis applique."));
                            let apply =
                                icons::named_button(ui, Icon::FrozenStraighten, "Appliquer");
                            if ui
                                .add_enabled(crate::perspective::valid(corners), apply)
                                .clicked()
                            {
                                self.frozen_edits.corners = Some(corners);
                                self.frozen_edits.corner_draft = None;
                                self.corner_preview = None;
                                self.render_frozen("Feuille redressée");
                            }
                            if ui.button(tr("Annuler l’ajustement")).clicked() {
                                self.frozen_edits.corner_draft = None;
                                self.corner_preview = None;
                            }
                        } else {
                            if tool_row(ui, Icon::FrozenPolish, "Détecter et ajuster", true, false)
                                .clicked()
                            {
                                self.detect_frozen_page();
                            }
                        }
                    }
                    if self.frozen_edits.angle.is_some()
                        && tool == FrozenTool::Angle
                        && ui.button(tr("Reprendre l’angle d’origine")).clicked()
                    {
                        self.frozen_edits.angle = None;
                        self.render_frozen("");
                    }
                });
            });
    }

    fn sidebar(&mut self, ctx: &Context) {
        let open = self.pane.is_some();
        let progress = ctx.animate_bool_with_time_and_easing(
            egui::Id::new("tiroir-visibilite"),
            open,
            0.24,
            |t| t * t * (3.0 - 2.0 * t),
        );
        if progress <= 0.0 {
            return;
        }
        let mut workspace = ctx.available_rect();
        if self.cfg.toolbar_collapsed {
            workspace.min.y = (workspace.top() + COMPACT_COMMAND_HEIGHT).min(workspace.bottom());
        }
        let width = 362.0_f32.min(workspace.width() * 0.72);
        let height = workspace.height();
        let position = Pos2::new(workspace.right() - width * progress, workspace.top());
        egui::Area::new(egui::Id::new("tiroir-photo-source"))
            .fixed_pos(position)
            .constrain(false)
            .order(egui::Order::Foreground)
            .interactable(open)
            .default_size(egui::vec2(width, height))
            .show(ctx, |ui| {
                ui.set_clip_rect(workspace);
                let frame = chrome(ctx, 17, 15)
                    .corner_radius(16)
                    .shadow(egui::epaint::Shadow {
                        offset: [-5, 5],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(145),
                    });
                frame.show(ui, |ui| {
                    ui.set_width(width - 36.0);
                    ui.set_min_height(height - 32.0);
                    self.drawer_contents(ctx, ui, (height - 80.0).max(24.0));
                });
            });
    }

    fn drawer_contents(&mut self, ctx: &Context, ui: &mut egui::Ui, height: f32) {
        ui.horizontal(|ui| {
            icons::emblem(
                ui,
                match self.last_pane {
                    Pane::Source => Icon::Screen,
                    Pane::Android => Icon::Phone,
                    Pane::Photo => Icon::Camera,
                    Pane::Image => Icon::ImageSettings,
                    Pane::Advanced => Icon::Ai,
                    Pane::Ocr => Icon::TextWord,
                },
            );
            ui.heading(tr(match self.last_pane {
                Pane::Source => "Source vidéo",
                Pane::Android => "Téléphone Android",
                Pane::Photo => "Prise de photo",
                Pane::Image => "Ajuster l’image",
                Pane::Advanced => "Améliorer l’image",
                Pane::Ocr => "Lire et copier",
            }));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::chevron(
                    ui,
                    std::f32::consts::FRAC_PI_2,
                    "Replier le panneau · Échap",
                )
                .clicked()
                {
                    self.pane = None;
                }
            });
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(height)
            .id_salt(match self.last_pane {
                Pane::Source => "source",
                Pane::Android => "android",
                Pane::Photo => "photo",
                Pane::Image => "image",
                Pane::Advanced => "engine",
                Pane::Ocr => "ocr",
            })
            .show(ui, |ui| self.pane_content(ctx, ui, self.last_pane));
    }

    fn pane_content(&mut self, ctx: &Context, ui: &mut egui::Ui, pane: Pane) {
        match pane {
            Pane::Source => {
                self.source_options(ctx, ui);
                return;
            }
            Pane::Android => {
                self.android_options(ui);
                return;
            }
            Pane::Photo => {
                self.photo_options(ui);
                return;
            }
            Pane::Advanced => {
                self.quality_panel(ui);
                return;
            }
            Pane::Ocr => {
                self.ocr_panel(ui);
                return;
            }
            Pane::Image => {}
        }
        self.image_controls(ui, false);
    }

    fn image_controls(&mut self, ui: &mut egui::Ui, in_settings: bool) {
        if in_settings {
            let f = &mut self.cfg.filters;
            let defaults = Settings::default();
            control_card(ui, |ui| {
                adjustment(
                    ui,
                    "Luminosité",
                    &mut f.brightness,
                    -0.6..=0.65,
                    defaults.brightness,
                );
                ui.separator();
                adjustment(
                    ui,
                    "Contraste",
                    &mut f.contrast,
                    0.45..=2.1,
                    defaults.contrast,
                );
                ui.separator();
                adjustment(
                    ui,
                    "Réduction des ombres",
                    &mut f.shadows,
                    0.0..=1.0,
                    defaults.shadows,
                );
                ui.separator();
                adjustment(ui, "Netteté", &mut f.sharpen, 0.0..=2.0, defaults.sharpen);
            });
        } else {
            control_card(ui, |ui| {
                let f = &mut self.cfg.filters;
                percent_slider(ui, &mut f.brightness, -0.6..=0.65, "Luminosité");
                percent_slider(ui, &mut f.contrast, 0.45..=2.1, "Contraste");
                percent_slider(ui, &mut f.shadows, 0.0..=1.0, "Réduction des ombres");
                percent_slider(ui, &mut f.sharpen, 0.0..=2.0, "Netteté");
            });
        }
        if tool_row(
            ui,
            Icon::FrozenReset,
            "Réinitialiser les filtres",
            true,
            false,
        )
        .clicked()
        {
            self.samples.clear();
            self.burst = None;
            self.frozen_edits = FrozenEdits::default();
            change_quality_profile(&mut self.cfg, "original");
            self.cfg.filters.intensity = Settings::default().intensity;
        }
        ui.collapsing(tr("Profils"), |ui| self.profile_options(ui));
        ui.collapsing(tr("Réglages avancés"), |ui| self.image_details(ui));
    }

    fn image_details(&mut self, ui: &mut egui::Ui) {
        choices(
            ui,
            "mode-affichage",
            &mut self.cfg.comparison,
            [
                (Comparison::Amelioree, "Image améliorée"),
                (Comparison::Originale, "Image originale"),
                (Comparison::Juxtaposee, "Côte à côte"),
                (Comparison::Separateur, "Séparateur"),
            ],
        );
        slider(ui, &mut self.cfg.filters.zoom, 1.0..=5.0, "Zoom");
        let s = &mut self.cfg.filters;
        slider(ui, &mut s.highlight_recovery, 0.0..=1.0, "Hautes lumières");
        slider(ui, &mut s.clahe, 0.0..=1.0, "Contraste local");
        slider(ui, &mut s.gamma, 0.4..=2.6, "Gamma");
        choices(
            ui,
            "bruit",
            &mut s.noise,
            [
                (Noise::Aucun, "Sans réduction du bruit"),
                (Noise::Median, "Médian"),
                (Noise::Gaussien, "Gaussien"),
                (Noise::Bilateral, "Bilatéral"),
            ],
        );
        ui.checkbox(&mut s.automatic, tr("Optimisation continue"));
        ui.add_enabled_ui(s.automatic || s.levels || s.white_balance, |ui| {
            ui.checkbox(&mut s.locked, tr("Verrouiller les réglages automatiques"));
        });
        ui.collapsing(tr("Réglages experts"), |ui| {
            ui.checkbox(&mut s.levels, tr("Niveaux automatiques"));
            ui.checkbox(&mut s.white_balance, tr("Balance des blancs automatique"));
            slider(ui, &mut s.temperature, -1.0..=1.0, "Température");
            slider(ui, &mut s.tint, -1.0..=1.0, "Teinte");
            slider(ui, &mut s.saturation, 0.0..=2.0, "Saturation");
            ui.checkbox(&mut s.grayscale, tr("Niveaux de gris"));
            ui.checkbox(&mut s.invert, tr("Inverser les couleurs"));
            slider(ui, &mut s.clip, 1.0..=8.0, "Limite CLAHE");
            ui.add(egui::Slider::new(&mut s.tile, 16..=256).text(tr("Taille des régions")));
            slider(ui, &mut s.radius, 0.4..=5.0, "Rayon de netteté");
            slider(ui, &mut s.edge, 0.0..=16.0, "Seuil de netteté");
            choices(
                ui,
                "seuil",
                &mut s.threshold,
                [
                    (Threshold::Aucun, "Sans seuillage"),
                    (Threshold::Moyenne, "Moyenne locale"),
                    (Threshold::Gaussien, "Gaussien adaptatif"),
                    (Threshold::Sauvola, "Sauvola"),
                    (Threshold::Otsu, "Otsu"),
                    (Threshold::Bradley, "Bradley-Roth"),
                    (Threshold::Niblack, "Niblack"),
                ],
            );
            ui.add(egui::Slider::new(&mut s.window, 3..=151).text(tr("Fenêtre locale")));
            slider(ui, &mut s.sensitivity, 0.0..=28.0, "Sensibilité");
            slider(ui, &mut s.binary_mix, 0.0..=1.0, "Mélange du seuillage");
            choices(
                ui,
                "agrandissement",
                &mut s.upscale,
                [
                    (1.0, "Taille native"),
                    (1.5, "×1,5"),
                    (2.0, "×2"),
                    (4.0, "×4"),
                ],
            );
            ui.checkbox(&mut s.lanczos, tr("Interpolation Lanczos"));
        });
        ui.collapsing(tr("Perspective"), |ui| {
        let s = &mut self.cfg.filters;
        ui.checkbox(&mut s.perspective,tr("Redresser la feuille"));
        if ui.add_enabled(self.last.is_some(),egui::Button::new(tr("Détecter les coins et les verrouiller")))
            .on_hover_text(tr("Cherche une feuille claire sur un fond plus sombre. Les coins restent fixes après la détection.")).clicked() {
            if let Some(corners) = self.last.as_ref().and_then(|(input,_)|crate::perspective::detect(input)) {
                s.corners = corners;
                s.perspective = true;
            } else { self.notice = "Aucun contour de feuille suffisamment net".into(); }
        }
        for (i,name) in ["Haut gauche","Haut droit","Bas droit","Bas gauche"].into_iter().enumerate() {
            ui.label(tr(name));
            slider(ui,&mut s.corners[i][0],0.0..=1.0,"Horizontal");
            slider(ui,&mut s.corners[i][1],0.0..=1.0,"Vertical");
        }
        if !crate::perspective::valid(s.corners) { ui.label(tr("Les coins doivent former un quadrilatère convexe.")); }
        if ui.button(tr("Réinitialiser les coins")).clicked() { s.corners = crate::perspective::FRAME; }
    });
    }

    fn profile_options(&mut self, ui: &mut egui::Ui) {
        self.profile_rows(
            ui,
            &[
                ("original", Icon::Compare),
                ("crayon", Icon::Pen),
                ("imprime", Icon::TextWord),
            ],
        );
        ui.add_space(8.0);
        ui.collapsing(tr("Autres profils"), |ui| {
            ui.label(tr("Documents"));
            self.profile_rows(
                ui,
                &[
                    ("copie", Icon::Document),
                    ("manuel", Icon::Document),
                    ("noir-et-blanc", Icon::Compare),
                    ("mandapaper", Icon::TextWord),
                ],
            );
            ui.label(tr("Éclairage et détail"));
            self.profile_rows(
                ui,
                &[
                    ("automatique", Icon::Engine),
                    ("faible-luminosite", Icon::Live),
                    ("eclairage-difficile", Icon::Sliders),
                    ("accessibilite", Icon::Resolution),
                ],
            );
            ui.label(tr("Activités"));
            self.profile_rows(ui, &[("geometrie", Icon::Crop), ("sciences", Icon::Camera)]);
        });
        ui.collapsing(tr("Mes profils"), |ui| self.custom(ui));
    }

    fn profile_rows(&mut self, ui: &mut egui::Ui, rows: &[(&str, Icon)]) {
        for &(id, icon) in rows {
            if let Some((_, name)) = pipeline::PROFILES.iter().find(|(key, _)| *key == id) {
                if tool_row(ui, icon, name, true, self.cfg.profile == id).clicked() {
                    self.set_profile(id);
                }
            }
        }
    }

    fn quality_panel(&mut self, ui: &mut egui::Ui) {
        for (id, title, caption, icon) in QUALITY_MODES {
            let response = icons::mode_card(ui, icon, title, caption, self.cfg.profile == id);
            if response.clicked() {
                self.return_text_document();
                self.held = None;
                self.samples.clear();
                self.burst = None;
                self.invalidate_render();
                change_quality_profile(&mut self.cfg, id);
                self.frozen_edits = FrozenEdits::default();
                match self.cfg.profile.as_str() {
                    "hd-ultra" => self.start_ultra_capture(),
                    "original" => {
                        if self.notice.starts_with("Ultra HD ·") {
                            self.notice.clear();
                        }
                        self.pending = self.last.is_some();
                    }
                    _ => {
                        self.frozen = false;
                        self.pending = self.last.is_some();
                    }
                }
            }
            ui.add_space(4.);
        }
        if QUALITY_MODES.iter().any(|mode| mode.0 == self.cfg.profile) {
            percent_slider(ui, &mut self.cfg.filters.intensity, 0..=100, "Intensité");
        }
        if self.cfg.filters.student_paper && !self.cfg.filters.classic_paper {
            ui.checkbox(
                &mut self.cfg.filters.auto_document,
                tr("Recadrer la feuille automatiquement"),
            )
            .on_hover_text(tr(
                "Posez la feuille entière sur un fond mat et plus sombre.",
            ));
            if self.cfg.filters.auto_document
                && self.output.as_ref().is_some_and(|out| out.page_cropped)
            {
                ui.small(tr("Feuille recadrée et redressée"));
            }
        }
        if self.cfg.profile == "hd-paper" {
            ui.collapsing(tr("Type de copie"), |ui| {
                let f = &mut self.cfg.filters;
                let old = f.paper_style;
                choices(
                    ui,
                    "type-copie",
                    &mut f.paper_style,
                    [
                        (0, "Cahier"),
                        (1, "Contrôle"),
                        (2, "Mathématiques"),
                        (3, "Lecture maximale"),
                    ],
                );
                if old != f.paper_style {
                    let (grid, frames, sharp) = match f.paper_style {
                        1 => (0, 4, 0.18),
                        2 => (30, 8, 0.),
                        3 => (15, 16, 0.20),
                        _ => (20, 4, 0.),
                    };
                    f.grid_strength = grid;
                    f.fusion_frames = frames;
                    f.sharpen = sharp;
                }
                percent_slider(ui, &mut f.grid_strength, 0..=100, "Visibilité des carreaux");
            });
        }
        if self.cfg.profile == "hd-ultra" {
            let mut n = self
                .cfg
                .burst_size
                .filter(|v| matches!(v, 4 | 8 | 16 | 32))
                .unwrap_or(8);
            choices(
                ui,
                "serie-uhd",
                &mut n,
                [
                    (4, "Rapide · 4 vues"),
                    (8, "Haute qualité · 8 vues"),
                    (16, "Haute qualité · 16 vues"),
                    (32, "Qualité maximale · 32 vues"),
                ],
            );
            self.cfg.burst_size = Some(n);
            if let Some(burst) = &mut self.burst {
                burst.target = n;
                self.cfg.filters.fusion_frames = n;
                let count = self
                    .output
                    .as_ref()
                    .filter(|output| output.generation == self.generation)
                    .map_or(0, |output| output.observations);
                ui.label(format!("Acquisition · {count} / {n} vues stables"));
                if ui.button(tr("Annuler la série")).clicked() {
                    self.burst = None;
                    self.samples.clear();
                    self.cfg.filters.fusion_frames = 0;
                }
            } else if (self.frozen || self.test.is_some() || !self.wanted) && self.last.is_some() {
                if self.pending || self.busy {
                    ui.label(tr("Traitement Ultra HD en cours…"));
                } else if let Some(frame) = &self.output {
                    let (w, h) = frame.output.dimensions();
                    let count = frame.observations;
                    let noun = if count == 1 { "vue" } else { "vues" };
                    ui.strong(format!("{w} × {h} · {count} {noun}"));
                    if let Some(message) = &frame.model {
                        ui.small(tr(message));
                    }
                }
                if self.wanted && ui.button(tr("Nouvelle série")).clicked() {
                    self.frozen = false;
                    self.start_ultra_capture();
                }
            } else if self.wanted {
                if ui.button(tr("Lancer Ultra HD")).clicked() {
                    self.start_ultra_capture();
                }
            } else {
                ui.small(tr("Démarrez la caméra ou ouvrez une image."));
            }
        }
        let compare = icons::named_button(ui, Icon::Compare, "Comparer avec l’original")
            .selected(self.cfg.comparison != Comparison::Amelioree);
        if ui.add(compare).clicked() {
            self.toggle_comparison();
        }
        ui.collapsing(tr("Expert"), |ui| {
            self.neural_options(ui);
            self.advanced_options(ui);
        });
    }

    fn neural_options(&mut self, ui: &mut egui::Ui) {
        ui.collapsing(tr("Netteté et résolution IA"), |ui| {
            use crate::{restoration::Model as Restore, sr::Model as Sr};
            control_label(ui, Icon::Resolution, "Agrandir l’image");
            let f = &mut self.cfg.filters;
            let previous = f.neural_model;
            choices(
                ui,
                "quality-super-resolution",
                &mut f.neural_model,
                [
                    (Sr::Aucun, "Taille d’origine"),
                    (Sr::Fsrcnn, "FSRCNN ×2 · rapide"),
                    (Sr::EspcnX2, "ESPCN ×2 · détails fins"),
                    (Sr::Span, "SPAN ×2 · image figée"),
                ],
            );
            if f.neural_model != previous {
                f.neural = false;
                f.neural_live = matches!(f.neural_model, Sr::Fsrcnn | Sr::EspcnX2);
                f.output_height = 0;
                f.upscale = 1.0;
                f.threshold = Threshold::Aucun;
            }
            if matches!(f.neural_model, Sr::Fsrcnn | Sr::EspcnX2) {
                ui.checkbox(&mut f.neural_live, tr("Essayer en direct"));
            }
            let model = f.restoration;
            for (option, icon, label, tooltip) in [
                (
                    Restore::HurrDeblur,
                    Icon::Fusion,
                    "Déflouter les traits",
                    "HurrDeBlur · image figée",
                ),
                (
                    Restore::DocumentDenoise,
                    Icon::Document,
                    "Nettoyer le papier",
                    "Document Denoising BC16 · image figée",
                ),
                (
                    Restore::UvDoc,
                    Icon::Crop,
                    "Aplatir une page courbée",
                    "UVDoc · image figée",
                ),
            ] {
                if option.installed()
                    && tool_row(ui, icon, label, true, model == option)
                        .on_hover_text(tr(tooltip))
                        .clicked()
                {
                    self.cfg.filters.restoration = if model == option {
                        Restore::Aucun
                    } else {
                        option
                    };
                    self.apply_simple_image();
                }
            }
            if self.cfg.filters.neural_model == Sr::Span && !Restore::Span.installed() {
                ui.small(tr("Modèle SPAN absent du dossier neural."));
            }
            if self.cfg.filters.neural_model == Sr::Span
                && self.wanted
                && !self.frozen
                && tool_row(
                    ui,
                    Icon::Pause,
                    "Figer et agrandir",
                    self.last.is_some(),
                    false,
                )
                .clicked()
            {
                self.freeze();
            }
            if let Some(status) = self
                .output
                .as_ref()
                .and_then(|frame| frame.model.as_deref())
            {
                ui.small(tr(status));
            }
        });
    }

    fn advanced_options(&mut self, ui: &mut egui::Ui) {
        use crate::{restoration::Model as Restore, sr::Model as SuperResolution};
        let mut restore = self.cfg.filters.restoration;
        let mut large = self.cfg.filters.neural_model;
        if self.cfg.filters.neural && large == SuperResolution::Aucun {
            large = SuperResolution::Fsrcnn;
        }
        let choice_before = (restore, large);
        ui.add_space(10.0);
        egui::Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .corner_radius(13)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    icons::emblem(
                        ui,
                        if restore.is_text() {
                            Icon::TextWord
                        } else {
                            Icon::Document
                        },
                    );
                    ui.label(
                        egui::RichText::new(tr("Restaurer l’image"))
                            .size(16.0)
                            .strong(),
                    );
                });
                ui.add_space(3.0);
                choices(
                    ui,
                    "restaurer-simple",
                    &mut restore,
                    [
                        (Restore::Aucun, "Sans restauration"),
                        (Restore::NafNet, "Enlever le bruit"),
                        (Restore::NafDeblur, "Enlever le flou"),
                        (Restore::HurrDeblur, "Déflouter les traits"),
                        (Restore::FseNet, "Éclaircir le papier"),
                        (Restore::DocumentDenoise, "Nettoyer le papier"),
                        (Restore::UvDoc, "Aplatir une page courbée"),
                        (Restore::FastDvdNet, "Nettoyer la vidéo"),
                        (Restore::TextGestalt, "Rendre un mot plus lisible"),
                        (Restore::Tsrn, "Rendre un mot plus lisible · TSRN"),
                    ]
                    .into_iter()
                    .filter(|(model, _)| *model == Restore::Aucun || model.installed()),
                );
            });
        ui.add_space(8.0);
        egui::Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .corner_radius(13)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    icons::emblem(ui, Icon::Resolution);
                    ui.label(
                        egui::RichText::new(tr("Augmenter la résolution"))
                            .size(16.0)
                            .strong(),
                    );
                });
                ui.add_space(3.0);
                choices(
                    ui,
                    "resolution-simple",
                    &mut large,
                    [
                        (SuperResolution::Aucun, "Taille d’origine"),
                        (SuperResolution::Fsrcnn, "FSRCNN ×2 · rapide"),
                        (SuperResolution::EspcnX2, "ESPCN ×2 · détails fins"),
                        (SuperResolution::Span, "SPAN ×2 · image figée"),
                        (SuperResolution::Espcn, "Trois fois plus grande · IA"),
                        (SuperResolution::RealEsrgan, "Quatre fois plus grande · IA"),
                    ]
                    .into_iter()
                    .filter(|(model, _)| {
                        *model != SuperResolution::RealEsrgan || crate::realesrgan::available()
                    }),
                );
            });
        if (restore, large) != choice_before {
            if restore == Restore::FastDvdNet && large != SuperResolution::Aucun {
                if choice_before.0 != Restore::FastDvdNet {
                    large = SuperResolution::Aucun;
                } else {
                    restore = Restore::HurrDeblur;
                }
            }
            self.set_simple_image_options(restore, large);
        }
        if restore != Restore::Aucun && !restore.installed() {
            ui.label(tr(
                "Modèle absent. Lance MandaLens depuis le dossier du ZIP entièrement décompressé.",
            ));
        }
        ui.add_space(10.0);
        let width = ui.available_width();
        let idle = !self.busy || (self.wanted && !self.frozen);
        let both_default = restore == Restore::Aucun && large == SuperResolution::Aucun;
        if self.last.is_none() {
            if ui
                .add_sized([width, 37.0], primary("Ouvrir une image"))
                .clicked()
            {
                self.open_local_image();
            }
        } else {
            let label = if restore.is_text() {
                "Choisir le mot à lire"
            } else if both_default {
                "Restaurer et agrandir"
            } else if self.wanted && !self.frozen && restore != Restore::FastDvdNet {
                "Figer et appliquer"
            } else {
                "Appliquer"
            };
            let clicked = ui
                .add_enabled_ui(idle, |ui| {
                    ui.add_sized([width, 37.0], primary(label)).clicked()
                })
                .inner;
            if clicked {
                if both_default {
                    self.set_simple_image_options(Restore::HurrDeblur, SuperResolution::Span);
                } else {
                    self.set_simple_image_options(restore, large);
                }
                self.apply_simple_image();
            }
            let copy = ui
                .add_enabled_ui(idle, |ui| {
                    ui.add_sized([width, 32.0], egui::Button::new(tr("Copie d’élève")))
                        .clicked()
                })
                .inner;
            if copy {
                self.apply_student_paper();
            }
        }
        ui.horizontal_wrapped(|ui| {
            if self.text_base.is_some() && ui.button(tr("Retour au document")).clicked() {
                self.return_text_document();
            }
            if self.frozen && self.wanted && ui.button(tr("Reprendre le direct")).clicked() {
                self.freeze();
            }
            if self.after.is_some() {
                let original = self.cfg.comparison == Comparison::Originale;
                if ui
                    .selectable_label(
                        original,
                        if original {
                            "Voir le résultat"
                        } else {
                            "Voir l’original"
                        },
                    )
                    .clicked()
                {
                    self.cfg.comparison = if original {
                        Comparison::Amelioree
                    } else {
                        Comparison::Originale
                    };
                }
            }
        });
        if let Some(result) = &self.output {
            ui.add_space(4.0);
            if (self.busy || self.pending)
                && (!self.wanted || self.frozen)
                && (restore != Restore::Aucun || large != SuperResolution::Aucun)
            {
                ui.label(tr("Calcul en cours…"));
            } else {
                let (w, h) = result.original.dimensions();
                let (out_w, out_h) = result.output.dimensions();
                if result.restored {
                    ui.colored_label(icons::ACCENT, "Restauration IA appliquée");
                }
                if result.student_paper {
                    ui.colored_label(
                        icons::ACCENT,
                        "Papier éclairci · carreaux et traits préservés",
                    );
                }
                if result.upscaled {
                    ui.colored_label(
                        icons::ACCENT,
                        format!("Agrandissement IA · {w} × {h} → {out_w} × {out_h}"),
                    );
                } else {
                    ui.label(format!("{} · {out_w} × {out_h}", tr("Image affichée")));
                }
                if let Some(status) = &result.model {
                    ui.label(egui::RichText::new(tr(status)).small().weak());
                }
            }
        }
        ui.add_space(6.0);
        egui::CollapsingHeader::new(tr("Réglages avancés"))
            .id_salt("image-expert-v14")
            .show(ui, |ui| {
                self.expert_options(ui);
            });
    }

    fn set_simple_image_options(
        &mut self,
        restore: crate::restoration::Model,
        large: crate::sr::Model,
    ) {
        let settings = &mut self.cfg.filters;
        settings.restoration = restore;
        settings.student_paper = restore == crate::restoration::Model::FseNet;
        settings.neural_model = large;
        settings.neural = false;
        if restore != crate::restoration::Model::Aucun || large != crate::sr::Model::Aucun {
            settings.engine_mode = crate::engine::Mode::Manuel;
            settings.threshold = Threshold::Aucun;
        }
        if large != crate::sr::Model::Aucun {
            settings.upscale = 1.0;
            settings.output_height = 0;
        }
        self.cfg.profile.clear();
    }

    fn apply_student_paper(&mut self) {
        use crate::restoration::Model;
        self.return_text_document();
        let old = &self.cfg.filters;
        self.cfg.filters = Settings {
            student_paper: true,
            restoration: if Model::FseNet.installed() {
                Model::FseNet
            } else {
                Model::Aucun
            },
            sharpen: 0.25,
            anti_flicker: old.anti_flicker,
            rotation: old.rotation,
            rotation_degrees: old.rotation_degrees,
            perspective: old.perspective,
            corners: old.corners,
            zoom: old.zoom,
            ..Settings::default()
        };
        self.cfg.profile = "copie-lisible".into();
        self.apply_simple_image();
    }

    fn apply_simple_image(&mut self) {
        let restore = restoration_model(&self.cfg.filters);
        if restore.is_text() && self.output.is_some() {
            self.start_text_region();
            return;
        }
        self.cfg.comparison = Comparison::Amelioree;
        if self.wanted && !self.frozen && restore != crate::restoration::Model::FastDvdNet {
            self.freeze();
        }
        self.pending = self.last.is_some();
    }
    fn expert_options(&mut self, ui: &mut egui::Ui) {
        use crate::engine::Mode;
        let settings = &mut self.cfg.filters;
        ui.label(tr("Ajustement automatique"));
        choices(
            ui,
            "engine-auto",
            &mut settings.engine_mode,
            [
                (Mode::Manuel, "Manuel"),
                (Mode::Eco, "Éco"),
                (Mode::Equilibre, "Équilibré"),
                (Mode::Qualite, "Qualité"),
                (Mode::Fidelite, "Fidélité pédagogique"),
            ],
        );
        ui.horizontal(|ui| {
            icons::emblem(ui, Icon::Fusion);
            ui.label(tr("Stabiliser le bruit en vidéo"));
        });
        slider(ui, &mut settings.temporal, 0.0..=1.0, "Intensité");
        ui.separator();
        use crate::restoration::Model as Restore;
        ui.add_enabled_ui(settings.engine_mode != Mode::Fidelite, |ui| {
            ui.label(tr("Restauration neuronale"));
            choices(
                ui,
                "restoration",
                &mut settings.restoration,
                [
                    (Restore::Aucun, Restore::Aucun.name()),
                    (Restore::NafNet, Restore::NafNet.name()),
                    (Restore::NafDeblur, Restore::NafDeblur.name()),
                    (Restore::HurrDeblur, Restore::HurrDeblur.name()),
                    (Restore::FastDvdNet, Restore::FastDvdNet.name()),
                    (Restore::FseNet, Restore::FseNet.name()),
                    (Restore::DocumentDenoise, Restore::DocumentDenoise.name()),
                    (Restore::UvDoc, Restore::UvDoc.name()),
                    (Restore::Tsrn, Restore::Tsrn.name()),
                    (Restore::TextGestalt, Restore::TextGestalt.name()),
                ]
                .into_iter()
                .filter(|(model, _)| *model == Restore::Aucun || model.installed()),
            );
            if settings.restoration != Restore::Aucun && !settings.restoration.installed() {
                ui.label(tr(
                    "Graphe absent du dossier neural. Voir le guide des modèles.",
                ));
            }
        });
        ui.separator();
        ui.label(tr("Taille de l’image enregistrée"));
        let old_size = settings.output_height;
        choices(
            ui,
            "output-resolution",
            &mut settings.output_height,
            [
                (0, "Taille actuelle"),
                (1080, "1080p"),
                (1440, "1440p"),
                (2160, "2160p / UHD"),
            ],
        );
        if settings.output_height != old_size && settings.output_height != 0 {
            settings.neural = false;
            settings.neural_model = crate::sr::Model::Aucun;
        }
        ui.label(tr("Agrandissement par IA"));
        ui.add_enabled_ui(settings.engine_mode != Mode::Fidelite, |ui| {
            let mut model = neural_model(settings);
            let previous = model;
            choices(
                ui,
                "neural-model",
                &mut model,
                [
                    (crate::sr::Model::Aucun, crate::sr::Model::Aucun.name()),
                    (crate::sr::Model::Fsrcnn, crate::sr::Model::Fsrcnn.name()),
                    (crate::sr::Model::Espcn, crate::sr::Model::Espcn.name()),
                    (crate::sr::Model::EspcnX2, crate::sr::Model::EspcnX2.name()),
                    (crate::sr::Model::Span, crate::sr::Model::Span.name()),
                    (
                        crate::sr::Model::RealEsrgan,
                        crate::sr::Model::RealEsrgan.name(),
                    ),
                ],
            );
            if model != previous {
                settings.neural = false;
                settings.neural_model = model;
                if model != crate::sr::Model::Aucun {
                    settings.output_height = 0;
                    settings.threshold = Threshold::Aucun;
                    settings.upscale = 1.0;
                }
            }
            if matches!(
                model,
                crate::sr::Model::Fsrcnn | crate::sr::Model::Espcn | crate::sr::Model::EspcnX2
            ) {
                ui.checkbox(&mut settings.neural_live, tr("Essayer en direct"));
                ui.label(format!(
                    "CPU · {} pixels max. en direct · plafond GPU supérieur",
                    model.pixel_limit(false)
                ));
            } else if model == crate::sr::Model::RealEsrgan {
                ui.label(if crate::realesrgan::available() {
                    "Vulkan · image figée ou locale"
                } else {
                    "Pack Vulkan absent · placer la version officielle dans models/realesrgan"
                });
            }
        });
        if restoration_model(&self.cfg.filters).is_text()
            && self.output.is_some()
            && ui.button(tr("Restaurer une zone de texte")).clicked()
        {
            self.start_text_region();
        }
        if self.text_base.is_some() && ui.button(tr("Retour au document")).clicked() {
            self.return_text_document();
        }
        if let Some(output) = &self.output {
            ui.separator();
            let a = output.analysis;
            ui.label(format!(
                "Luminance {} · dynamique {}–{}",
                a.mean, a.low, a.high
            ));
            ui.label(format!(
                "Écrêtage {:.1} % · gradient moyen {:.1} · bruit estimé {:.2}",
                a.clipped * 100.0,
                a.detail,
                a.noise
            ));
            ui.label(format!(
                "Traitement {:.1} ms",
                output.time.as_secs_f64() * 1000.0
            ));
            if let Some(model) = &output.model {
                ui.label(model);
            }
        }
    }

    fn start_text_region(&mut self) {
        if self.wanted && !self.frozen {
            self.freeze();
        }
        self.clear_selection();
        self.selecting = true;
        self.selecting_text = true;
        self.annotations.enabled = false;
        self.cfg.comparison = Comparison::Originale;
        self.pane = None;
        self.notice = "Trace une zone serrée autour d’un mot".into();
    }

    fn restore_text_region(&mut self) {
        let (Some(rect), Some(frame)) = (self.selection, self.output.as_ref()) else {
            return;
        };
        let rect = sub_rect(self.visible_uv(), rect);
        let (w, h) = frame.original.dimensions();
        let x = (rect.min.x * w as f32).floor() as u32;
        let y = (rect.min.y * h as f32).floor() as u32;
        let width = ((rect.max.x * w as f32).ceil() as u32)
            .min(w)
            .saturating_sub(x);
        let height = ((rect.max.y * h as f32).ceil() as u32)
            .min(h)
            .saturating_sub(y);
        if height < 4 || width < height.saturating_mul(2) {
            self.notice = "Sélectionne un mot horizontal".into();
            self.cfg.comparison = Comparison::Amelioree;
            return;
        }
        let crop = image::imageops::crop_imm(&*frame.original, x, y, width, height).to_image();
        if self.text_base.is_none() {
            self.text_base = Some(Arc::clone(&frame.original));
        }
        self.invalidate_render();
        self.last = Some((Arc::new(crop), Instant::now()));
        self.pending = true;
        self.cfg.comparison = Comparison::Amelioree;
        self.pane = Some(Pane::Advanced);
        self.last_pane = Pane::Advanced;
    }

    fn return_text_document(&mut self) {
        if let Some(source) = self.text_base.take() {
            self.invalidate_render();
            self.last = Some((source, Instant::now()));
            self.pending = true;
        }
    }
    fn custom(&mut self, ui: &mut egui::Ui) {
        for (name, settings) in &self.cfg.custom {
            if ui
                .selectable_label(self.cfg.profile == format!("personnel/{name}"), name)
                .clicked()
            {
                self.cfg.profile = format!("personnel/{name}");
                self.cfg.filters = settings.clone();
                self.profile_name = name.clone();
            }
        }
        ui.text_edit_singleline(&mut self.profile_name)
            .on_hover_text(tr("Nom du profil"));
        let name = self.profile_name.trim().to_owned();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!name.is_empty(), egui::Button::new(tr("Enregistrer")))
                .clicked()
            {
                self.cfg
                    .custom
                    .insert(name.clone(), self.cfg.filters.clone());
                self.cfg.profile = format!("personnel/{name}");
            }
            if let Some(old) = self.cfg.profile.strip_prefix("personnel/") {
                if ui
                    .add_enabled(
                        !name.is_empty() && old != name && !self.cfg.custom.contains_key(&name),
                        egui::Button::new(tr("Renommer")),
                    )
                    .clicked()
                {
                    if let Some(settings) = self.cfg.custom.remove(old) {
                        self.cfg.custom.insert(name.clone(), settings);
                        self.cfg.profile = format!("personnel/{name}");
                    }
                }
            }
            if ui.button(tr("Exporter")).clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("Profil JSON", &["json"])
                    .set_file_name("profil-mandalens.json")
                    .save_file()
                {
                    let exported = serde_json::to_vec_pretty(&self.cfg.filters)
                        .map_err(|e| e.to_string())
                        .and_then(|json| std::fs::write(file, json).map_err(|e| e.to_string()));
                    if let Err(error) = exported {
                        self.notice = error;
                    }
                }
            }
            if ui.button(tr("Importer")).clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("Profil JSON", &["json"])
                    .pick_file()
                {
                    let imported =
                        std::fs::read(&file)
                            .map_err(|e| e.to_string())
                            .and_then(|bytes| {
                                serde_json::from_slice::<Settings>(&bytes)
                                    .map_err(|e| e.to_string())
                            });
                    match imported {
                        Ok(settings) => {
                            let name = file
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                            self.cfg.custom.insert(name.clone(), settings.clone());
                            self.cfg.profile = format!("personnel/{name}");
                            let anti_flicker = self.cfg.filters.anti_flicker;
                            self.cfg.filters = settings;
                            self.cfg.filters.anti_flicker = anti_flicker;
                            self.profile_name = name;
                        }
                        Err(error) => self.notice = error,
                    }
                }
            }
        });
    }

    fn settings(&mut self, ctx: &Context) {
        if std::mem::take(&mut self.diagnostic) {
            self.settings_page = SettingsPage::System;
            self.settings_open = true;
        }
        if !self.settings_open {
            return;
        }
        let mut open = true;
        let size = (ctx.screen_rect().size() - egui::vec2(48.0, 76.0))
            .min(egui::vec2(960.0, 610.0))
            .max(egui::vec2(260.0, 180.0));
        egui::Window::new(tr("Paramètres de MandaLens"))
            .id(egui::Id::new("mandalens-settings-hub"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .collapsible(false)
            .fixed_size(size)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                // Intrinsic widths of individual pages must never resize the dialog.
                let (_, bounds) = ui.allocate_space(size);
                let mut shell = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
                shell.shrink_clip_rect(bounds);
                let ui = &mut shell;
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                ui.spacing_mut().button_padding = egui::vec2(9.0, 6.0);
                ui.spacing_mut().interact_size.y = 34.0;
                for (style, size) in [
                    (egui::TextStyle::Small, 13.0),
                    (egui::TextStyle::Body, 15.0),
                    (egui::TextStyle::Button, 15.0),
                ] {
                    ui.style_mut()
                        .text_styles
                        .insert(style, egui::FontId::proportional(size));
                }
                settings_navigation(ui, &mut self.settings_page);
                let body = ui
                    .available_rect_before_wrap()
                    .shrink2(egui::vec2(15.0, 7.0));
                let mut detail = ui.new_child(egui::UiBuilder::new().max_rect(body));
                detail.shrink_clip_rect(body.expand(1.0));
                let ui = &mut detail;
                let pages = settings_pages();
                let dark = ui.visuals().dark_mode;
                let style = ui.style_mut();
                style.spacing.item_spacing = egui::vec2(10.0, 8.0);
                style.spacing.interact_size.y = 32.0;
                style.spacing.slider_rail_height = 6.0;
                style.spacing.combo_width = 170.0;

                style.spacing.scroll.floating = false;
                style.spacing.scroll.bar_width = 5.0;
                style.spacing.scroll.bar_inner_margin = 7.0;
                let visuals = &mut style.visuals;
                visuals.faint_bg_color = if dark {
                    Color32::from_rgb(29, 48, 68)
                } else {
                    Color32::from_rgb(234, 243, 251)
                };
                let input = if dark {
                    Color32::from_rgb(15, 32, 48)
                } else {
                    Color32::WHITE
                };
                visuals.widgets.inactive.bg_fill = input;
                visuals.widgets.inactive.weak_bg_fill = input;
                visuals.widgets.hovered.weak_bg_fill = if dark {
                    Color32::from_rgb(39, 78, 105)
                } else {
                    Color32::from_rgb(212, 233, 250)
                };
                if let Some((_, icon, title, caption)) =
                    pages.iter().find(|row| row.0 == self.settings_page)
                {
                    ui.horizontal(|ui| {
                        if ui.available_width() > 350.0 {
                            icons::emblem_sized(ui, *icon, 34.0);
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(egui::RichText::new(tr(title)).size(22.0).strong());
                            ui.label(
                                egui::RichText::new(tr(caption))
                                    .size(13.5)
                                    .color(ui.visuals().selection.stroke.color),
                            );
                        });
                    });
                    ui.separator();
                }
                let page = self.settings_page;
                egui::ScrollArea::vertical()
                    .id_salt(("settings-page", pages.iter().position(|row| row.0 == page)))
                    .auto_shrink([false, false])
                    .drag_to_scroll(page != SettingsPage::Bars)
                    .show(ui, |ui| {
                        ui.add_space(2.0);
                        ui.spacing_mut().combo_width =
                            (ui.available_width() - 30.0).clamp(100.0, 280.0);
                        if self.output.is_none()
                            && matches!(
                                page,
                                SettingsPage::Panel(Pane::Ocr | Pane::Photo)
                                    | SettingsPage::Projection
                            )
                        {
                            ui.horizontal_wrapped(|ui| {
                                let start =
                                    icons::named_button(ui, Icon::Play, "Démarrer la caméra")
                                        .fill(ui.visuals().selection.bg_fill);
                                if !self.wanted && ui.add(start).clicked() {
                                    self.toggle_capture();
                                }
                                let file =
                                    icons::named_button(ui, Icon::Folder, "Ouvrir une image");
                                if ui.add(file).clicked() {
                                    self.open_local_image();
                                }
                            });
                        }
                        match page {
                            SettingsPage::Bars => toolbar_settings(ui, &mut self.cfg.toolbars),
                            SettingsPage::Panel(Pane::Image) => {
                                self.image_controls(ui, true);
                            }
                            SettingsPage::Panel(pane) => self.pane_content(ctx, ui, pane),
                            SettingsPage::System => {
                                system_card(ui, Icon::Engine, "Traitement", |ui| {
                                    self.processing_settings(ui)
                                });
                                ui.collapsing(tr("Diagnostic"), |ui| {
                                    self.capture_diagnostics(ctx, ui)
                                });
                            }
                            SettingsPage::Projection => {
                                control_card(ui, |ui| self.projection_settings(ctx, ui))
                            }
                            SettingsPage::Updates => {
                                self.updates.show(ui, &mut self.cfg.auto_updates)
                            }
                            SettingsPage::Appearance => self.appearance_settings(ctx, ui),
                        }
                    });
            });
        self.settings_open &= open;
    }

    fn appearance_settings(&mut self, ctx: &Context, ui: &mut egui::Ui) {
        system_card(ui, Icon::FrozenContrast, "Thème", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (light, label) in [(false, "Sombre"), (true, "Clair")] {
                    if appearance_choice(ui, light, self.cfg.light == light, tr(label)).clicked()
                        && self.cfg.light != light
                    {
                        self.cfg.light = light;
                        theme(ctx, light);
                        ctx.request_repaint();
                    }
                }
            });
        });
        system_card(ui, Icon::TextWord, "Langue de l’interface", |ui| {
            ui.horizontal_wrapped(|ui| {
                for language in Language::ALL {
                    if icons::language_button(
                        ui,
                        language,
                        language.name(),
                        self.cfg.language == language,
                    )
                    .clicked()
                    {
                        self.cfg.language = language;
                        activate(language);
                        ctx.request_repaint();
                    }
                }
            });
        });
    }

    fn processing_settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let segment =
                ((ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0).max(95.0);
            for (engine, label) in [
                (Engine::Automatique, "Automatique"),
                (Engine::Gpu, "GPU"),
                (Engine::Cpu, "CPU"),
            ] {
                if ui
                    .add_sized(
                        [segment, 36.0],
                        egui::SelectableLabel::new(self.cfg.engine == engine, tr(label)),
                    )
                    .clicked()
                {
                    self.cfg.engine = engine;
                }
            }
        });
        ui.horizontal(|ui| {
            icons::emblem_sized(ui, Icon::Gear, 20.0);
            ui.label(&self.adapter);
        });
        if let Some(frame) = &self.output {
            ui.label(
                egui::RichText::new(tr(if frame.gpu {
                    "Traitement mixte · tons GPU"
                } else {
                    "Traitement CPU"
                }))
                .weak(),
            );
        }
    }

    fn capture_diagnostics(&mut self, ctx: &Context, ui: &mut egui::Ui) {
        ui.label(tr(&self.status));
        if let Some(camera) = self.cameras.get(self.camera) {
            ui.label(&camera.name);
        }
        ui.collapsing(tr("Modes annoncés par le pilote"), |ui| {
            for mode in &self.modes {
                ui.label(mode.label());
            }
        });
        ui.collapsing(tr("Inventaire DirectShow"),|ui| {
        if ui.add_enabled(self.capture.is_none() && self.discovery.is_none(),egui::Button::new(tr("Tester les filtres DirectShow")))
            .on_hover_text(tr("Vérifie les noms, l’instanciation et la présence des interfaces matérielles. Arrêtez le flux avant le test.")).clicked() {
            let (send,receive) = mpsc::channel();
            self.discovery = Some(receive);
            let ctx = ctx.clone();
            thread::spawn(move || {
                let _ = send.send(Discovery::DirectShow(capture::directshow::inspect(true)));
                ctx.request_repaint();
            });
        }
        match &self.directshow {
            Some(Ok(list)) if list.is_empty() => { ui.label(tr("Aucun filtre de capture DirectShow")); }
            Some(Ok(list)) => { for item in list { ui.label(item); } }
            Some(Err(error)) => { ui.label(error); }
            None => {}
        }
    });
        ui.label(format!(
            "Trames reçues {} · Remplacées avant traitement {}",
            self.captured, self.dropped
        ));
        if self.wanted {
            ui.label(format!(
                "Acquisition {:.1} i/s · Résultats affichés {:.1} i/s",
                self.rates.0, self.rates.1
            ));
        }
        if let Some(frame) = &self.output {
            ui.label(format!(
                "Acquisition {} × {} · Sortie {} × {}",
                frame.original.width(),
                frame.original.height(),
                frame.output.width(),
                frame.output.height()
            ));
            ui.label(format!(
                "Traitement {:.1} ms · Réception → résultat {:.1} ms",
                frame.time.as_secs_f64() * 1000.0,
                frame.latency.as_secs_f64() * 1000.0
            ));
            let hist = pipeline::histogram(&frame.original);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(256.0, 52.0), egui::Sense::hover());
            let max = hist.iter().copied().max().unwrap_or(1).max(1) as f32;
            for (index, count) in hist.iter().enumerate() {
                let x = rect.left() + index as f32;
                let y = rect.bottom() - rect.height() * (*count as f32 / max).sqrt();
                ui.painter().line_segment(
                    [Pos2::new(x, rect.bottom()), Pos2::new(x, y)],
                    egui::Stroke::new(1.0_f32, Color32::from_rgb(85, 130, 249)),
                );
            }
        }
        ui.horizontal_wrapped(|ui| {
            if icons::settings_tab(ui, Icon::Folder, "Ouvrir une image de test", false).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "bmp", "webp"])
                    .pick_file()
                {
                    self.open_test(path);
                }
            }
            if icons::settings_tab(ui, Icon::Document, "Exporter le journal", false).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("mandalens-diagnostic.txt")
                    .save_file()
                {
                    let mut log = format!(
                        "MandaLens {} · Media Foundation\n",
                        env!("CARGO_PKG_VERSION")
                    );
                    for camera in &self.cameras {
                        log.push_str(&format!("Périphérique · {}\n", camera.name));
                    }
                    for mode in &self.modes {
                        log.push_str(&format!("Mode · {}\n", mode.label()));
                    }
                    if let Some(Ok(entries)) = &self.directshow {
                        for entry in entries {
                            log.push_str(&format!("DirectShow · {entry}\n"));
                        }
                    }
                    log.push_str(&self.events.join("\n"));
                    self.notice = std::fs::write(path, log)
                        .map_or_else(|e| e.to_string(), |_| "Journal enregistré".into());
                }
            }
        });
    }

    fn projection_settings(&mut self, ctx: &Context, ui: &mut egui::Ui) {
        control_label(ui, Icon::Screen, "Écran");
        ui.horizontal_wrapped(|ui| {
            if icons::settings_tab(ui, Icon::Rotate, "Actualiser", false).clicked() {
                self.displays = projection::displays();
            }
            egui::ComboBox::from_id_salt("écrans")
                .selected_text(self.displays.get(self.cfg.projector).map_or_else(
                    || tr("Écran indisponible").into(),
                    |d| d.label(self.cfg.projector),
                ))
                .show_ui(ui, |ui| {
                    for (i, display) in self.displays.iter().enumerate() {
                        if ui
                            .selectable_value(&mut self.cfg.projector, i, display.label(i))
                            .changed()
                        {
                            self.projection_started = false;
                        }
                    }
                });
        });
        ui.separator();
        control_label(ui, Icon::Compare, "Affichage");
        ui.horizontal_wrapped(|ui| {
            let segment =
                ((ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0).max(95.0);
            for (value, text) in [
                (Curtain::Image, "Image"),
                (Curtain::Noir, "Noir"),
                (Curtain::Blanc, "Blanc"),
            ] {
                if ui
                    .add_sized(
                        [segment, 36.0],
                        egui::SelectableLabel::new(self.curtain == value, tr(text)),
                    )
                    .clicked()
                {
                    self.curtain = value;
                }
            }
        });
        projection_zoom_slider(ui, &mut self.projection_zoom);
        self.cfg.projection_zoom = Some(self.projection_zoom);
        let hold = icons::named_button(
            ui,
            Icon::Pause,
            if self.projection_hold.is_some() {
                "Reprendre la projection"
            } else {
                "Geler la projection"
            },
        );
        if ui
            .add_enabled(self.after.is_some() || self.projection_hold.is_some(), hold)
            .clicked()
        {
            self.projection_hold = if self.projection_hold.is_some() {
                None
            } else {
                self.output.as_ref().map(|frame| {
                    let visible = self.visible_uv();
                    let image = visible_image(&frame.output, visible);
                    (texture(ctx, None, "projection figée", &image), visible)
                })
            };
        }
    }

    fn android_options(&mut self, ui: &mut egui::Ui) {
        let active = self.wanted && self.using_phone;
        control_card(ui, |ui| {
            ui.horizontal(|ui| {
                control_label(ui, Icon::Phone, "Connexion USB");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let help = ui.add(
                        egui::Button::new(egui::RichText::new("?").strong().color(icons::ACCENT))
                            .selected(self.android_help)
                            .min_size(egui::vec2(25.0, 25.0))
                            .corner_radius(13),
                    );
                    help.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            "Aide au débogage USB",
                        )
                    });
                    if help
                        .on_hover_text(tr("Comment activer le débogage USB"))
                        .clicked()
                    {
                        self.android_help = !self.android_help;
                    }
                });
            });
            if self.android_help {
                ui.add_space(8.0);
                usb_setup_guide(ui);
                ui.add_space(7.0);
            }
            ui.add_space(5.0);
            let (icon, action) = if active {
                (Icon::Stop, "Arrêter le téléphone")
            } else {
                (Icon::Play, "Démarrer le téléphone")
            };
            let button = icons::named_button(ui, icon, action);
            if ui.add(button).clicked() {
                if active {
                    self.stop();
                } else {
                    if let Some(capture) = &self.capture {
                        capture.stop();
                    }
                    self.phone_status = Some("Connexion USB en cours…".into());
                    self.begin_source(true);
                    self.event("Connexion USB au téléphone…".into());
                }
            }
            if let Some(status) = &self.phone_status {
                ui.label(tr(status));
            }
            if active && self.rates.0 > 0.0 {
                if let Some(frame) = &self.output {
                    ui.small(format!(
                        "{} × {} · {:.1} {}",
                        frame.original.width(),
                        frame.original.height(),
                        self.rates.0,
                        tr("i/s reçues")
                    ));
                }
            }
        });
        let before = self.cfg.android_camera;
        ui.add_space(8.0);
        control_card(ui, |ui| {
            control_label(ui, Icon::Camera, "Définition des photos");
            ui.add_space(4.0);
            let maximum = self.cfg.phone_full_resolution.unwrap_or(true);
            ui.columns(2, |columns| {
                for (column, (value, icon, label)) in columns.iter_mut().zip([
                    (false, Icon::Live, "Vidéo"),
                    (true, Icon::Camera, "Photo max"),
                ]) {
                    let button = icons::named_button(column, icon, label)
                        .selected(maximum == value)
                        .min_size(egui::vec2(column.available_width(), 43.0))
                        .corner_radius(11);
                    if column.add(button).clicked() {
                        self.cfg.phone_full_resolution = Some(value);
                    }
                }
            });
        });
        let focus = self
            .capture
            .as_ref()
            .and_then(|capture| capture.focus.clone());
        let capability = focus
            .as_ref()
            .map_or(android::FocusAvailability::Waiting, |control| {
                control.availability()
            });
        ui.add_space(8.0);
        control_card(ui, |ui| {
            control_label(ui, Icon::Resolution, "Mise au point");
            match capability {
                android::FocusAvailability::Available => {
                    if self.focus_sweep.is_some() {
                        ui.label(tr("Mise au point sur l’écriture…"));
                        if ui.button(tr("Annuler")).clicked() {
                            self.focus_sweep = None;
                        }
                        return;
                    }
                    if tool_row(ui, Icon::Document, "Faire la mise au point sur l’écriture",
                        active && !self.frozen && self.last.is_some() && self.burst.is_none(), false)
                        .on_hover_text(tr("Placez le texte au centre et gardez la feuille immobile quelques secondes."))
                        .clicked() {
                        self.focus_sweep = Some(android::FocusSweep::default());
                        return;
                    }
                    ui.checkbox(
                        &mut self.cfg.android_camera.autofocus,
                        tr("Mise au point automatique"),
                    );
                    ui.add_enabled_ui(!self.cfg.android_camera.autofocus, |ui| {
                        percent_slider(ui, &mut self.cfg.android_camera.focus, 0..=100, "Distance");
                        ui.horizontal(|ui| {
                            ui.small(tr("Loin"));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.small(tr("Près"));
                                },
                            );
                        });
                    });
                }
                android::FocusAvailability::Unsupported => {
                    ui.small(tr("Cet objectif ne propose pas de mise au point manuelle."));
                }
                android::FocusAvailability::Waiting => {
                    ui.small(tr(
                        "Démarrez le téléphone pour vérifier les réglages de l’objectif.",
                    ));
                }
            }
        });
        if let Some(focus) = &focus {
            if self.focus_sweep.is_none() {
                focus.request(self.cfg.android_camera);
            }
        }

        ui.add_space(8.0);
        control_card(ui, |ui| {
            control_label(ui, Icon::Rotate, "Rotation de l’image");
            ui.add_enabled_ui(self.output.is_some(), |ui| {
                let mut angle = self.cfg.filters.rotation_angle();
                let previous = angle;
                rotation_dial(ui, &mut angle);
                if angle != previous {
                    self.cfg.filters.set_rotation_angle(angle);
                }
            });
        });

        ui.add_space(8.0);
        control_card(ui, |ui| {
            control_label(ui, Icon::Camera, "Caméra du téléphone");
            choices(
                ui,
                "objectif-android",
                &mut self.cfg.android_camera.facing,
                [
                    (android::Facing::Back, "Arrière"),
                    (android::Facing::Front, "Avant"),
                ],
            );
            control_label(ui, Icon::Resolution, "Résolution maximale");
            choices(
                ui,
                "taille-android",
                &mut self.cfg.android_camera.max_size,
                [(1280, "HD · 1 280 px"), (1920, "Full HD · 1 920 px")],
            );
            control_label(ui, Icon::Live, "Fréquence");
            choices(
                ui,
                "frequence-android",
                &mut self.cfg.android_camera.fps,
                [(24, "24 i/s"), (30, "30 i/s"), (60, "60 i/s")],
            );
        });
        let after = self.cfg.android_camera;
        if active
            && (before.facing != after.facing
                || before.max_size != after.max_size
                || before.fps != after.fps)
        {
            if let Some(capture) = &self.capture {
                capture.stop();
            }
            self.held = None;
            self.burst = None;
            self.samples.clear();
            self.frozen = false;
            self.frozen_edits = FrozenEdits::default();
            self.invalidate_render();
            self.pending = false;
            self.rate_sample = (Instant::now(), 0, self.presented);
            self.rates = (0.0, 0.0);
            self.phone_status = Some("Application des réglages caméra…".into());
        }
        ui.add_space(7.0);
        let enhance = icons::named_button(ui, Icon::Ai, "Améliorer l’image");
        if ui.add_enabled(self.output.is_some(), enhance).clicked() {
            self.toggle_pane(Pane::Advanced);
        }
    }

    fn source_options(&mut self, ctx: &Context, ui: &mut egui::Ui) {
        ui.add_space(5.0);
        control_card(ui, |ui| {
            let idle = self.capture.is_none() && !self.wanted && self.discovery.is_none();
            control_label(ui, Icon::Live, "Caméra");
            ui.add_enabled_ui(idle, |ui| {
                let previous = self.camera;
                egui::ComboBox::from_id_salt("camera")
                    .width(ui.available_width())
                    .selected_text(
                        self.cameras
                            .get(self.camera)
                            .map_or(tr("Aucune caméra"), |c| &c.name),
                    )
                    .show_ui(ui, |ui| {
                        for (i, camera) in self.cameras.iter().enumerate() {
                            ui.selectable_value(&mut self.camera, i, &camera.name);
                        }
                    });
                if previous != self.camera {
                    self.modes.clear();
                    self.mode = 0;
                    self.cfg.mode.clear();
                    if let Some(camera) = self.cameras.get(self.camera) {
                        self.cfg.camera = camera.id.clone();
                        self.discover(ctx, Some(camera.id.clone()));
                    }
                } else if tool_row(ui, Icon::Rotate, "Actualiser les caméras", true, false)
                    .clicked()
                {
                    self.discover(ctx, None);
                }
            });
            if self.wanted {
                ui.label(
                    egui::RichText::new(tr("Arrêtez la caméra pour changer de périphérique."))
                        .small(),
                );
            }
        });
        ui.add_space(7.0);
        control_card(ui, |ui| {
            self.video_mode_controls(ui);
            if self.modes.is_empty() {
                ui.label(
                    egui::RichText::new(tr(
                        "Les réglages vidéo apparaissent lorsque la caméra est détectée.",
                    ))
                    .small()
                    .weak(),
                );
            } else if self.wanted {
                ui.label(
                    egui::RichText::new(format!("{:.1} {}", self.rates.0, tr("i/s reçues")))
                        .small()
                        .weak(),
                );
            }
        });
        ui.add_space(7.0);
        control_card(ui, |ui| {
            control_label(ui, Icon::Sliders, "Réglages caméra");
            let mut controls = self.cfg.auto_controls.unwrap_or(true);
            if ui.checkbox(&mut controls,tr("Réglages automatiques de la caméra")).on_hover_text(tr("À l’ouverture, autoriser le pilote à régler la mise au point, la lumière et les couleurs.")).changed(){
            self.cfg.auto_controls=Some(controls);
            if !self.using_phone {
                if let Some(capture)=&self.capture {capture.stop();}
            }
        }
            ui.checkbox(&mut self.cfg.filters.anti_flicker, tr("Stabiliser la luminosité en direct"))
            .on_hover_text(tr("Atténue les variations globales dans la vue améliorée. La vue originale affiche le signal brut."));
        });
        ui.add_space(6.0);
        if tool_row(
            ui,
            Icon::ImageSettings,
            "Paramètres et diagnostics",
            true,
            false,
        )
        .clicked()
        {
            self.pane = None;
            self.diagnostic = true;
        }
    }

    fn video_mode_controls(&mut self, ui: &mut egui::Ui) {
        let current = self.mode.checked_sub(1).and_then(|i| self.modes.get(i));
        let previous_res = current.map(Mode::dimensions);
        let mut resolution = previous_res;
        let mut resolutions = Vec::new();
        for mode in &self.modes {
            if !resolutions.contains(&mode.dimensions()) {
                resolutions.push(mode.dimensions());
            }
        }
        camera_field(ui, Icon::Resolution, "Résolution", |ui| {
            ui.add_enabled_ui(!resolutions.is_empty() && self.discovery.is_none(), |ui| {
                egui::ComboBox::from_id_salt("resolution")
                    .width(ui.available_width())
                    .selected_text(
                        resolution.map_or_else(
                            || tr("Automatique").into(),
                            |(w, h)| format!("{w} × {h}"),
                        ),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut resolution, None, tr("Automatique"));
                        for (w, h) in resolutions {
                            ui.selectable_value(
                                &mut resolution,
                                Some((w, h)),
                                format!("{w} × {h}"),
                            );
                        }
                    });
            });
        });

        // The native mode list is sorted by size and frequency. Changing size picks the
        // fastest advertised mode at that size; explicit rate and format refine the choice.
        let mut next = if resolution == previous_res {
            self.mode
        } else {
            resolution
                .and_then(|size| self.modes.iter().position(|mode| mode.dimensions() == size))
                .map_or(0, |i| i + 1)
        };
        let effective_resolution = resolution.or_else(|| self.modes.first().map(Mode::dimensions));
        let active = next.checked_sub(1).and_then(|i| self.modes.get(i));
        let old_rate = active.and_then(Mode::rate);
        let mut rate = old_rate;
        ui.add_space(5.0);
        let mut rates = Vec::new();
        for mode in self
            .modes
            .iter()
            .filter(|m| Some(m.dimensions()) == effective_resolution)
        {
            if let Some(rate) = mode.rate() {
                if !rates.contains(&rate) {
                    rates.push(rate);
                }
            }
        }
        camera_field(ui, Icon::Live, "Fréquence", |ui| {
            ui.add_enabled_ui(!rates.is_empty() && self.discovery.is_none(), |ui| {
                egui::ComboBox::from_id_salt("frequency")
                    .width(ui.available_width())
                    .selected_text(rate.map_or_else(|| tr("Automatique").into(), frequency_label))
                    .show_ui(ui, |ui| {
                        for item in rates {
                            ui.selectable_value(&mut rate, Some(item), frequency_label(item));
                        }
                    });
            });
        });
        if rate != old_rate {
            if let Some(i) = self
                .modes
                .iter()
                .position(|m| Some(m.dimensions()) == effective_resolution && m.rate() == rate)
            {
                next = i + 1;
            }
        }
        ui.add_space(5.0);
        let mut format = next;
        let fixed = next.checked_sub(1).and_then(|i| self.modes.get(i));
        camera_field(ui, Icon::Screen, "Format vidéo", |ui| {
            ui.add_enabled_ui(fixed.is_some(), |ui| {
                egui::ComboBox::from_id_salt("video-format")
                    .width(ui.available_width())
                    .selected_text(fixed.map_or(tr("Automatique"), Mode::format))
                    .show_ui(ui, |ui| {
                        if let Some(fixed) = fixed {
                            for (i, mode) in self.modes.iter().enumerate() {
                                if mode.dimensions() == fixed.dimensions()
                                    && mode.rate() == fixed.rate()
                                {
                                    ui.selectable_value(&mut format, i + 1, mode.format());
                                }
                            }
                        }
                    });
            });
        });
        if format != self.mode {
            self.mode = format;
            self.cfg.mode = self
                .mode
                .checked_sub(1)
                .and_then(|i| self.modes.get(i))
                .map_or_else(String::new, Mode::label);
            if self.wanted && !self.using_phone {
                self.frozen = false;
                self.frozen_edits = FrozenEdits::default();
                self.clear_selection();
                if let Some(worker) = &self.capture {
                    worker.stop();
                }
            }
        }
    }

    fn ocr_panel(&mut self, ui: &mut egui::Ui) {
        let ready = self.output.is_some() && self.ocr_result.is_none();
        control_card(ui, |ui| {
            if tool_row(
                ui,
                Icon::TextWord,
                "Lire la page",
                ready && ocr::available(ocr::Mode::Text),
                false,
            )
            .clicked()
            {
                if let Some(frame) = &self.output {
                    let input = match visible_image(&frame.output, self.visible_uv()) {
                        Cow::Borrowed(_) => Arc::clone(&frame.output),
                        Cow::Owned(image) => Arc::new(image),
                    };
                    self.start_ocr(input, ocr::Mode::Text);
                }
            }
            if tool_row(
                ui,
                Icon::Crop,
                "Lire une zone",
                ready && ocr::available(ocr::Mode::Text),
                false,
            )
            .clicked()
            {
                self.start_frozen_region(RegionAction::Text);
            }
            if ocr::available(ocr::Mode::Handwriting) {
                if tool_row(
                    ui,
                    Icon::Handwriting,
                    "Lire l’écriture manuscrite",
                    ready && self.frozen,
                    false,
                )
                .on_hover_text(tr("Fige l’image, puis sélectionne quelques lignes."))
                .clicked()
                {
                    self.start_frozen_region(RegionAction::Handwriting);
                }
            } else {
                ui.hyperlink_to(
                    tr("Complément OCR manuscrit"),
                    "https://github.com/jossmair/MandaLens/releases/tag/v0.17.15",
                );
            }
            if ocr::available(ocr::Mode::Formula)
                && tool_row(
                    ui,
                    Icon::Document,
                    "Lire une formule en LaTeX",
                    ready && ocr::available(ocr::Mode::Formula),
                    false,
                )
                .clicked()
            {
                self.start_frozen_region(RegionAction::Formula);
            }
        });
        if !self.ocr_status.is_empty() {
            ui.label(tr(&self.ocr_status));
        }
        if !self.ocr_text.is_empty() {
            ui.add(
                egui::TextEdit::multiline(&mut self.ocr_text)
                    .desired_width(ui.available_width())
                    .desired_rows(8),
            );
            if tool_row(ui, Icon::Compare, "Copier le résultat", true, false).clicked() {
                let copied = (|| -> Result<(), arboard::Error> {
                    if self.clipboard.is_none() {
                        self.clipboard = Some(arboard::Clipboard::new()?);
                    }
                    if let Some(clipboard) = &mut self.clipboard {
                        clipboard.set_text(self.ocr_text.as_str())?;
                    }
                    Ok(())
                })();
                self.notice =
                    copied.map_or_else(|error| error.to_string(), |()| "Texte copié".into());
            }
        }
    }

    fn start_ocr(&mut self, image: Arc<RgbaImage>, mode: ocr::Mode) {
        if self.ocr_result.is_some() {
            return;
        }
        let (send, receive) = mpsc::channel();
        let ctx = self.ctx.clone();
        self.ocr_result = Some(receive);
        self.ocr_text.clear();
        self.ocr_status = match mode {
            ocr::Mode::Text => "Lecture du texte en cours…",
            ocr::Mode::Handwriting => "Lecture de l’écriture manuscrite en cours…",
            ocr::Mode::Formula => "Lecture de la formule en cours…",
        }
        .into();
        self.pane = Some(Pane::Ocr);
        self.last_pane = Pane::Ocr;
        thread::spawn(move || {
            let input = if mode == ocr::Mode::Text && image.width().max(image.height()) > 2200 {
                thumbnail_fit(&image, 2200)
            } else {
                Cow::Borrowed(image.as_ref())
            };
            let _ = send.send(ocr::read(&input, mode));
            ctx.request_repaint();
        });
    }

    fn start_frozen_region(&mut self, action: RegionAction) {
        if !self.frozen || self.output.is_none() {
            return;
        }
        self.invalidate_render();
        self.pending = false;
        self.clear_selection();
        self.frozen_edits.corner_draft = None;
        self.frozen_edits.editor = None;
        self.selecting = true;
        self.region_action = Some(action);
        self.annotations.enabled = false;
        self.cfg.comparison = Comparison::Amelioree;
        self.pane = None;
        self.settings_open = false;
        self.notice = match action {
            RegionAction::Formula => {
                "Encadre une seule formule, avec ses exposants et ses dénominateurs."
            }
            RegionAction::Text => "Encadre le texte à lire.",
            RegionAction::Handwriting => "Encadre une ou plusieurs lignes écrites à la main.",
            RegionAction::Upscale => "Encadre la zone à agrandir.",
            RegionAction::Restore => "Encadre la zone à améliorer.",
        }
        .into();
    }

    fn finish_frozen_region(&mut self, action: RegionAction) {
        let (Some(rect), Some(frame)) = (self.selection, &self.output) else {
            return;
        };
        let Some((image, crop_uv)) = crop_region(&frame.output, sub_rect(self.visible_uv(), rect))
        else {
            self.notice = "Sélection trop petite.".into();
            return;
        };
        match action {
            RegionAction::Text => self.start_ocr(Arc::new(image), ocr::Mode::Text),
            RegionAction::Handwriting => self.start_ocr(Arc::new(image), ocr::Mode::Handwriting),
            RegionAction::Formula => self.start_ocr(Arc::new(image), ocr::Mode::Formula),
            RegionAction::Upscale => {
                self.invalidate_render();
                self.pending = true;
                let region = Arc::new(image);
                self.frozen_edits = FrozenEdits {
                    tool: Some(FrozenTool::RegionUpscale),
                    region: Some(Arc::clone(&region)),
                    ..FrozenEdits::default()
                };
                if let Some(frame) = &mut self.output {
                    frame.base = Arc::clone(&region);
                    frame.original = Arc::clone(&region);
                    frame.output = region;
                    frame.output_height = 0;
                    frame.generation = self.generation;
                    frame.model = None;
                    frame.page_cropped = false;
                    frame.restored = false;
                    frame.upscaled = false;
                }
                self.before = self.after.clone();
                self.display_uv = sub_rect(self.display_uv, crop_uv);
                self.cfg.filters.zoom = 1.0;
                self.zoom_center = CENTER;
                self.notice.clear();
                self.ctx.request_repaint();
            }
            RegionAction::Restore => {
                self.cfg.filters.zoom = 1.0;
                self.zoom_center = CENTER;
                self.frozen_edits = FrozenEdits {
                    tool: Some(FrozenTool::Deblur),
                    region: Some(Arc::new(image)),
                    ..FrozenEdits::default()
                };
                self.render_frozen("Amélioration de la zone en cours…");
            }
        }
    }

    fn start_selection(&mut self) {
        self.region_action = None;
        self.selecting_text = false;
        self.selecting = !self.selecting;
        self.selection_start = None;
        if self.selecting {
            self.pane = None;
            self.cfg.comparison = Comparison::Amelioree;
            self.annotations.enabled = false;
            self.notice = "Tracez la zone à photographier".into();
        }
    }

    fn clear_selection(&mut self) {
        self.region_action = None;
        self.selecting_text = false;
        self.selection = None;
        self.selection_start = None;
        self.selecting = false;
        if self.cfg.export == Export::Selection {
            self.cfg.export = Export::Amelioree;
        }
    }

    fn selection_overlay(&mut self, ui: &egui::Ui, image: Rect) {
        let normalize = |pos: Pos2| {
            Pos2::new(
                ((pos.x - image.left()) / image.width()).clamp(0., 1.),
                ((pos.y - image.top()) / image.height()).clamp(0., 1.),
            )
        };
        if self.selecting {
            let drag = ui
                .interact(image, ui.id().with("zone-photo"), egui::Sense::drag())
                .on_hover_and_drag_cursor(egui::CursorIcon::Crosshair);
            let primary = egui::PointerButton::Primary;
            if drag.drag_started_by(primary) {
                self.selection = None;
                self.selection_start = ui.input(|i| i.pointer.press_origin()).map(normalize);
            }
            if let (Some(start), Some(pos)) = (self.selection_start, drag.interact_pointer_pos()) {
                let area = Rect::from_two_pos(start, normalize(pos));
                if area.width() > 0.005 && area.height() > 0.005 {
                    self.selection = Some(area);
                } else if drag.drag_stopped_by(primary) {
                    self.selection = None;
                }
            }
            if drag.drag_stopped_by(primary) {
                self.selection_start = None;
                if self.selection.is_some() {
                    self.selecting = false;
                    if let Some(action) = self.region_action.take() {
                        self.finish_frozen_region(action);
                    } else if self.selecting_text {
                        self.restore_text_region();
                    } else {
                        self.save_capture_as(true, Export::Selection);
                    }
                    self.clear_selection();
                }
            }
        }
        if let Some(rect) = self.selection {
            let project =
                |p: Pos2| image.min + egui::vec2(p.x * image.width(), p.y * image.height());
            let area = Rect::from_min_max(project(rect.min), project(rect.max));
            ui.painter().rect_stroke(
                area,
                2,
                egui::Stroke::new(2.0_f32, crate::icons::ACCENT),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn photo_options(&mut self, ui: &mut egui::Ui) {
        let ready = self.output.is_some();
        ui.add_space(5.0);
        control_card(ui, |ui| {
            let visuals = ui.visuals().selection;
            let photo = icons::named_button(ui, Icon::Camera, "Prendre la photo")
                .min_size(egui::vec2(ui.available_width(), 42.0))
                .fill(visuals.bg_fill)
                .stroke(visuals.stroke)
                .corner_radius(12);
            if ui
                .add_enabled(ready, photo)
                .on_hover_text(tr("Prendre la photo · F8"))
                .clicked()
            {
                self.save_capture(false);
            }
            if tool_row(ui, Icon::Crop, "Capturer une zone", ready, self.selecting)
                .on_hover_text(tr("Sélectionner une zone · F4"))
                .clicked()
            {
                if !self.selecting {
                    self.settings_open = false;
                    self.start_selection();
                }
                self.pane = None;
            }
            if tool_row(ui, Icon::Document, "Copier l’image", ready, false).clicked() {
                self.save_capture(true);
            }
            if self.selection.is_some()
                && tool_row(ui, Icon::Rotate, "Effacer la sélection", true, false).clicked()
            {
                self.clear_selection();
            }
        });
        ui.add_space(7.0);
        control_card(ui, |ui| {
            ui.columns(2, |columns| {
                let [image, format] = columns else {
                    unreachable!()
                };
                control_label(image, Icon::Compare, "Image");
                image.spacing_mut().combo_width = image.available_width();
                choices(
                    image,
                    "type sortie",
                    &mut self.cfg.export,
                    [
                        (Export::Originale, "Originale"),
                        (Export::Amelioree, "Améliorée"),
                        (Export::Annotee, "Annotée"),
                        (Export::Comparaison, "Comparaison"),
                    ],
                );
                control_label(format, Icon::PhotoOptions, "Format");
                format.spacing_mut().combo_width = format.available_width();
                choices(
                    format,
                    "format",
                    &mut self.cfg.format,
                    [
                        (config::PhotoFormat::Png, "PNG"),
                        (config::PhotoFormat::Jpeg, "JPEG"),
                        (config::PhotoFormat::Bmp, "BMP"),
                        (config::PhotoFormat::Webp, "WebP"),
                    ],
                );
            });
        });
        ui.add_space(7.0);
        control_card(ui, |ui| {
            if tool_row(ui, Icon::Folder, "Choisir le dossier", true, false).clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.cfg.destination = Some(dir);
                }
            }
            if let Some(dir) = &self.cfg.destination {
                let path = dir.display().to_string();
                ui.add(egui::Label::new(egui::RichText::new(&path).small().weak()).truncate())
                    .on_hover_text(path);
            }
        });
        if !self.history.is_empty() {
            ui.add_space(7.0);
            self.capture_history(ui);
        }
    }

    fn save_capture(&mut self, clipboard: bool) {
        if clipboard
            || self.cfg.export == Export::Selection
            || !self.request_phone_photo(PhoneAction::Save(self.cfg.export))
        {
            self.save_capture_as(clipboard, self.cfg.export);
        }
    }

    fn save_capture_as(&mut self, clipboard: bool, export: Export) {
        if self.selecting {
            self.notice = "Terminez la sélection avant de prendre la photo".into();
            return;
        }
        let Some(frame) = &self.output else {
            return;
        };
        let viewport = self.visible_uv();
        let image = match export {
            Export::Originale => Cow::Borrowed(frame.original.as_ref()),
            Export::Selection => {
                let Some(rect) = self.selection else {
                    self.notice = "Sélectionnez une zone avant de prendre la photo".into();
                    return;
                };
                let Some((image, _)) = crop_pixels(&frame.output, sub_rect(viewport, rect), 1)
                else {
                    self.notice = "Sélection trop petite.".into();
                    return;
                };
                Cow::Owned(image)
            }
            Export::Amelioree => capture_view(&frame.output, viewport, frame.output_height),
            Export::Annotee => {
                let annotated = self.annotations.composite(&frame.output);
                if viewport == UV {
                    Cow::Owned(annotated)
                } else {
                    Cow::Owned(capture_view(&annotated, viewport, frame.output_height).into_owned())
                }
            }
            Export::Comparaison => {
                let a = visible_image(&frame.original, viewport);
                let b = capture_view(&frame.output, viewport, frame.output_height);
                let mut pair = RgbaImage::from_pixel(
                    a.width() + b.width(),
                    a.height().max(b.height()),
                    image::Rgba([0, 0, 0, 255]),
                );
                image::imageops::replace(&mut pair, a.as_ref(), 0, 0);
                image::imageops::replace(&mut pair, b.as_ref(), i64::from(a.width()), 0);
                Cow::Owned(pair)
            }
        };
        let image = image.as_ref();
        let result = if clipboard {
            copy_to_clipboard(&mut self.clipboard, image).map(|()| "Image copiée".into())
        } else {
            let dir = self
                .cfg
                .destination
                .clone()
                .or_else(|| self.dir.as_ref().map(|dir| dir.join("captures")));
            if let Some(dir) = dir {
                let stamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let file = dir.join(format!("MandaLens-{stamp}.{}", self.cfg.format.extension()));
                std::fs::create_dir_all(dir)
                    .map_err(|e| e.to_string())
                    .and_then(|()| {
                        let result = if self.cfg.format.extension() == "jpg" {
                            image::DynamicImage::ImageRgba8(image.clone())
                                .into_rgb8()
                                .save(&file)
                        } else {
                            image.save(&file)
                        };
                        result.map_err(|e| e.to_string())
                    })
                    .map(|()| format!("Capture enregistrée · {}", file.display()))
            } else {
                Err("Choisissez un dossier de captures".into())
            }
        };
        if result.is_ok() {
            let limit = 128 * 1024 * 1024;
            let bytes = image.as_raw().len();
            if bytes <= limit {
                let thumbnail = image::imageops::thumbnail(image, 260, 158);
                let thumbnail = texture(&self.ctx, None, "capture-history", &thumbnail);
                let entry = CaptureEntry {
                    image: Arc::new(image.clone()),
                    thumbnail,
                };
                while self.history_bytes + bytes > limit || self.history.len() >= 24 {
                    if let Some(oldest) = self.history.pop_front() {
                        self.history_bytes -= oldest.image.as_raw().len();
                    }
                }
                self.history.push_back(entry);
                self.history_bytes += bytes;
                self.history_index = self.history.len() - 1;
            }
        }
        self.notice = result.unwrap_or_else(|error| error);
    }

    fn capture_history(&mut self, ui: &mut egui::Ui) {
        control_card(ui, |ui| {
            control_label(ui, Icon::Folder, "Historique de cette session");
            let count = self.history.len();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.history_index > 0, egui::Button::new("‹"))
                    .on_hover_text(tr("Capture précédente"))
                    .clicked()
                {
                    self.history_index -= 1;
                }
                ui.label(format!("{} / {count}", self.history_index + 1));
                if ui
                    .add_enabled(self.history_index + 1 < count, egui::Button::new("›"))
                    .on_hover_text(tr("Capture suivante"))
                    .clicked()
                {
                    self.history_index += 1;
                }
            });
            let entry = &self.history[self.history_index];
            ui.vertical_centered(|ui| {
                ui.add(
                    egui::Image::from_texture((entry.thumbnail.id(), entry.thumbnail.size_vec2()))
                        .max_width(ui.available_width())
                        .corner_radius(8),
                );
            });
            if tool_row(ui, Icon::Compare, "Copier cette capture", true, false).clicked() {
                self.notice = copy_to_clipboard(&mut self.clipboard, &entry.image)
                    .map(|()| "Capture copiée".into())
                    .unwrap_or_else(|error| error);
            }
            if tool_row(
                ui,
                Icon::Document,
                "Exporter les captures en PDF",
                self.pdf_status.is_none(),
                false,
            )
            .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("Captures MandaLens.pdf")
                    .add_filter("Document PDF", &["pdf"])
                    .save_file()
                {
                    let pages = self
                        .history
                        .iter()
                        .map(|item| Arc::clone(&item.image))
                        .collect::<Vec<_>>();
                    let (send, receive) = mpsc::channel();
                    self.pdf_status = Some(receive);
                    let ctx = self.ctx.clone();
                    thread::spawn(move || {
                        let result = crate::capture_pdf::write(&path, &pages)
                            .map(|()| path)
                            .map_err(|error| format!("Export PDF impossible · {error}"));
                        let _ = send.send(result);
                        ctx.request_repaint();
                    });
                    self.notice = format!("Préparation du PDF · {count} capture(s)");
                }
            }
        });
    }

    fn canvas(&mut self, ctx: &Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new())
            .show(ctx, |ui| {
                let area = ui.available_rect_before_wrap();
                let (Some(before), Some(after)) = (self.before.clone(), self.after.clone()) else {
                    let window = ctx.screen_rect();
                    let symmetric_edge = window.right() - (area.left() - window.left());
                    let guides =
                        Rect::from_min_max(area.min, Pos2::new(symmetric_edge, area.bottom()));
                    focus_frame(ui.painter(), guides.shrink(21.0));
                    let width = area.width().min(area.height() * 0.88).clamp(1.0, 290.0);
                    centered_welcome(ctx, width, |ui| {
                        icons::wordmark(ui, width);
                        ui.add_space(15.0);
                        if self.wanted {
                            ui.label(tr("En attente de la première trame"));
                        } else {
                            let blocker = self.capture_start_blocker();
                            if welcome_camera_button(ui, blocker.is_none()).clicked() {
                                self.toggle_capture();
                            }
                            if let Some(status) = blocker {
                                ui.label(egui::RichText::new(tr(status)).small().weak());
                            }
                        }
                    });
                    return;
                };
                let mut comparison = self.cfg.comparison;
                if comparison == Comparison::Separateur
                    && self.output.as_ref().is_some_and(|out| out.page_cropped)
                {
                    comparison = Comparison::Juxtaposee;
                }
                let copy_full = !self.selecting
                    && !self.focus_mask.selecting()
                    && ui.rect_contains_pointer(area)
                    && ui.input(|input| {
                        input
                            .pointer
                            .button_double_clicked(egui::PointerButton::Primary)
                    });
                let display_uv = self.display_uv;
                let size = |tex: &TextureHandle| tex.size_vec2() * display_uv.size();
                let paint = |ui: &egui::Ui, tex: &TextureHandle, rect: Rect, uv: Rect| {
                    ui.painter().add(
                        egui::epaint::RectShape::filled(rect, 12, Color32::WHITE)
                            .with_texture(tex.id(), uv),
                    );
                    ui.painter().rect_stroke(
                        rect,
                        12,
                        egui::Stroke::new(
                            1.0_f32,
                            Color32::from_rgba_unmultiplied(74, 172, 224, 100),
                        ),
                        egui::StrokeKind::Outside,
                    );
                };
                let area = area.shrink(if self.cfg.toolbar_collapsed { 0.0 } else { 7.0 });
                if self.frozen {
                    if let Some(corners) = &mut self.frozen_edits.corner_draft {
                        let preview = self.corner_preview.as_ref().unwrap_or(&before);
                        let rect = projection::fit(area, preview.size_vec2());
                        paint(ui, preview, rect, UV);
                        draw_document_handles(ui, rect, corners);
                        if let Some(opening) = self.focus_mask.area {
                            projection::paint_mask(ui.painter(), rect, UV, opening);
                        }
                        return;
                    }
                }
                let tex = if comparison == Comparison::Originale {
                    &before
                } else {
                    &after
                };
                let (target, left) = if comparison == Comparison::Juxtaposee {
                    let center = area.center().x;
                    let left = Rect::from_min_max(area.min, Pos2::new(center - 4.0, area.bottom()));
                    let right = Rect::from_min_max(Pos2::new(center + 4.0, area.top()), area.max);
                    (
                        projection::fit(right, size(tex)),
                        Some(projection::fit(left, size(&before))),
                    )
                } else {
                    (projection::fit(area, size(tex)), None)
                };
                let moving = Navigation {
                    zoom: &mut self.cfg.filters.zoom,
                    center: &mut self.zoom_center,
                    primary_pan: false,
                }
                .mouse(ui, &[target, left.unwrap_or(Rect::NOTHING)]);
                let can_pan = self.can_pan();
                let separator = if comparison == Comparison::Separateur {
                    let x = target.left() + target.width() * self.split;
                    let strip = Rect::from_min_max(
                        Pos2::new(x - 8.0, target.top()),
                        Pos2::new(x + 8.0, target.bottom()),
                    )
                    .intersect(target);
                    let handle = if self.annotations.enabled || can_pan {
                        strip
                    } else {
                        target
                    };
                    let mut response = ui.interact(
                        handle,
                        ui.id().with("séparateur"),
                        egui::Sense::click_and_drag(),
                    );
                    if can_pan {
                        response =
                            response.on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
                    }
                    if let Some(p) = response.interact_pointer_pos().filter(|_| {
                        !self.focus_mask.selecting()
                            && (response.dragged_by(egui::PointerButton::Primary)
                                || response.clicked())
                    }) {
                        self.split = ((p.x - target.left()) / target.width()).clamp(0.0, 1.0);
                    }
                    Some(strip)
                } else {
                    None
                };
                if can_pan && !moving {
                    let zoom = self.cfg.filters.zoom;
                    let center = &mut self.zoom_center;
                    if let Some(strip) = separator {
                        let left = Rect::from_min_max(
                            target.min,
                            Pos2::new(strip.left(), target.bottom()),
                        );
                        let right =
                            Rect::from_min_max(Pos2::new(strip.right(), target.top()), target.max);
                        projection::pan_image(ui, left, target, "zoom-gauche", zoom, center);
                        projection::pan_image(ui, right, target, "zoom-droite", zoom, center);
                    } else {
                        if let Some(left) = left {
                            projection::pan_image(ui, left, left, "zoom-avant", zoom, center);
                        }
                        projection::pan_image(ui, target, target, "zoom-image", zoom, center);
                    }
                }
                let visible = self.visible_uv();
                let uv = sub_rect(display_uv, visible);
                if let Some(left) = left {
                    paint(ui, &before, left, uv);
                }
                paint(ui, tex, target, uv);
                if separator.is_some() {
                    let x = target.left() + target.width() * self.split;
                    let clip = Rect::from_min_max(target.min, Pos2::new(x, target.bottom()));
                    ui.painter().with_clip_rect(clip).image(
                        before.id(),
                        projection::fit(target, size(&before)),
                        uv,
                        Color32::WHITE,
                    );
                    ui.painter().line_segment(
                        [Pos2::new(x, target.top()), Pos2::new(x, target.bottom())],
                        egui::Stroke::new(2.0_f32, Color32::WHITE),
                    );
                }
                if comparison != Comparison::Juxtaposee {
                    let frame = target.expand(4.0).intersect(ui.max_rect());
                    focus_frame(ui.painter(), frame);
                }
                if copy_full {
                    let export = match comparison {
                        Comparison::Originale => Export::Originale,
                        Comparison::Juxtaposee => Export::Comparaison,
                        _ => Export::Annotee,
                    };
                    self.save_capture_as(true, export);
                }
                if !self.focus_mask.selecting()
                    && (comparison == Comparison::Amelioree || self.selecting_text)
                {
                    self.selection_overlay(ui, target);
                }
                if !self.focus_mask.selecting()
                    && self.annotations.enabled
                    && comparison != Comparison::Originale
                {
                    let response = ui.interact(
                        target,
                        ui.id().with("annotations"),
                        egui::Sense::click_and_drag(),
                    );
                    self.annotations
                        .interact(&response, projection::source_rect(target, visible));
                }
                if comparison != Comparison::Originale {
                    self.annotations.paint(
                        &ui.painter().with_clip_rect(target),
                        projection::source_rect(target, visible),
                    );
                }
                if let Some(reveal) = &mut self.reveal {
                    projection::reveal(ui, target, reveal);
                } else if self.loupe && !self.selecting && !self.annotations.enabled {
                    if let Some(pointer) = ui
                        .input(|i| i.pointer.hover_pos())
                        .filter(|p| target.contains(*p))
                    {
                        let lens = Rect::from_center_size(pointer, egui::vec2(180.0, 180.0));
                        let centre = ((pointer - target.min) / target.size()).to_pos2();
                        let half = lens.size() / target.size() / 5.0;
                        let centre = Pos2::new(
                            centre.x.clamp(half.x.min(0.5), (1.0 - half.x).max(0.5)),
                            centre.y.clamp(half.y.min(0.5), (1.0 - half.y).max(0.5)),
                        );
                        let uv = Rect::from_min_max(centre - half, centre + half).intersect(UV);
                        let tex = if comparison == Comparison::Originale {
                            &before
                        } else {
                            &after
                        };
                        ui.painter().add(
                            egui::epaint::RectShape::filled(lens, 28, Color32::WHITE).with_texture(
                                tex.id(),
                                sub_rect(sub_rect(display_uv, visible), uv),
                            ),
                        );
                        ui.painter().rect_stroke(
                            lens,
                            28,
                            egui::Stroke::new(2.0_f32, icons::ACCENT),
                            egui::StrokeKind::Outside,
                        );
                    }
                }
                self.focus_mask.edit(ui, target, visible);
                if let (Some(left), Some(opening)) = (left, self.focus_mask.area) {
                    projection::paint_mask(ui.painter(), left, visible, opening);
                }
                if moving {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            });
    }

    fn projector(&mut self, ctx: &Context) {
        let id = egui::ViewportId::from_hash_of(("projection", self.cfg.projector));
        if !self.projection {
            self.projection_started = false;
            return;
        }
        let Some(display) = self.displays.get(self.cfg.projector) else {
            self.notice = "Écran de projection indisponible".into();
            self.projection = false;
            return;
        };
        let mut closed = false;
        let mut embedded = false;
        let start = self.projection_started;
        ctx.show_viewport_immediate(
            id,
            display.viewport(ctx.pixels_per_point()),
            |view, class| {
                if class == egui::ViewportClass::Embedded {
                    embedded = true;
                    return;
                }
                closed =
                    view.input(|i| i.viewport().close_requested() || i.key_pressed(Key::Escape));
                if start {
                    view.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                }
                let held = self.projection_hold.is_some();
                let mask = self.focus_mask.area.map(|area| {
                    let area = self.projection_hold.as_ref().map_or(area, |(_, view)| {
                        sub_rect(projection::source_rect(UV, *view), area)
                    });
                    MaskOverlay::Show(area)
                });
                projection::draw(
                    view,
                    self.projection_hold
                        .as_ref()
                        .map(|(image, _)| image)
                        .or(self.after.as_ref()),
                    Framing {
                        texture: if held { UV } else { self.display_uv },
                        visible: if held { UV } else { self.visible_uv() },
                        navigation: None,
                        mask,
                    },
                    &self.annotations,
                    self.curtain,
                    self.projection_zoom,
                    self.reveal.as_mut(),
                );
            },
        );
        if embedded {
            self.projection = false;
            self.notice = "Le moteur d’affichage ne peut pas ouvrir la projection".into();
        } else if closed {
            self.projection = false;
        }
        if !start {
            ctx.request_repaint();
        }
        self.projection_started = true;
    }

    fn persist(&mut self, ctx: &Context, changed: bool) {
        if changed {
            self.changed = Instant::now();
        }
        let Ok(current) = serde_json::to_vec(&self.cfg) else {
            return;
        };
        if current == self.saved {
            return;
        }
        if self.changed.elapsed() < Duration::from_millis(400) {
            ctx.request_repaint_after(Duration::from_millis(400));
            return;
        }
        if let Some(dir) = &self.dir {
            match config::save(dir, &self.cfg) {
                Ok(()) => self.saved = current,
                Err(error) => {
                    self.notice = format!("Configuration · {error}");
                    ctx.request_repaint_after(Duration::from_secs(2));
                }
            }
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.fullscreen {
            [0.0, 0.0, 0.0, 1.0]
        } else if visuals.dark_mode {
            [0.004, 0.009, 0.019, 1.0]
        } else {
            [0.68, 0.79, 0.87, 1.0]
        }
    }

    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        activate(self.cfg.language);
        if let Some(result) = &self.ocr_result {
            match result.try_recv() {
                Ok(result) => {
                    match result {
                        Ok(reading) => {
                            self.ocr_text = reading.text;
                            self.ocr_status = match reading.confidence {
                                Some(_) if !reading.uncertain_lines.is_empty() => {
                                    let lines = reading
                                        .uncertain_lines
                                        .iter()
                                        .map(usize::to_string)
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    format!("Lignes à vérifier · {lines}")
                                }
                                Some(score) if score < 0.80 => {
                                    "Lecture incertaine · vérifie le résultat".into()
                                }
                                Some(_) => "Texte reconnu".into(),
                                None => "Formule reconnue en LaTeX · vérifie les symboles".into(),
                            };
                        }
                        Err(error) => self.ocr_status = error,
                    }
                    self.ocr_result = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.ocr_status = "Lecture interrompue.".into();
                    self.ocr_result = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(status) = &self.pdf_status {
            match status.try_recv() {
                Ok(result) => {
                    self.notice = result
                        .map(|path| format!("PDF enregistré · {}", path.display()))
                        .unwrap_or_else(|error| error);
                    self.pdf_status = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.notice = "Export PDF interrompu".into();
                    self.pdf_status = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let mut old = self.cfg.filters.clone();
        let old_engine = self.cfg.engine;
        if self.settings_open && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.settings_open = false;
        } else if !self.fullscreen && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.pane = None;
            self.settings_open = false;
            self.frozen_edits.editor = None;
            self.frozen_edits.corner_draft = None;
            self.region_action = None;
            self.selecting = false;
            self.selecting_text = false;
            self.selection_start = None;
            self.focus_mask = FocusMask::default();
        }
        self.shortcuts(ctx);
        // The viewport command sent by a toolbar click takes effect after this frame.
        let fullscreen = self.fullscreen;
        crate::window::round_corners(ctx, frame, fullscreen);
        let had_image = self.after.is_some();
        if !fullscreen {
            backdrop(ctx, had_image);
            self.header(ctx);
            self.annotation_controls(ctx);
            self.tools_sidebar(ctx);
            if !self.settings_open && !self.diagnostic {
                self.sidebar(ctx);
            }
            self.settings(ctx);
        }
        let settings = &self.cfg.filters;
        let zoom_changed = old.zoom != settings.zoom;
        let orientation_changed = old.rotation_angle() != settings.rotation_angle()
            || old.perspective != settings.perspective
            || old.corners != settings.corners;
        if settings.zoom <= 1.0 || orientation_changed {
            self.zoom_center = CENTER;
        } else if zoom_changed {
            self.zoom_center = self.visible_uv().center();
        }
        old.zoom = settings.zoom;
        if zoom_changed || orientation_changed {
            self.clear_selection();
        }
        let changed = old != self.cfg.filters || old_engine != self.cfg.engine;
        let zoom_before_image = self.cfg.filters.zoom;
        if changed && self.last.is_some() {
            self.pending = true;
        }
        self.poll(ctx);
        if had_image != self.after.is_some() {
            ctx.request_repaint();
        }
        if fullscreen {
            let visible = self.visible_uv();
            let primary_pan = self.can_pan();
            projection::draw(
                ctx,
                self.after.as_ref(),
                Framing {
                    texture: self.display_uv,
                    visible,
                    navigation: Some(Navigation {
                        zoom: &mut self.cfg.filters.zoom,
                        center: &mut self.zoom_center,
                        primary_pan,
                    }),
                    mask: Some(MaskOverlay::Edit(&mut self.focus_mask)),
                },
                &self.annotations,
                Curtain::Image,
                1.0,
                self.reveal.as_mut(),
            );
            if !self.selecting
                && !self.focus_mask.selecting()
                && ctx.input(|i| {
                    i.pointer
                        .button_double_clicked(egui::PointerButton::Primary)
                })
            {
                self.save_capture_as(true, Export::Annotee);
            }
        } else {
            self.canvas(ctx);
            self.toast(ctx);
        }
        self.projector(ctx);
        if self.frozen_edits.corner_draft.is_none() {
            self.corner_preview = None;
        }
        self.persist(
            ctx,
            changed || zoom_changed || zoom_before_image != self.cfg.filters.zoom,
        );
        if ctx.input(|i| i.viewport().close_requested()) {
            if let Some(dir) = &self.dir {
                if let Err(error) = config::save(dir, &self.cfg) {
                    self.notice = error.to_string();
                }
            }
        }
    }
}

fn enhance_ultra_output(
    raw: &RgbaImage,
    output: RgbaImage,
    samples: &[Arc<RgbaImage>],
    settings: &Settings,
    gpu: Option<&mut Gpu>,
) -> (RgbaImage, &'static str, bool) {
    use crate::sr::Model::Fsrcnn;
    if !crate::ultra::supports_double_size(&output) {
        return (output, "Image traitée · définition native", false);
    }
    if !settings.perspective && settings.rotation_angle() == 0 && settings.zoom <= 1.0 {
        if let Some(image) =
            crate::fusion_hd::reconstruct(raw, &output, samples, settings.intensity)
        {
            return (image, "Reconstruction ×2 à partir de plusieurs vues", true);
        }
    }
    let (width, height) = output.dimensions();
    let pixels = u64::from(width) * u64::from(height);
    if let Some(gpu) = gpu {
        let result = crate::tiles::process(&output, 2, 192, 16, |tile| gpu.neural(tile, Fsrcnn));
        if let Ok(image) = result {
            return (image, "Agrandissement neuronal ×2 · GPU", true);
        }
    }
    if pixels <= 65_536 {
        if let Ok(image) = crate::sr::enhance(&output, Fsrcnn) {
            return (image, "Agrandissement neuronal ×2 · CPU", true);
        }
    }
    (
        crate::ultra::enlarge_detail(&output),
        "Agrandissement ×2 avec renforcement des contours",
        true,
    )
}

fn upscale(
    source: &RgbaImage,
    model: crate::sr::Model,
    mut gpu: Option<&mut Gpu>,
) -> Result<(RgbaImage, &'static str), String> {
    use crate::sr::{self, Model};
    if model == Model::RealEsrgan {
        return crate::realesrgan::enhance(source).map(|output| (output, "Vulkan"));
    }
    let scale = model.scale();
    let pixels = u64::from(source.width()) * u64::from(source.height());
    if pixels * u64::from(scale.pow(2)) > crate::ultra::MAX_OUTPUT_PIXELS {
        return Err(
            "Image trop grande pour cet agrandissement. Essaie ×2 ou une zone plus petite.".into(),
        );
    }
    let mut backend = if gpu.is_some() { "GPU" } else { "CPU" };
    let mut infer = |tile: &RgbaImage| {
        if let Some(device) = gpu.as_deref_mut() {
            match device.neural(tile, model) {
                Ok(image) => return Ok(image),
                Err(_) => {
                    gpu = None;
                    backend = "CPU";
                }
            }
        }
        sr::enhance(tile, model).map_err(str::to_owned)
    };
    let output = if pixels <= model.pixel_limit(true) {
        infer(source)
    } else {
        crate::tiles::process(source, scale, 192, 16, infer)
    }?;
    Ok((output, backend))
}

fn restoration_model(settings: &Settings) -> crate::restoration::Model {
    if settings.engine_mode == crate::engine::Mode::Fidelite {
        crate::restoration::Model::Aucun
    } else {
        settings.restoration
    }
}
fn neural_model(settings: &Settings) -> crate::sr::Model {
    use crate::{engine::Mode, sr::Model};
    if settings.engine_mode == Mode::Fidelite {
        Model::Aucun
    } else if settings.neural && settings.neural_model == Model::Aucun {
        Model::Fsrcnn
    } else {
        settings.neural_model
    }
}
fn frequency_label((numerator, denominator): (u32, u32)) -> String {
    let rate = f64::from(numerator) / f64::from(denominator);
    if numerator % denominator == 0 {
        format!("{rate:.0} i/s")
    } else {
        format!("{rate:.2} i/s").replace(".", ",")
    }
}

struct HeaderControls {
    chevron: egui::Response,
    settings: egui::Response,
}

fn header_bar(
    ctx: &Context,
    collapsed: bool,
    open: f32,
    contents: impl FnOnce(&mut egui::Ui),
) -> HeaderControls {
    if collapsed {
        return egui::Area::new(egui::Id::new("commandes-compactes"))
            .anchor(egui::Align2::RIGHT_TOP, [-9.0, 5.0])
            .order(egui::Order::Foreground)
            .movable(false)
            .show(ctx, |ui| {
                let width = 3.0 * 30.0 + 2.0 * 29.0 + 4.0 * ui.spacing().item_spacing.x;
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 32.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| header_window_controls(ctx, ui, true),
                )
                .inner
            })
            .inner;
    }
    let height = COMPACT_COMMAND_HEIGHT + 18.0 * open;
    egui::TopBottomPanel::top("commandes")
        .show_separator_line(false)
        .exact_height(height)
        .frame(egui::Frame::new().inner_margin(egui::Margin {
            left: 9,
            right: 9,
            top: 5,
            bottom: 3,
        }))
        .show(ctx, |ui| {
            ui.add_space(1.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let toggle = header_window_controls(ctx, ui, false);
                ui.allocate_ui_with_layout(
                    ui.available_size(),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        if open >= 0.95 {
                            contents(ui);
                        } else {
                            let drag = ui.interact(
                                ui.available_rect_before_wrap(),
                                ui.id().with("déplacer-barre-compacte"),
                                egui::Sense::click_and_drag(),
                            );
                            title_drag(ctx, drag);
                        }
                    },
                );
                toggle
            })
            .inner
        })
        .inner
}

fn header_window_controls(ctx: &Context, ui: &mut egui::Ui, collapsed: bool) -> HeaderControls {
    App::window_controls(ctx, ui);
    let (angle, label) = if collapsed {
        (std::f32::consts::PI, "Déployer la barre")
    } else {
        (0.0, "Replier la barre vers le haut")
    };
    let chevron = icons::chevron(ui, angle, label);
    let settings = icons::gear(ui);
    HeaderControls { chevron, settings }
}

fn welcome_camera_button(ui: &mut egui::Ui, enabled: bool) -> egui::Response {
    let visuals = ui.visuals().selection;
    let button = icons::named_button(ui, Icon::Play, "Démarrer la caméra")
        .min_size(egui::vec2(166.0, 42.0))
        .fill(visuals.bg_fill)
        .stroke(visuals.stroke)
        .corner_radius(12);
    ui.add_enabled(enabled, button)
}

fn centered_welcome(
    ctx: &Context,
    width: f32,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    egui::Area::new(egui::Id::new("accueil-mandalens-centre"))
        .fixed_pos(ctx.screen_rect().center())
        .pivot(egui::Align2::CENTER_CENTER)
        .constrain(false)
        .default_width(width)
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.vertical_centered(contents);
        })
        .response
}

fn annotation_column(ctx: &Context, compact_header: bool, contents: impl FnOnce(&mut egui::Ui)) {
    egui::SidePanel::right("annotation-outils")
        .resizable(false)
        .show_separator_line(false)
        .exact_width(80.0)
        .frame(egui::Frame::new())
        .show(ctx, |ui| {
            ui.add_space(if compact_header {
                COMPACT_COMMAND_HEIGHT + 5.0
            } else {
                5.0
            });
            egui::ScrollArea::vertical()
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.vertical_centered(contents);
                });
        });
}

fn tools_column(ctx: &Context, contents: impl FnOnce(&mut egui::Ui)) {
    egui::SidePanel::left("colonne-outils")
        .resizable(false)
        .show_separator_line(false)
        .exact_width(60.0)
        .frame(egui::Frame::new())
        .show(ctx, |ui| {
            ui.add_space(5.0);
            ui.vertical_centered(contents);
        });
}

fn usb_setup_guide(ui: &mut egui::Ui) {
    ui.label(egui::RichText::new(tr("Débogage USB")).size(16.0).strong());
    ui.add_space(4.0);
    for (icon, title, description) in [
        (
            Icon::UsbDeveloper,
            "Activer le mode développeur",
            "Dans Paramètres, ouvre À propos du téléphone. Touche 7 fois Numéro de version.",
        ),
        (
            Icon::UsbCable,
            "Activer le débogage USB",
            "Ouvre Options pour les développeurs et active Débogage USB.",
        ),
        (
            Icon::UsbAuthorize,
            "Autoriser ce PC",
            "Branche le câble USB, déverrouille le téléphone et touche Autoriser.",
        ),
    ] {
        egui::Frame::new()
            .fill(ui.visuals().widgets.inactive.weak_bg_fill)
            .corner_radius(10)
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    icons::emblem_sized(ui, icon, 27.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(tr(title)).size(13.5).strong());
                        ui.label(egui::RichText::new(tr(description)).size(13.0));
                    });
                });
            });
        ui.add_space(4.0);
    }
    ui.hyperlink_to(
        tr("Où trouver le numéro de version selon la marque ?"),
        "https://developer.android.com/studio/debug/dev-options?hl=fr",
    );
}

fn angle_at(point: egui::Vec2) -> u16 {
    let degrees = point.x.atan2(-point.y).to_degrees();
    (degrees.round() as i32).rem_euclid(360) as u16
}

fn rotation_dial(ui: &mut egui::Ui, angle: &mut u16) {
    ui.vertical_centered(|ui| {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(118.0, 118.0), egui::Sense::click_and_drag());
        let center = rect.center();
        let radius = 43.0;
        if let Some(pos) = response.interact_pointer_pos() {
            let point = pos - center;
            if point.length() > radius * 0.5 {
                *angle = angle_at(point);
            }
        }
        let painter = ui.painter_at(rect);
        let ring = ui.visuals().widgets.inactive.bg_stroke.color;
        painter.circle_filled(center, radius, ui.visuals().extreme_bg_color);
        painter.circle_stroke(center, radius, egui::Stroke::new(1.5_f32, ring));
        for index in 0..24 {
            let (sin, cos) = (index as f32 * std::f32::consts::TAU / 24.0).sin_cos();
            let direction = egui::vec2(sin, -cos);
            let tick = if index % 6 == 0 { 7.0 } else { 4.0 };
            painter.line_segment(
                [
                    center + direction * (radius + 3.0),
                    center + direction * (radius + 3.0 + tick),
                ],
                egui::Stroke::new(1.0_f32, ui.visuals().weak_text_color()),
            );
        }
        let (sin, cos) = f32::from(*angle).to_radians().sin_cos();
        let thumb = center + radius * egui::vec2(sin, -cos);
        painter.circle_filled(thumb, 5.5, icons::ACCENT);
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            format!("{angle}°"),
            egui::FontId::proportional(25.0),
            ui.visuals().strong_text_color(),
        );
        response
            .on_hover_text(tr("Glissez autour du cercle · 1° par pas"))
            .on_hover_cursor(egui::CursorIcon::Grab);

        let button_size = (egui::Vec2::splat(32.0) + 2.0 * ui.spacing().button_padding)
            .max(egui::vec2(39.0, 38.0));
        let width = 3.0 * button_size.x + 2.0 * ui.spacing().item_spacing.x;
        ui.allocate_ui_with_layout(
            egui::vec2(width, button_size.y),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let enabled = ui.is_enabled();
                if icons::button(
                    ui,
                    Icon::AngleMinus,
                    "Tourner de 1° à gauche",
                    enabled,
                    false,
                )
                .clicked()
                {
                    *angle = (*angle + 359) % 360;
                }
                if icons::button(
                    ui,
                    Icon::AnglePlus,
                    "Tourner de 1° à droite",
                    enabled,
                    false,
                )
                .clicked()
                {
                    *angle = (*angle + 1) % 360;
                }
                if icons::button(ui, Icon::AngleReset, "Réinitialiser à 0°", enabled, false)
                    .clicked()
                {
                    *angle = 0;
                }
            },
        );
    });
}

fn zoom_control(ui: &mut egui::Ui, zoom: &mut f32, enabled: bool) -> egui::Response {
    ui.vertical_centered(|ui| {
        let value = format!("{zoom:.1}×").replace('.', ",");
        let label = ui.label(egui::RichText::new(value).monospace().small());
        let thickness = ui.text_style_height(&egui::TextStyle::Body).max(17.0);
        let response = ui
            .allocate_ui_with_layout(
                egui::vec2(thickness, 67.0),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().slider_width = 67.0;
                    ui.spacing_mut().interact_size.y = thickness;
                    let slider = egui::Slider::new(zoom, 1.0..=5.0)
                        .vertical()
                        .show_value(false)
                        .trailing_fill(true);
                    ui.add_enabled(enabled, slider)
                        .labelled_by(label.id)
                        .on_hover_text(tr("Zoom de l’image · 1× à 5×"))
                },
            )
            .inner;
        icons::emblem_sized(ui, Icon::Resolution, 22.0);
        response
    })
    .inner
}

fn settings_pages() -> [(SettingsPage, Icon, &'static str, &'static str); 11] {
    use SettingsPage::*;
    [
        (
            Panel(Pane::Source),
            Icon::Live,
            "Caméra",
            "Résolution et fréquence",
        ),
        (
            Panel(Pane::Android),
            Icon::Phone,
            "Téléphone",
            "Connexion USB et mise au point",
        ),
        (
            Panel(Pane::Photo),
            Icon::Camera,
            "Photo",
            "Format et dossier",
        ),
        (
            Panel(Pane::Advanced),
            Icon::Ai,
            "Améliorer l’image",
            "Direct, cahier ou image figée",
        ),
        (
            Panel(Pane::Image),
            Icon::Sliders,
            "Ajuster l’image",
            "Lumière, contraste et netteté",
        ),
        (
            Panel(Pane::Ocr),
            Icon::TextWord,
            "Lire et copier",
            "Texte et écriture manuscrite",
        ),
        (Projection, Icon::Screen, "Projection", "Écran et zoom"),
        (
            Bars,
            Icon::Pen,
            "Barres d’outils",
            "Afficher et déplacer les boutons",
        ),
        (
            Appearance,
            Icon::FrozenContrast,
            "Apparence",
            "Thème et langue",
        ),
        (System, Icon::Gear, "Système", "Traitement et diagnostic"),
        (
            Updates,
            Icon::Rotate,
            "Mises à jour",
            if crate::updates::store_edition() {
                "Microsoft Store"
            } else {
                "Version portable"
            },
        ),
    ]
}

fn settings_navigation(ui: &mut egui::Ui, page: &mut SettingsPage) {
    let compact = ui.available_width() < 560.0;
    let width = if compact { 62.0 } else { 212.0 };
    let fill = if ui.visuals().dark_mode {
        Color32::from_rgb(12, 24, 37)
    } else {
        Color32::from_rgb(232, 241, 249)
    };
    egui::SidePanel::left("settings-menu")
        .resizable(false)
        .show_separator_line(false)
        .exact_width(width)
        .frame(
            egui::Frame::new()
                .fill(fill)
                .corner_radius(14)
                .inner_margin(8),
        )
        .show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            egui::ScrollArea::vertical()
                .id_salt("settings-links")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (destination, icon, title, _) in settings_pages() {
                        if matches!(
                            destination,
                            SettingsPage::Panel(Pane::Advanced) | SettingsPage::Bars
                        ) {
                            ui.add_space(4.0);
                            ui.separator();
                            ui.add_space(4.0);
                        }
                        if icons::settings_entry(ui, icon, tr(title), *page == destination, compact)
                            .clicked()
                        {
                            *page = destination;
                            ui.ctx().request_repaint();
                        }
                    }
                });
        });
}

fn control_card(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color.gamma_multiply(0.83))
        .corner_radius(14)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            contents(ui);
        });
}

pub(crate) fn system_card(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    contents: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(ui.visuals().window_stroke)
        .corner_radius(14)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                icons::emblem_sized(ui, icon, 27.0);
                ui.label(egui::RichText::new(tr(title)).size(16.0).strong());
            });
            ui.add_space(6.0);
            contents(ui);
        });
}

fn appearance_choice(
    ui: &mut egui::Ui,
    light: bool,
    selected: bool,
    title: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(
            ((ui.max_rect().width() - 10.0) * 0.5).clamp(132.0, 320.0),
            71.0,
        ),
        egui::Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, title)
    });
    let visual = ui.visuals();
    let paint = ui.painter();
    let border = if selected || response.hovered() {
        visual.selection.stroke
    } else {
        visual.window_stroke
    };
    paint.rect(
        rect,
        10,
        if selected {
            visual.selection.bg_fill
        } else {
            visual.panel_fill
        },
        border,
        egui::StrokeKind::Inside,
    );
    let preview = Rect::from_min_size(
        rect.min + egui::vec2(8.0, 8.0),
        egui::vec2(rect.width() - 16.0, 39.0),
    );
    let (base, surface, hardware) = if light {
        (
            Color32::from_rgb(238, 245, 251),
            Color32::WHITE,
            Color32::from_rgb(26, 101, 145),
        )
    } else {
        (
            Color32::from_rgb(8, 16, 29),
            Color32::from_rgb(18, 38, 59),
            icons::ACCENT,
        )
    };
    paint.rect_filled(preview, 6, base);
    paint.rect_filled(
        Rect::from_min_size(preview.min + egui::vec2(7.0, 7.0), egui::vec2(8.0, 25.0)),
        3,
        hardware,
    );
    let screen = Rect::from_min_size(
        preview.min + egui::vec2(24.0, 7.0),
        egui::vec2(preview.width() - 32.0, 25.0),
    );
    paint.rect(
        screen,
        4,
        surface,
        egui::Stroke::new(1.0_f32, hardware.gamma_multiply(0.5)),
        egui::StrokeKind::Inside,
    );
    paint.text(
        rect.center_bottom() - egui::vec2(0.0, 12.0),
        egui::Align2::CENTER_CENTER,
        title,
        egui::FontId::proportional(13.0),
        visual.text_color(),
    );
    if selected {
        let center = preview.right_top() + egui::vec2(-5.0, 5.0);
        paint.circle_filled(center, 6.5, visual.selection.stroke.color);
        paint.add(egui::Shape::line(
            vec![
                center + egui::vec2(-3.0, 0.0),
                center + egui::vec2(-1.0, 2.0),
                center + egui::vec2(3.0, -2.0),
            ],
            egui::Stroke::new(1.35_f32, if light { Color32::WHITE } else { base }),
        ));
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn control_label(ui: &mut egui::Ui, icon: Icon, label: &str) {
    ui.horizontal(|ui| {
        icons::emblem_sized(ui, icon, 24.0);
        ui.label(egui::RichText::new(tr(label)).strong());
    });
}

fn connection_badge(ui: &mut egui::Ui, status: &str, resolution: &str, dot: Color32) {
    let painter = ui.painter();
    let status = painter.layout_no_wrap(
        tr(status).to_owned(),
        egui::FontId::proportional(13.5),
        ui.visuals().strong_text_color(),
    );
    let width = 32.0 + status.size().x;
    if width > ui.available_width() {
        return;
    }
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 25.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 12, ui.visuals().panel_fill.gamma_multiply(0.76));
    let center = egui::pos2(rect.left() + 12.0, rect.center().y);
    painter.circle_filled(center, 5.1, dot.gamma_multiply(0.22));
    painter.circle_filled(center, 2.8, dot);
    let label = rect.left() + 23.0;
    let mid = rect.center().y;
    painter.galley(
        egui::pos2(label, mid - status.size().y * 0.5),
        status,
        ui.visuals().text_color(),
    );
    response.on_hover_text(resolution);
}

fn tool_row(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    let button = icons::named_button(ui, icon, label)
        .selected(selected)
        .min_size(egui::vec2(ui.available_width(), 37.0));
    ui.add_enabled(enabled, button)
}

fn camera_field(ui: &mut egui::Ui, icon: Icon, label: &str, field: impl FnOnce(&mut egui::Ui)) {
    if ui.available_width() < 430.0 {
        control_label(ui, icon, label);
        field(ui);
        return;
    }
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(178.0, 32.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                icons::emblem_sized(ui, icon, 22.0);
                ui.strong(tr(label));
            },
        );
        ui.vertical(field);
    });
}

fn adjustment(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
) {
    ui.push_id(label, |ui| {
        let compact = ui.available_width() < 430.0;
        if compact {
            ui.strong(tr(label));
        }
        ui.horizontal(|ui| {
            if !compact {
                ui.add_sized(
                    [172.0, 32.0],
                    egui::Label::new(egui::RichText::new(tr(label)).strong())
                        .wrap()
                        .halign(egui::Align::Min),
                );
            }
            ui.spacing_mut().slider_width = (ui.available_width() - 132.0).max(46.0);
            let mut percent = (*value * 100.0).round();
            let bounds = (*range.start() * 100.0).round()..=(*range.end() * 100.0).round();
            let initial = percent.clamp(*bounds.start(), *bounds.end());
            percent = initial;
            let accent = ui.visuals().selection.stroke.color;
            let changed = ui
                .scope(|ui| {
                    ui.visuals_mut().selection.bg_fill = accent;
                    ui.visuals_mut().widgets.inactive.bg_fill = if ui.visuals().dark_mode {
                        Color32::from_rgb(90, 118, 144)
                    } else {
                        Color32::from_rgb(136, 163, 187)
                    };
                    ui.add(
                        egui::Slider::new(&mut percent, bounds.clone())
                            .show_value(false)
                            .trailing_fill(true)
                            .step_by(1.0),
                    )
                    .changed()
                })
                .inner;
            let edited = ui
                .add_sized(
                    [70.0, 32.0],
                    egui::DragValue::new(&mut percent)
                        .range(bounds)
                        .speed(1.0)
                        .fixed_decimals(0)
                        .suffix(" %"),
                )
                .changed();
            if (changed || edited) && percent != initial {
                *value = percent / 100.0;
            }
            if icons::button_sized(
                ui,
                Icon::FrozenReset,
                tr("Réinitialiser"),
                *value != default,
                false,
                32.0,
            )
            .clicked()
            {
                *value = default;
            }
        });
    });
}

fn percent_slider<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    label: &str,
) {
    let percent = if N::INTEGRAL {
        value.to_f64()
    } else {
        value.to_f64() * 100.0
    };
    let title = ui
        .allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 20.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let title = ui.label(tr(label));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!("{percent:.0} %"))
                            .monospace()
                            .color(ui.visuals().selection.stroke.color),
                    );
                });
                title
            },
        )
        .inner;
    ui.scope(|ui| {
        let width = (ui.available_width() - 8.0).max(12.0);
        let spacing = ui.spacing_mut();
        spacing.slider_width = width;
        spacing.interact_size.y = 21.0;
        ui.add(
            egui::Slider::new(value, range)
                .show_value(false)
                .trailing_fill(true),
        )
        .labelled_by(title.id);
    });
    ui.add_space(4.0);
}

fn slider(ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, label: &str) {
    ui.add(egui::Slider::new(value, range).text(tr(label)));
}

fn projection_zoom_slider(ui: &mut egui::Ui, zoom: &mut f32) {
    ui.horizontal(|ui| {
        let label = ui.label(tr("Zoom"));
        let width = (ui.available_width() - 58.0).clamp(68.0, 430.0);
        ui.scope(|ui| {
            let style = ui.style_mut();
            style.spacing.slider_width = width;
            style.spacing.slider_rail_height = 7.0;
            let visuals = &mut style.visuals;
            let accent = visuals.selection.stroke.color;
            visuals.selection.bg_fill = accent;
            visuals.widgets.inactive.bg_fill = if visuals.dark_mode {
                Color32::from_rgb(84, 116, 146)
            } else {
                Color32::from_rgb(107, 132, 156)
            };
            visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.5_f32, visuals.text_color());
            ui.add(
                egui::Slider::new(zoom, 1.0..=3.0)
                    .suffix(" ×")
                    .trailing_fill(true),
            )
            .labelled_by(label.id);
        });
    });
}

fn choices<'a, T: Copy + PartialEq, I: IntoIterator<Item = (T, &'a str)>>(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut T,
    options: I,
) where
    I::IntoIter: Clone,
{
    let options = options.into_iter();
    let label = options
        .clone()
        .find(|(v, _)| v == value)
        .map_or("Choisir", |(_, text)| text);
    egui::ComboBox::from_id_salt(id)
        .selected_text(tr(label))
        .show_ui(ui, |ui| {
            for (option, label) in options {
                ui.selectable_value(value, option, tr(label));
            }
        });
}

fn crop_region(frame: &RgbaImage, rect: Rect) -> Option<(RgbaImage, Rect)> {
    crop_pixels(frame, rect, 8)
}

fn crop_pixels(frame: &RgbaImage, rect: Rect, minimum: u32) -> Option<(RgbaImage, Rect)> {
    let (width, height) = frame.dimensions();
    let x = (rect.left().clamp(0.0, 1.0) * width as f32).floor() as u32;
    let y = (rect.top().clamp(0.0, 1.0) * height as f32).floor() as u32;
    let right = ((rect.right().clamp(0.0, 1.0) * width as f32).ceil() as u32).min(width);
    let bottom = ((rect.bottom().clamp(0.0, 1.0) * height as f32).ceil() as u32).min(height);
    let w = right.saturating_sub(x);
    let h = bottom.saturating_sub(y);
    if w < minimum || h < minimum {
        return None;
    }
    let stride = width as usize * 4;
    let row = x as usize * 4..right as usize * 4;
    let mut bytes = Vec::with_capacity(w as usize * h as usize * 4);
    for pixels in frame
        .as_raw()
        .chunks_exact(stride)
        .skip(y as usize)
        .take(h as usize)
    {
        bytes.extend_from_slice(&pixels[row.clone()]);
    }
    let uv = Rect::from_min_max(
        Pos2::new(x as f32 / width as f32, y as f32 / height as f32),
        Pos2::new(right as f32 / width as f32, bottom as f32 / height as f32),
    );
    RgbaImage::from_raw(w, h, bytes).map(|image| (image, uv))
}

fn visible_image(frame: &RgbaImage, uv: Rect) -> Cow<'_, RgbaImage> {
    if uv == UV {
        return Cow::Borrowed(frame);
    }
    crop_pixels(frame, uv, 1).map_or(Cow::Borrowed(frame), |(cropped, _)| Cow::Owned(cropped))
}

fn capture_view(frame: &RgbaImage, uv: Rect, output_height: u32) -> Cow<'_, RgbaImage> {
    match visible_image(frame, uv) {
        Cow::Owned(cropped) if output_height != 0 => Cow::Owned(pipeline::geometry(
            cropped,
            &Settings {
                output_height,
                ..Settings::default()
            },
        )),
        image => image,
    }
}

fn draw_document_handles(ui: &egui::Ui, image: Rect, corners: &mut crate::perspective::Corners) {
    let to_position = |[x, y]: [f32; 2]| image.min + egui::vec2(x, y) * image.size();
    for index in 0..corners.len() {
        let target = Rect::from_center_size(to_position(corners[index]), egui::Vec2::splat(28.0));
        let drag = ui
            .interact(
                target,
                ui.id().with(("coin-feuille", index)),
                egui::Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Grab);
        if let Some(point) = drag.interact_pointer_pos().filter(|_| drag.dragged()) {
            let point = (point - image.min) / image.size();
            let mut moved = *corners;
            moved[index] = [point.x.clamp(0.0, 1.0), point.y.clamp(0.0, 1.0)];
            if crate::perspective::valid(moved) {
                *corners = moved;
            }
        }
    }
    let points = corners.map(to_position);
    ui.painter().add(egui::Shape::closed_line(
        points.to_vec(),
        egui::Stroke::new(2.0_f32, icons::ACCENT),
    ));
    for point in points {
        ui.painter()
            .circle_filled(point, 7.0, Color32::from_rgb(8, 26, 41));
        ui.painter()
            .circle_stroke(point, 7.0, egui::Stroke::new(2.0_f32, icons::ACCENT));
    }
}

fn copy_to_clipboard(
    clipboard: &mut Option<arboard::Clipboard>,
    image: &RgbaImage,
) -> Result<(), String> {
    let copy = || arboard::ImageData {
        width: image.width() as usize,
        height: image.height() as usize,
        bytes: std::borrow::Cow::Borrowed(image.as_raw()),
    };
    if clipboard.is_none() {
        *clipboard = Some(arboard::Clipboard::new().map_err(|error| error.to_string())?);
    }
    clipboard
        .as_mut()
        .expect("clipboard was initialized")
        .set_image(copy())
        .map_err(|error| error.to_string())
}

fn texture(
    ctx: &Context,
    existing: Option<TextureHandle>,
    name: &str,
    source: &RgbaImage,
) -> TextureHandle {
    let limit = ctx
        .input(|input| input.max_texture_side as u32)
        .clamp(1, 2560);
    upload_texture(ctx, existing, name, preview_image(source, limit))
}

fn preview_image(source: &RgbaImage, limit: u32) -> egui::ColorImage {
    let image = thumbnail_fit(source, limit);
    egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}

fn thumbnail_fit(source: &RgbaImage, limit: u32) -> Cow<'_, RgbaImage> {
    let (width, height) = source.dimensions();
    let longest = width.max(height);
    if longest <= limit {
        return Cow::Borrowed(source);
    }
    let scale =
        |side: u32| ((u64::from(side) * u64::from(limit)) / u64::from(longest)).max(1) as u32;
    Cow::Owned(image::imageops::thumbnail(
        source,
        scale(width),
        scale(height),
    ))
}

fn upload_texture(
    ctx: &Context,
    existing: Option<TextureHandle>,
    name: &str,
    data: egui::ColorImage,
) -> TextureHandle {
    if let Some(mut existing) = existing {
        existing.set(data, egui::TextureOptions::LINEAR);
        existing
    } else {
        ctx.load_texture(name, data, egui::TextureOptions::LINEAR)
    }
}

fn backdrop(ctx: &Context, has_image: bool) {
    let rect = ctx.screen_rect();
    if !rect.is_positive() {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(rect, 0, stage_color(ctx));
    let light = !ctx.style().visuals.dark_mode;
    let id = egui::Id::new(("mandalens-backdrop", light, !light && has_image));
    let stored = ctx.data(|data| data.get_temp::<TextureHandle>(id));
    let texture = stored.or_else(|| {
        let (name, bytes): (_, &[u8]) = match (light, has_image) {
            (true, _) => (
                "Fond clair",
                include_bytes!("../assets/mandalens-accueil-clair.jpg"),
            ),
            (false, true) => (
                "Fond aperçu",
                include_bytes!("../assets/mandalens-apercu.jpg"),
            ),
            (false, false) => (
                "Fond accueil",
                include_bytes!("../assets/mandalens-accueil.jpg"),
            ),
        };
        let pixels = image::load_from_memory(bytes).ok()?.into_rgba8();
        let handle = texture(ctx, None, name, &pixels);
        ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
        Some(handle)
    });
    if let Some(texture) = texture {
        let image = texture.size_vec2();
        let scale = (rect.width() / image.x).max(rect.height() / image.y);
        let uv_size = rect.size() / (image * scale);
        let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), uv_size);
        painter.image(
            texture.id(),
            rect,
            uv,
            Color32::from_white_alpha(match (light, has_image) {
                (true, false) => 255,
                (true, true) => 108,
                (false, true) => 32,
                (false, false) => 156,
            }),
        );
    }
}

fn focus_frame(painter: &egui::Painter, rect: Rect) {
    if rect.width().min(rect.height()) < 48.0 {
        return;
    }
    let depth = 13.0;
    for (corner, x, y) in [
        (rect.left_top(), 1.0, 1.0),
        (rect.right_top(), -1.0, 1.0),
        (rect.left_bottom(), 1.0, -1.0),
        (rect.right_bottom(), -1.0, -1.0),
    ] {
        let path = [
            corner + egui::vec2(0.0, y * depth),
            corner + egui::vec2(x * 3.0, y * 3.0),
            corner + egui::vec2(x * depth, 0.0),
        ];
        painter.add(egui::Shape::line(
            path.to_vec(),
            egui::Stroke::new(3.0_f32, Color32::from_rgba_unmultiplied(31, 112, 182, 70)),
        ));
        painter.add(egui::Shape::line(
            path.to_vec(),
            egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(113, 219, 255, 155)),
        ));
    }
}
fn chrome(ctx: &Context, horizontal: i8, vertical: i8) -> egui::Frame {
    let visuals = ctx.style().visuals.clone();
    egui::Frame::new()
        .fill(visuals.panel_fill)
        .stroke(visuals.widgets.noninteractive.bg_stroke)
        .inner_margin(egui::Margin::symmetric(horizontal, vertical))
}

fn backdrop_panel_fill(ctx: &Context) -> Color32 {
    let visuals = &ctx.style().visuals;
    let [r, g, b, _] = visuals.panel_fill.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, if visuals.dark_mode { 176 } else { 222 })
}

fn stage_color(ctx: &Context) -> Color32 {
    if ctx.style().visuals.dark_mode {
        Color32::from_rgb(4, 10, 20)
    } else {
        Color32::from_rgb(246, 249, 253)
    }
}

fn primary(label: &str) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(tr(label).to_owned())
            .color(Color32::from_rgb(5, 24, 43))
            .strong(),
    )
    .fill(crate::icons::ACCENT)
    .min_size(egui::vec2(80.0, 32.0))
}

fn title_drag(ctx: &Context, response: egui::Response) {
    let response = response.on_hover_cursor(egui::CursorIcon::Grab);
    let id = response.id.with("capture-déplacement");
    let (maximized, outer, inner, pressed) = ctx.input(|i| {
        let view = i.viewport();
        (
            view.maximized.unwrap_or(false),
            view.outer_rect,
            view.inner_rect,
            i.pointer.press_origin(),
        )
    });
    if response.double_clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        return;
    }
    if response.drag_started_by(egui::PointerButton::Primary) {
        if maximized {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
        } else if let (Some(outer), Some(inner), Some(pressed)) = (outer, inner, pressed) {
            let pointer = inner.min + pressed.to_vec2();
            ctx.data_mut(|data| data.insert_temp(id, outer.min - pointer));
        }
    }
    if response.dragged_by(egui::PointerButton::Primary) || response.drag_stopped() {
        let anchor = ctx.data(|data| data.get_temp::<egui::Vec2>(id));
        if let Some(anchor) = anchor {
            // GetCursorPos is independent of the window coordinate system as the window moves.
            let mut point = windows::Win32::Foundation::POINT::default();
            // SAFETY: point is a live writable POINT for this call.
            if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) }.is_ok()
            {
                let scale = ctx.pixels_per_point();
                let cursor = Pos2::new(point.x as f32 / scale, point.y as f32 / scale);
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(cursor + anchor));
            }
        } else if !maximized && response.dragged() {
            if let (Some(outer), Some(inner), Some(cursor)) =
                (outer, inner, response.interact_pointer_pos())
            {
                ctx.data_mut(|data| {
                    data.insert_temp(id, outer.min - (inner.min + cursor.to_vec2()))
                });
            }
        }
    }
    if response.drag_stopped() {
        ctx.data_mut(|data| data.remove::<egui::Vec2>(id));
    }
}

fn brand(ui: &mut egui::Ui) -> egui::Response {
    let mark = ui
        .horizontal(|ui| {
            crate::icons::brand_mark(ui, 38.0);
            let mut title = egui::text::LayoutJob::default();
            for (text, color) in [
                ("Manda", ui.visuals().text_color()),
                (
                    "Lens",
                    if ui.visuals().dark_mode {
                        icons::ACCENT
                    } else {
                        ui.visuals().selection.stroke.color
                    },
                ),
            ] {
                title.append(
                    text,
                    0.0,
                    egui::TextFormat {
                        font_id: egui::FontId::proportional(22.0),
                        color,
                        ..Default::default()
                    },
                );
            }
            ui.label(title);
        })
        .response;
    ui.interact(
        mark.rect,
        ui.id().with("titre-déplaçable"),
        egui::Sense::click_and_drag(),
    )
}

const TOOLBAR_TILE_SIZE: egui::Vec2 = egui::vec2(47.0, 46.0);

#[derive(Clone, Copy)]
struct ToolbarDrag {
    id: &'static str,
    visible: bool,
}

type ToolbarTarget = (Bar, Option<&'static str>);

fn toolbar_settings(ui: &mut egui::Ui, placements: &mut Vec<toolbars::Placement>) {
    let catalogue = toolbar_catalogue();
    let mut reset = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("Glisse les icônes pour organiser tes barres."));
        reset = icons::settings_tab(ui, Icon::FrozenReset, "Disposition d’origine", false)
            .on_hover_text(tr("Rétablir les quatre barres par défaut"))
            .clicked();
    });

    let mut movement = None;
    let ctx = ui.ctx().clone();
    let preview_id = ui.id().with("position-du-bouton");
    let drag = egui::DragAndDrop::payload::<ToolbarDrag>(&ctx);
    let preview = drag
        .as_ref()
        .and_then(|_| ctx.data(|data| data.get_temp::<ToolbarTarget>(preview_id)));
    let held_button = drag.as_ref().and_then(|drag| {
        catalogue
            .iter()
            .find(|button| button.id == drag.id)
            .map(|button| (*button, drag.visible))
    });
    let mut target = None;
    for (bar, icon) in [
        (Bar::Top, Icon::Screen),
        (Bar::Left, Icon::Sliders),
        (Bar::Frozen, Icon::Pause),
        (Bar::Annotation, Icon::Pen),
    ] {
        ui.push_id(bar.label(), |ui| {
            let slots = placements
                .iter()
                .enumerate()
                .filter(|(_, entry)| {
                    entry.bar == bar && drag.as_ref().is_none_or(|drag| drag.id != entry.id)
                })
                .filter_map(|(index, entry)| {
                    catalogue
                        .iter()
                        .find(|button| button.id == entry.id)
                        .map(|button| (index, button))
                })
                .collect::<Vec<_>>();
            let count = slots
                .iter()
                .filter(|(index, _)| placements[*index].visible)
                .count();
            let accent = ui.visuals().selection.stroke.color;
            let background = ui.visuals().faint_bg_color;
            let border = ui.visuals().window_stroke;
            let card = egui::Frame::new()
                .fill(background)
                .stroke(border)
                .corner_radius(13)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().interact_size.y = 24.0;
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        icons::emblem_sized(ui, icon, 23.0);
                        ui.label(egui::RichText::new(tr(bar.label())).strong().size(15.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!("{count}/{}", slots.len()))
                                    .small()
                                    .color(accent),
                            )
                            .on_hover_text(tr("Boutons visibles dans cette barre"));
                        });
                    });
                    ui.add_space(2.0);
                    let mut positions = Vec::with_capacity(slots.len());
                    let preview_index = preview.filter(|(destination, _)| *destination == bar).map(
                        |(_, before)| {
                            slots
                                .iter()
                                .position(|(_, button)| Some(button.id) == before)
                                .unwrap_or(slots.len())
                        },
                    );
                    let mut preview_rect = None;
                    let rail = ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for position in 0..=slots.len() {
                            if let Some((button, visible)) =
                                held_button.filter(|_| preview_index == Some(position))
                            {
                                let (rect, _) =
                                    ui.allocate_exact_size(TOOLBAR_TILE_SIZE, egui::Sense::hover());
                                paint_toolbar_tile(ui, button, rect, visible, true);
                                preview_rect = Some(rect);
                            }
                            let Some(&(index, button)) = slots.get(position) else {
                                break;
                            };
                            {
                                let response =
                                    toolbar_tile(ui, *button, &mut placements[index].visible);
                                positions.push((button.id, response.rect));
                                response.context_menu(|ui| {
                                    ui.strong(tr(button.label));
                                    if ui
                                        .add_enabled(
                                            position > 0,
                                            egui::Button::new(tr("Déplacer avant")),
                                        )
                                        .clicked()
                                    {
                                        movement =
                                            Some((button.id, bar, Some(slots[position - 1].1.id)));
                                        ui.close_menu();
                                    }
                                    if ui
                                        .add_enabled(
                                            position + 1 < slots.len(),
                                            egui::Button::new(tr("Déplacer après")),
                                        )
                                        .clicked()
                                    {
                                        movement = Some((
                                            button.id,
                                            bar,
                                            slots.get(position + 2).map(|(_, next)| next.id),
                                        ));
                                        ui.close_menu();
                                    }
                                    ui.menu_button("Envoyer vers", |ui| {
                                        for target in Bar::ALL {
                                            if target != bar
                                                && toolbars::accepts(target, button.id)
                                                && ui.button(target.label()).clicked()
                                            {
                                                movement = Some((button.id, target, None));
                                                ui.close_menu();
                                            }
                                        }
                                    });
                                });
                            }
                        }
                        if positions.is_empty() && preview_rect.is_none() {
                            ui.add_sized(
                                [ui.available_width(), 45.0],
                                egui::Label::new("Déposer une icône ici"),
                            );
                        }
                    });
                    (rail.response.rect, positions, preview_rect)
                });
            let payload = egui::DragAndDrop::payload::<ToolbarDrag>(&ctx);
            if let (Some(drag), Some(pointer)) = (payload, ctx.pointer_interact_pos()) {
                if !ui.rect_contains_pointer(card.response.rect) {
                    return;
                }
                let can_drop = toolbars::accepts(bar, drag.id);
                if !can_drop {
                    ctx.set_cursor_icon(egui::CursorIcon::NotAllowed);
                    return;
                }
                let (rail, positions, preview_rect) = card.inner;
                let (before, marker) = toolbar_insertion(pointer, rail, &positions);
                let over_preview =
                    preview_rect.is_some_and(|rect| rect.expand(4.5).contains(pointer));
                target = if over_preview {
                    preview
                } else {
                    Some((bar, before))
                };
                let painter = ui.painter();
                painter.rect_stroke(
                    card.response.rect,
                    13,
                    egui::Stroke::new(1.0_f32, accent),
                    egui::StrokeKind::Inside,
                );
                if !over_preview {
                    painter.line_segment(marker, egui::Stroke::new(2.0_f32, accent));
                }
                if card.response.dnd_release_payload::<ToolbarDrag>().is_some() {
                    if let Some((bar, before)) = target {
                        movement = Some((drag.id, bar, before));
                    }
                    target = None;
                }
            }
        });
    }

    if let (Some(drag), Some(pointer)) = (
        egui::DragAndDrop::payload::<ToolbarDrag>(&ctx),
        ctx.pointer_interact_pos(),
    ) {
        if !matches!(
            ctx.output(|output| output.cursor_icon),
            egui::CursorIcon::NotAllowed
        ) {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if let (None, Some(button)) = (
            preview,
            catalogue.iter().find(|button| button.id == drag.id),
        ) {
            egui::Area::new(preview_id.with("icone-portee"))
                .order(egui::Order::Tooltip)
                .interactable(false)
                .constrain(false)
                .fixed_pos(pointer + egui::vec2(14.0, 13.0))
                .show(&ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(TOOLBAR_TILE_SIZE, egui::Sense::hover());
                    paint_toolbar_tile(ui, *button, rect, drag.visible, true);
                });
        }
        let bounds = ui.clip_rect();
        if bounds.contains(pointer) {
            let edge = 27.0;
            let down = (pointer.y - bounds.bottom() + edge).max(0.0);
            let up = (bounds.top() + edge - pointer.y).max(0.0);
            if up != down {
                ui.scroll_with_delta_animation(
                    egui::vec2(0.0, (up - down) * 0.45),
                    egui::style::ScrollAnimation::none(),
                );
                ctx.request_repaint();
            }
        }
    }
    if target != preview {
        ctx.data_mut(|data| {
            data.remove::<ToolbarTarget>(preview_id);
            if let Some(target) = target {
                data.insert_temp(preview_id, target);
            }
        });
        ctx.request_repaint();
    }

    if reset {
        *placements = toolbars::defaults(catalogue);
        ui.ctx().request_repaint();
    } else if let Some((id, bar, before)) = movement {
        toolbars::move_button(placements, id, bar, before);
        ui.ctx().request_repaint();
    }
}

fn toolbar_insertion(
    pointer: Pos2,
    rail: Rect,
    positions: &[(&'static str, Rect)],
) -> (Option<&'static str>, [Pos2; 2]) {
    let Some((_, nearest)) = positions.iter().min_by(|(_, a), (_, b)| {
        (a.center().y - pointer.y)
            .abs()
            .total_cmp(&(b.center().y - pointer.y).abs())
    }) else {
        return (None, [rail.left_center(), rail.right_center()]);
    };
    let row = nearest.center().y;
    let mut last = *nearest;
    for (index, (id, tile)) in positions.iter().enumerate() {
        if tile.center().y != row {
            continue;
        }
        if pointer.x < tile.center().x {
            let x = tile.left() - 4.5;
            return (
                Some(id),
                [
                    Pos2::new(x, tile.top() + 3.0),
                    Pos2::new(x, tile.bottom() - 3.0),
                ],
            );
        }
        if let Some((next, _)) = positions
            .get(index + 1)
            .filter(|(_, next_tile)| next_tile.center().y != row)
        {
            let x = tile.right() + 4.5;
            return (
                Some(next),
                [
                    Pos2::new(x, tile.top() + 3.0),
                    Pos2::new(x, tile.bottom() - 3.0),
                ],
            );
        }
        last = *tile;
    }
    let x = last.right() + 4.5;
    (
        None,
        [
            Pos2::new(x, last.top() + 3.0),
            Pos2::new(x, last.bottom() - 3.0),
        ],
    )
}

fn paint_toolbar_tile(
    ui: &mut egui::Ui,
    button: ToolbarButton,
    rect: Rect,
    visible: bool,
    held: bool,
) {
    let visual = ui.visuals();
    let accent = visual.selection.stroke.color;
    let active = held || ui.rect_contains_pointer(rect);
    ui.painter().rect(
        rect,
        9,
        if active {
            visual.selection.bg_fill
        } else {
            visual.panel_fill
        },
        if active {
            egui::Stroke::new(1.0_f32, accent)
        } else {
            visual.window_stroke
        },
        egui::StrokeKind::Inside,
    );
    let image_rect = Rect::from_center_size(
        rect.center()
            - if held {
                egui::Vec2::ZERO
            } else {
                egui::vec2(2.0, 4.0)
            },
        egui::Vec2::splat(28.0),
    );
    {
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(image_rect));
        if !visible {
            ui.multiply_opacity(0.42);
        }
        match button.action {
            Action::Standard(icon) => icons::emblem_sized(ui, icon, 28.0),
            Action::Frozen(tool) => {
                if let Some(&(_, _, icon, _)) = FROZEN_TOOLS
                    .iter()
                    .find(|(_, choice, _, _)| *choice == tool)
                {
                    icons::emblem_sized(ui, icon, 28.0);
                }
            }
            Action::Annotation(glyph) => {
                crate::annotations::paint_glyph(ui.painter(), glyph, image_rect.center(), accent);
            }
        }
    }
}

fn toolbar_tile(ui: &mut egui::Ui, button: ToolbarButton, visible: &mut bool) -> egui::Response {
    let (_, rect) = ui.allocate_space(TOOLBAR_TILE_SIZE);
    let response = ui.interact(rect, ui.id().with(button.id), egui::Sense::click_and_drag());
    response.dnd_set_drag_payload(ToolbarDrag {
        id: button.id,
        visible: *visible,
    });
    paint_toolbar_tile(ui, button, rect, *visible, false);
    let visuals = ui.visuals();
    let accent = visuals.selection.stroke.color;
    let eye_center = rect.right_bottom() - egui::vec2(10.0, 10.0);
    let eye = Rect::from_center_size(eye_center, egui::Vec2::splat(19.0));
    {
        let toggle = ui.interact(eye, response.id.with("visibilite"), egui::Sense::click());
        toggle.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *visible, button.label)
        });
        if toggle.clicked() {
            *visible = !*visible;
        }
        let hint = if *visible { "Masquer" } else { "Afficher" };
        let color = if toggle.hovered() || *visible {
            accent
        } else {
            visuals.weak_text_color()
        };
        let painter = ui.painter();
        painter.circle_filled(eye_center, 7.6, visuals.panel_fill);
        painter.add(egui::Shape::closed_line(
            [
                (-5.0, 0.0),
                (-2.5, -2.3),
                (0.0, -3.1),
                (2.5, -2.3),
                (5.0, 0.0),
                (2.5, 2.3),
                (0.0, 3.1),
                (-2.5, 2.3),
            ]
            .into_iter()
            .map(|(x, y)| eye_center + egui::vec2(x, y))
            .collect(),
            egui::Stroke::new(1.0_f32, color),
        ));
        if *visible {
            painter.circle_filled(eye_center, 1.45, color);
        } else {
            painter.line_segment(
                [
                    eye_center + egui::vec2(-4.5, 4.5),
                    eye_center + egui::vec2(4.5, -4.5),
                ],
                egui::Stroke::new(1.2_f32, color),
            );
        }
        toggle
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("{} · {}", tr(hint), tr(button.label)));
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tr(button.label))
}

fn theme(ctx: &Context, light: bool) {
    let (theme, mut visuals, panel, surface, hover, line, text, accent) = if light {
        (
            egui::Theme::Light,
            egui::Visuals::light(),
            [253, 254, 255],
            [237, 244, 250],
            [211, 232, 248],
            [179, 201, 220],
            [15, 41, 65],
            [0, 96, 150],
        )
    } else {
        (
            egui::Theme::Dark,
            egui::Visuals::dark(),
            [19, 32, 46],
            [31, 47, 64],
            [20, 43, 67],
            [65, 92, 113],
            [224, 243, 252],
            [82, 204, 255],
        )
    };
    let rgb = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    visuals.panel_fill = rgb(panel);
    if light {
        visuals.window_shadow.color = Color32::from_black_alpha(44);
    }
    visuals.window_fill = rgb(panel);
    visuals.extreme_bg_color = rgb(surface);
    visuals.faint_bg_color = rgb(surface);
    visuals.window_corner_radius = 16.into();
    visuals.menu_corner_radius = 11.into();
    visuals.window_stroke = egui::Stroke::new(1.0_f32, rgb(line));
    visuals.selection.bg_fill = if light {
        rgb(hover)
    } else {
        Color32::from_rgb(11, 69, 102)
    };
    visuals.selection.stroke = egui::Stroke::new(1.5_f32, rgb(accent));
    visuals.hyperlink_color = rgb(accent);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.bg_fill = rgb(surface);
        widget.weak_bg_fill = rgb(surface);
        widget.bg_stroke = egui::Stroke::new(1.0_f32, rgb(line));
        widget.fg_stroke.color = rgb(text);
        widget.corner_radius = 9.into();
    }
    visuals.widgets.hovered.bg_fill = rgb(hover);
    visuals.widgets.hovered.weak_bg_fill = rgb(hover);
    visuals.widgets.hovered.bg_stroke.color = rgb(accent);
    visuals.widgets.active.bg_fill = visuals.selection.bg_fill;
    visuals.widgets.active.weak_bg_fill = visuals.selection.bg_fill;
    visuals.widgets.active.bg_stroke.color = rgb(accent);
    ctx.set_theme(theme);
    ctx.set_visuals_of(theme, visuals);
    ctx.style_mut_of(theme, |style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.button_padding = egui::vec2(6.0, 4.0);
        style.spacing.slider_width = 98.0;
    });
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn adjustment_rows_fit_and_keep_unedited_values() {
        for width in [285.0, 590.0] {
            let ctx = Context::default();
            let mut value = 0.173;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 420.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        adjustment(ui, "Réduction des ombres", &mut value, 0.0..=1.0, 0.0);
                        assert!(ui.min_rect().right() <= width);
                    });
                },
            );
            assert_eq!(value, 0.173);
        }
    }

    #[test]
    fn settings_menu_leaves_room_for_the_selected_page() {
        for language in Language::ALL {
            activate(language);
            for (width, light) in [(380.0, true), (840.0, false)] {
                let ctx = Context::default();
                theme(&ctx, light);
                let mut page = SettingsPage::Appearance;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(width, 800.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            settings_navigation(ui, &mut page);
                            assert!(ui.available_width() > width * 0.62);
                        });
                    },
                );
                let labels = output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) => Some(text),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                assert_eq!(labels.len(), if width < 560.0 { 0 } else { 11 });
                for label in labels {
                    assert!(label.pos.x + label.galley.size().x < 225.0);
                }
            }
        }
        activate(Language::Fr);
    }

    #[test]
    fn frozen_palette_migration_compacts_the_old_default_and_retains_custom_order() {
        let mut default = toolbars::defaults(toolbar_catalogue());
        for entry in &mut default {
            entry.visible = true;
        }
        compact_frozen_layout(&mut default);
        let frozen = |placements: &[toolbars::Placement]| {
            placements
                .iter()
                .filter(|entry| entry.bar == Bar::Frozen && entry.visible)
                .count()
        };
        assert_eq!(frozen(&default), 13);
        for entry in &mut default {
            entry.visible = true;
        }
        toolbars::move_button(&mut default, "denoise", Bar::Frozen, Some("polish"));
        compact_frozen_layout(&mut default);
        assert_eq!(frozen(&default), 17);
    }

    #[test]
    fn toolbar_editor_drags_to_exact_slots_and_toggles_visibility() {
        let ctx = Context::default();
        theme(&ctx, false);
        let mut placements = toolbars::defaults(toolbar_catalogue());
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(780.0, 650.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| toolbar_settings(ui, &mut placements));
                },
            )
        };
        frame(vec![]);
        let idle = frame(vec![]);
        let tiles: Vec<Rect> = idle
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.rect.size() == egui::vec2(47.0, 46.0) => {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(tiles.len(), toolbar_catalogue().len());
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let source = tiles[1].center();
        let target = tiles[6].center() - egui::vec2(15.0, 0.0);
        frame(vec![egui::Event::PointerMoved(source), press(source, true)]);
        let preview = frame(vec![egui::Event::PointerMoved(target)]);
        assert_eq!(
            preview.platform_output.cursor_icon,
            egui::CursorIcon::PointingHand
        );
        assert!(egui::DragAndDrop::has_payload_of_type::<ToolbarDrag>(&ctx));
        let preview = frame(vec![]);
        let fill = ctx.style().visuals.selection.bg_fill;
        assert!(preview.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.rect == tiles[6] && rect.fill == fill
        )));
        let image_texture = |shape: &egui::epaint::ClippedShape| match &shape.shape {
            egui::Shape::Rect(rect) => rect
                .brush
                .as_ref()
                .map(|brush| (rect.rect, brush.fill_texture_id)),
            egui::Shape::Mesh(mesh) => Some((mesh.calc_bounds(), mesh.texture_id)),
            _ => None,
        };
        let phone_texture = idle
            .shapes
            .iter()
            .filter_map(image_texture)
            .find(|(rect, _)| tiles[1].contains_rect(*rect))
            .unwrap()
            .1;
        let phone_preview = preview
            .shapes
            .iter()
            .filter_map(image_texture)
            .filter_map(|(rect, id)| (id == phone_texture).then_some(rect))
            .collect::<Vec<_>>();
        assert_eq!(phone_preview.len(), 1);
        assert!(tiles[6].contains_rect(phone_preview[0]));
        frame(vec![press(target, false)]);
        frame(vec![]);
        let source = tiles[6].center();
        let target = tiles[5].center() - egui::vec2(15.0, 0.0);
        frame(vec![egui::Event::PointerMoved(source), press(source, true)]);
        frame(vec![egui::Event::PointerMoved(target)]);
        frame(vec![press(target, false)]);
        frame(vec![]);
        let eye = tiles[5].right_bottom() - egui::vec2(10.0, 10.0);
        frame(vec![egui::Event::PointerMoved(eye), press(eye, true)]);
        frame(vec![press(eye, false)]);
        let left = placements
            .iter()
            .filter(|entry| entry.bar == Bar::Left)
            .collect::<Vec<_>>();
        assert_eq!(left[0].id, "phone");
        assert!(!left[0].visible);
        assert_eq!(left[1].id, "freeze");
    }

    #[test]
    fn projection_zoom_rail_is_visible_at_minimum_in_both_themes() {
        for (light, track) in [
            (false, Color32::from_rgb(84, 116, 146)),
            (true, Color32::from_rgb(107, 132, 156)),
        ] {
            let ctx = Context::default();
            theme(&ctx, light);
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 180.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| projection_zoom_slider(ui, &mut 1.0));
                },
            );
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Rect(rect) if rect.rect.width() >= 100.0
                    && rect.rect.height() == 7.0 && rect.fill == track
            )));
        }
    }

    #[test]
    fn light_theme_uses_its_own_backdrop_and_restores_the_dark_texture() {
        let ctx = Context::default();
        let get_texture = |light, has_image| {
            theme(&ctx, light);
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 550.0))),
                    ..Default::default()
                },
                |ctx| backdrop(ctx, has_image),
            );
            ctx.data(|data| {
                data.get_temp::<TextureHandle>(egui::Id::new((
                    "mandalens-backdrop",
                    light,
                    !light && has_image,
                )))
            })
            .unwrap()
            .id()
        };
        let dark = get_texture(false, false);
        let light = get_texture(true, false);
        assert_ne!(dark, light);
        assert_eq!(light, get_texture(true, true));
        assert_eq!(dark, get_texture(false, false));
        assert_ne!(dark, get_texture(false, true));
    }

    #[test]
    fn zoomed_capture_uses_the_visible_pixels() {
        let frame = RgbaImage::from_fn(40, 24, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let view = projection::zoomed(2.0, Pos2::new(0.75, 0.25));
        let cropped = capture_view(&frame, view, 0);
        assert_eq!(cropped.dimensions(), (20, 12));
        assert_eq!(cropped[(0, 0)], frame[(20, 0)]);
        assert_eq!(cropped[(19, 11)], frame[(39, 11)]);
        assert_eq!(capture_view(&frame, view, 1080).height(), 1080);
    }

    #[test]
    fn zone_zoom_keeps_exact_pixels_and_maps_a_nested_selection() {
        let image = RgbaImage::from_fn(32, 32, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let middle = Rect::from_min_max(Pos2::new(0.25, 0.25), Pos2::new(0.75, 0.75));
        let (selected, uv) = crop_region(&image, middle).unwrap();
        assert_eq!(uv, middle);
        assert_eq!(selected.dimensions(), (16, 16));
        let (inner, inner_uv) = crop_region(&selected, middle).unwrap();
        assert_eq!(sub_rect(uv, inner_uv).min, Pos2::new(0.375, 0.375));
        assert_eq!(inner[(0, 0)], image[(12, 12)]);
        assert_eq!(inner[(7, 7)], image[(19, 19)]);
    }

    #[test]
    fn preview_reduces_upload_size_without_stretching_the_source() {
        let image = RgbaImage::new(400, 300);
        assert_eq!(preview_image(&image, 256).size, [256, 192]);
        assert_eq!(image.dimensions(), (400, 300));
    }

    #[test]
    fn fullscreen_uses_the_whole_viewport_without_chrome_and_escape_restores_the_drawer() {
        let ctx = Context::default();
        let mut app = App::new(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            Options {
                fullscreen: true,
                portable: true,
                ..Options::default()
            },
        );
        app.dir = None;
        app.cfg.toolbar_collapsed = false;
        app.pane = Some(Pane::Android);
        app.last_pane = Pane::Android;
        let image = ctx.load_texture(
            "image de test plein écran",
            egui::ColorImage::new([160, 90], Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
        app.before = Some(image.clone());
        app.after = Some(image.clone());
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(960.0, 540.0));
        let mut frame = eframe::Frame::_new_kittest();
        let presented = ctx.run(
            egui::RawInput {
                screen_rect: Some(viewport),
                ..Default::default()
            },
            |ctx| eframe::App::update(&mut app, ctx, &mut frame),
        );
        assert!(presented.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Mesh(mesh)
                if mesh.texture_id == image.id() && mesh.calc_bounds() == viewport)
        }));
        assert!(!presented
            .shapes
            .iter()
            .any(|shape| matches!(shape.shape, egui::Shape::Text(_))));

        let normal = ctx.run(
            egui::RawInput {
                screen_rect: Some(viewport),
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| eframe::App::update(&mut app, ctx, &mut frame),
        );
        assert!(!app.fullscreen);
        assert!(app.pane == Some(Pane::Android));
        assert!(normal.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::Fullscreen(false))));
    }

    #[test]
    fn old_live_modes_keep_the_users_framing_and_intensity_when_migrated() {
        for id in [
            "hd-auto",
            "hd-direct",
            "hd-live-x2",
            direct::FAST_AI,
            direct::DETAIL_AI,
        ] {
            let mut cfg = Config {
                profile: id.into(),
                filters: Settings {
                    intensity: 62,
                    rotation_degrees: 112,
                    zoom: 1.8,
                    natural_paper: true,
                    fusion_frames: 4,
                    neural_live: true,
                    neural_model: crate::sr::Model::EspcnX2,
                    ..Settings::default()
                },
                ..Config::default()
            };
            migrate_quality_profile(&mut cfg);
            assert_eq!(cfg.profile, DIRECT_PROFILE);
            assert!(cfg.filters.direct_net);
            assert!(!cfg.filters.natural_paper);
            assert_eq!(cfg.filters.fusion_frames, 0);
            assert_eq!(cfg.filters.intensity, 62);
            assert_eq!(cfg.filters.rotation_angle(), 112);
            assert_eq!(cfg.filters.zoom, 1.8);
            assert_eq!(cfg.filters.neural_model, crate::sr::Model::Aucun);
            assert!(!cfg.filters.neural_live);
            assert!(pipeline::profile(id).unwrap().direct_net);
        }
    }

    #[test]
    fn usb_guide_and_rotation_buttons_fit_a_narrow_panel() {
        let ctx = Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(254.0, 470.0));
        let mut angle = 37;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(viewport),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    usb_setup_guide(ui);
                    rotation_dial(ui, &mut angle);
                });
            },
        );
        for label in [
            "Débogage USB",
            "Activer le mode développeur",
            "Activer le débogage USB",
            "Autoriser ce PC",
            "37°",
        ] {
            assert!(
                output.shapes.iter().any(|shape| {
                    if let egui::Shape::Text(text) = &shape.shape {
                        text.galley.text() == label
                            && shape.clip_rect.contains_rect(text.visual_bounding_rect())
                    } else {
                        false
                    }
                }),
                "{label}"
            );
        }
        assert_eq!(angle, 37);
    }

    #[test]
    fn pressing_an_active_quality_mode_returns_to_original_with_the_same_framing() {
        for (id, _, _, _) in QUALITY_MODES {
            let mut cfg = Config {
                filters: Settings {
                    zoom: 1.8,
                    rotation_degrees: 37,
                    intensity: 65,
                    ..Settings::default()
                },
                ..Config::default()
            };
            change_quality_profile(&mut cfg, id);
            assert_eq!(cfg.profile, id);
            cfg.filters.sharpen = 0.8;
            cfg.comparison = Comparison::Separateur;
            change_quality_profile(&mut cfg, id);
            assert_eq!(cfg.profile, "original");
            assert_eq!(cfg.comparison, Comparison::Amelioree);
            assert_eq!(
                cfg.filters,
                Settings {
                    zoom: 1.8,
                    rotation_degrees: 37,
                    intensity: 65,
                    ..Settings::default()
                }
            );
            change_quality_profile(&mut cfg, id);
            assert_eq!(cfg.profile, id);
        }
    }

    #[test]
    fn quality_presets_load_classic_paper_and_one_live_mode() {
        let mut saved = Config {
            profile: "hd-paper".into(),
            filters: Settings {
                student_paper: true,
                intensity: 72,
                grid_strength: 31,
                ..Settings::default()
            },
            ..Config::default()
        };
        migrate_quality_profile(&mut saved);
        assert!(saved.filters.classic_paper && saved.filters.student_paper);
        assert_eq!(saved.filters.intensity, 72);
        assert_eq!(saved.filters.grid_strength, 31);
        change_quality_profile(&mut saved, DIRECT_PROFILE);
        assert!(saved.filters.direct_net);
        assert!(!saved.filters.classic_paper);
    }

    #[test]
    fn frozen_tool_uses_a_copy_of_the_live_settings() {
        let mut settings = pipeline::profile(DIRECT_PROFILE).unwrap();
        settings.neural_model = crate::sr::Model::Fsrcnn;
        let mut frozen = settings.clone();
        FrozenTool::Upscale.apply(&mut frozen);
        assert_eq!(frozen.neural_model, crate::sr::Model::Span);
        assert_eq!(settings.neural_model, crate::sr::Model::Fsrcnn);
        let mut frozen = settings.clone();
        FrozenTool::Deblur.apply(&mut frozen);
        assert_eq!(frozen.restoration, crate::restoration::Model::HurrDeblur);
        assert_eq!(settings.restoration, crate::restoration::Model::Aucun);
    }

    #[test]
    fn frozen_edits_combine_the_page_geometry_with_a_finishing_tool() {
        let mut filters = Settings::default();
        let corners = [[0.1, 0.1], [0.85, 0.15], [0.9, 0.9], [0.06, 0.8]];
        let edits = FrozenEdits {
            tool: Some(FrozenTool::Grayscale),
            angle: Some(11),
            corners: Some(corners),
            ..FrozenEdits::default()
        };
        edits.apply(&mut filters);
        assert!(filters.grayscale && filters.perspective);
        assert_eq!(filters.corners, corners);
        assert_eq!(filters.rotation_angle(), 11);
        let frame = RgbaImage::from_pixel(140, 96, image::Rgba([72, 181, 240, 255]));
        let output = pipeline::Pipeline::default().process(&frame, &filters);
        assert_ne!(frame.dimensions(), output.dimensions());
        let pixel = output[(output.width() / 2, output.height() / 2)];
        assert_eq!(pixel[0], pixel[1]);
        assert_eq!(pixel[1], pixel[2]);
    }

    #[test]
    fn rotation_dial_measures_degrees_clockwise_from_the_top() {
        assert_eq!(angle_at(egui::vec2(0.0, -1.0)), 0);
        assert_eq!(angle_at(egui::vec2(1.0, 0.0)), 90);
        assert_eq!(angle_at(egui::vec2(0.0, 1.0)), 180);
        assert_eq!(angle_at(egui::vec2(-1.0, 0.0)), 270);
        let rad = 359.0_f32.to_radians();
        assert_eq!(angle_at(egui::vec2(rad.sin(), -rad.cos())), 359);
    }

    #[test]
    fn chevron_sits_to_the_left_of_minimize_without_a_header_background() {
        for expanded in [true, false] {
            let ctx = Context::default();
            let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(760.0, 480.0));
            for pass in 0..2 {
                let mut chevron = Rect::NOTHING;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(viewport),
                        ..Default::default()
                    },
                    |ctx| {
                        let open = if expanded { 1.0 } else { 0.0 };
                        let controls = header_bar(ctx, !expanded, open, |_| {});
                        chevron = controls.chevron.rect;
                        assert!(controls.settings.rect.right() <= chevron.left());
                        if expanded {
                            assert!(ctx.available_rect().top() <= 61.0);
                        } else {
                            assert_eq!(ctx.available_rect(), viewport);
                        }
                    },
                );
                if pass == 0 && !expanded {
                    continue;
                }
                assert!(viewport.contains_rect(chevron));
                let minimize = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == "−" => {
                            Some(text.visual_bounding_rect())
                        }
                        _ => None,
                    })
                    .expect("Le bouton Réduire reste visible");
                assert!(chevron.right() < minimize.left());
                assert!(minimize.center().x - chevron.center().x < 55.0);
                assert!(!output.shapes.iter().any(|shape|
                    matches!(&shape.shape, egui::Shape::Rect(rect) if rect.rect.width() > 700.0 && rect.fill != Color32::TRANSPARENT)
                ));
            }
        }
    }

    #[test]
    fn backdrop_covers_window_and_welcome_ignores_the_tools_gutter() {
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(960.0, 580.0));
        let ctx = Context::default();
        for pass in 0..2 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                },
                |ctx| {
                    backdrop(ctx, false);
                    header_bar(ctx, false, 1.0, |_| {});
                    tools_column(ctx, |_| {});
                    let response = centered_welcome(ctx, 240.0, |ui| {
                        icons::wordmark(ui, 240.0);
                        ui.add_space(15.0);
                        let button = welcome_camera_button(ui, true);
                        if pass == 1 {
                            assert!(button.enabled());
                        }
                    });
                    if pass == 1 {
                        assert!((response.rect.center() - viewport.center()).length() < 1.0);
                    }
                },
            );
            assert!(output.shapes.iter().any(|shape| matches!(
                &shape.shape, egui::Shape::Mesh(mesh) if mesh.calc_bounds() == viewport
            )));
        }
    }

    #[test]
    fn tools_leave_a_separate_column_for_the_camera() {
        for size in [egui::vec2(540.0, 300.0), egui::vec2(1280.0, 720.0)] {
            let ctx = Context::default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ctx| {
                    let mut tool_edge = 0.0_f32;
                    tools_column(ctx, |ui| {
                        let icon =
                            icons::button(ui, Icon::Screen, "Caméra et résolution", true, false);
                        tool_edge = icon.rect.right();
                    });
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let area = ui.available_rect_before_wrap();
                        let image = projection::fit(area, egui::vec2(1280.0, 720.0));
                        assert!(tool_edge > 0.0 && tool_edge < area.left());
                        assert!(image.left() >= area.left());
                    });
                },
            );
        }
    }

    #[test]
    fn vertical_annotation_dock_is_to_the_right_of_the_image() {
        let ctx = Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(760.0, 480.0));
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(viewport),
                ..Default::default()
            },
            |ctx| {
                let mut tool_edge = 0.0_f32;
                header_bar(ctx, false, 1.0, |_| {});
                annotation_column(ctx, false, |ui| {
                    let toolbar = crate::annotations::toolbar_frame(ui, |ui| {
                        Annotations::new().controls(ui);
                    });
                    tool_edge = toolbar.rect.left();
                    assert!(viewport.contains_rect(toolbar.rect));
                });
                tools_column(ctx, |_| {});
                egui::CentralPanel::default().show(ctx, |ui| {
                    let area = ui.available_rect_before_wrap();
                    let image = projection::fit(area, egui::vec2(1280.0, 720.0));
                    assert!(area.right() < tool_edge && image.right() <= area.right());
                });
            },
        );
    }

    #[test]
    fn vertical_zoom_changes_the_image_zoom_value() {
        let ctx = Context::default();
        let mut zoom = 1.0;
        let mut frame = |events| {
            let mut bounds = Rect::NOTHING;
            let mut center = 0.0;
            let output = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(44.0, 125.0),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| {
                                center = ui.max_rect().center().x;
                                bounds = zoom_control(ui, &mut zoom, true).rect;
                            },
                        );
                    });
                },
            );
            assert!((bounds.center().x - center).abs() < 0.5);
            let icon = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) => Some(mesh.calc_bounds()),
                egui::Shape::Rect(rect) if rect.brush.is_some() => Some(rect.rect),
                _ => None,
            });
            assert!(icon.is_some_and(|rect| {
                rect.top() >= bounds.bottom() && (rect.center().x - center).abs() < 0.5
            }));
            bounds
        };
        let bounds = frame(vec![]);
        assert!(bounds.height() > bounds.width());
        let pos = egui::pos2(bounds.center().x, bounds.top() + 10.0);
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), click(true)]);
        frame(vec![click(false)]);
        assert!(zoom > 3.0 && zoom <= 5.0);
    }

    #[test]
    fn simple_settings_labels_fit_and_slider_width_stays_local() {
        for width in [240.0, 320.0] {
            let ctx = Context::default();
            theme(&ctx, false);
            let mut intensity = 75_u8;
            let mut grid = 20_u8;
            let mut light = -0.15_f32;
            let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 240.0));
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let default_width = ui.spacing().slider_width;
                        percent_slider(ui, &mut intensity, 0..=100, "Intensité de l’amélioration");
                        percent_slider(ui, &mut grid, 0..=100, "Visibilité des carreaux");
                        percent_slider(ui, &mut light, -0.4..=0.45, "Lumière");
                        assert_eq!(ui.spacing().slider_width, default_width);
                        let row = tool_row(ui, Icon::Screen, "Caméra et résolution", true, false);
                        assert!(
                            viewport.contains_rect(row.rect),
                            "{:?} dans {viewport:?}",
                            row.rect
                        );
                    });
                },
            );
            for label in [
                "Intensité de l’amélioration",
                "Visibilité des carreaux",
                "Lumière",
                "75 %",
                "20 %",
                "-15 %",
            ] {
                assert!(
                    output.shapes.iter().any(|shape| {
                        if let egui::Shape::Text(text) = &shape.shape {
                            text.galley.text() == label
                                && shape.clip_rect.contains_rect(text.visual_bounding_rect())
                        } else {
                            false
                        }
                    }),
                    "{label} à {width} px"
                );
            }
        }
    }
}

#[cfg(test)]
mod neural_panel_tests {
    use super::*;

    #[test]
    fn ultra_hd_completes_on_identical_camera_views_and_a_local_photo() {
        let raw = Arc::new(RgbaImage::from_fn(384, 288, |x, y| {
            let value = if (x + y * 2) % 29 < 9 { 62 } else { 212 };
            image::Rgba([value, value, value, 255])
        }));
        let mut fusion = crate::fusion_hd::FusionHd::default();
        let burst = crate::ultra::Burst::new(4, Instant::now());
        let views = vec![Arc::clone(&raw); 4];
        let (base, used) = views.iter().fold((RgbaImage::new(0, 0), 0), |_, view| {
            fusion.push(view, burst.target)
        });
        assert!(burst.ready(used, Instant::now()));
        let settings = Settings::default();
        let (output, method, doubled) = enhance_ultra_output(&raw, base, &views, &settings, None);
        assert!(doubled);
        assert!(method.contains("contours"));
        assert_eq!(output.dimensions(), (768, 576));

        let local = image::imageops::thumbnail(raw.as_ref(), 96, 72);
        let (output, method, doubled) =
            enhance_ultra_output(&local, local.clone(), &[], &settings, None);
        assert!(doubled);
        assert!(method.contains("neuronal"));
        assert_eq!(output.dimensions(), (192, 144));
        assert_ne!(output, crate::sr::bicubic(&local, crate::sr::Model::Fsrcnn));
    }

    #[test]
    #[ignore = "Utilise les modèles et le runtime du portable"]
    fn restores_then_upscales_the_same_image() {
        let source = Arc::new(RgbaImage::from_fn(64, 48, |x, y| {
            let v = (110 + (x * 7 + y * 11) % 87) as u8;
            image::Rgba([v, v, v, 255])
        }));
        let (restored, status) = crate::restoration::Restorer::default().apply(
            crate::restoration::Model::NafNet,
            Engine::Cpu,
            &source,
            Instant::now(),
            true,
            || false,
        );
        let (restored, _, _) = restored.unwrap_or_else(|| panic!("{status:?}"));
        assert_eq!(restored.dimensions(), source.dimensions());
        assert_ne!(restored, *source);
        let model = crate::sr::Model::Fsrcnn;
        let (result, _) = upscale(&restored, model, None).unwrap();
        assert_eq!(result.dimensions(), (128, 96));
        assert_ne!(result, crate::sr::bicubic(&restored, model));
    }
}
