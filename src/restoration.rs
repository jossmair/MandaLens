use crate::gpu::Engine;
use image::{imageops, RgbaImage};
use ort::{
    execution_providers::DirectMLExecutionProvider,
    session::Session,
    value::{Tensor, ValueType},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum Model {
    #[default]
    Aucun,
    NafNet,
    NafDeblur,
    FastDvdNet,
    FseNet,
    Tsrn,
    TextGestalt,
    DocumentDenoise,
    HurrDeblur,
    UvDoc,
    Span,
}

impl Model {
    pub fn name(self) -> &'static str {
        match self {
            Self::Aucun => "Désactivée",
            Self::NafNet => "NAFNet · débruitage",
            Self::NafDeblur => "NAFNet GoPro · défloutage",
            Self::FastDvdNet => "FastDVDnet · vidéo",
            Self::FseNet => "FSENet · ombres du papier",
            Self::Tsrn => "TSRN · texte expérimental",
            Self::TextGestalt => "Text Gestalt · texte expérimental",
            Self::DocumentDenoise => "Document Denoising BC16",
            Self::HurrDeblur => "HurrDeBlur · traits flous",
            Self::UvDoc => "UVDoc",
            Self::Span => "SPAN ×2",
        }
    }

    fn file(self) -> &'static str {
        match self {
            Self::Aucun => "",
            Self::NafNet => "nafnet-sidd.onnx",
            Self::NafDeblur => "nafnet-gopro.onnx",
            Self::FastDvdNet => "fastdvdnet.onnx",
            Self::FseNet => "fsenet.onnx",
            Self::Tsrn => "tsrn.onnx",
            Self::TextGestalt => "text-gestalt.onnx",
            Self::DocumentDenoise => "doc-unet-bc16.onnx",
            Self::HurrDeblur => "hurr-deblur.onnx",
            Self::UvDoc => "uvdoc.onnx",
            Self::Span => "span-x2.onnx",
        }
    }

    pub fn is_text(self) -> bool {
        matches!(self, Self::Tsrn | Self::TextGestalt)
    }

    pub fn installed(self) -> bool {
        directory().is_some_and(|dir| dir.join(self.file()).is_file())
    }
}

fn directory() -> Option<PathBuf> {
    if cfg!(test) {
        return Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/neural"));
    }
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("neural"))
}

fn runtime_path() -> Option<PathBuf> {
    directory().map(|dir| dir.join("runtime").join("onnxruntime.dll"))
}

pub(crate) fn runtime_installed() -> bool {
    runtime_path().is_some_and(|path| path.is_file())
}

pub(crate) fn init() -> Result<(), String> {
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| {
        let runtime = runtime_path().ok_or("Dossier de modèles introuvable")?;
        if !runtime.is_file() {
            return Err("ONNX Runtime absent du dossier neural/runtime".into());
        }
        ort::init_from(runtime.to_string_lossy())
            .commit()
            .map(|_| ())
            .map_err(|error| error.to_string())
    })
    .clone()
}

type Restored = (RgbaImage, Arc<RgbaImage>, Instant);

#[derive(Default)]
pub struct Restorer {
    session: Option<(Model, Engine, Session, &'static str)>,
    frames: VecDeque<(Arc<RgbaImage>, Instant)>,
    blocked: Option<(u32, u32)>,
}

impl Restorer {
    pub fn reset_stream(&mut self) {
        self.frames.clear();
        self.blocked = None;
    }

    pub fn apply(
        &mut self,
        model: Model,
        engine: Engine,
        source: &Arc<RgbaImage>,
        received: Instant,
        still: bool,
        cancelled: impl Fn() -> bool,
    ) -> (Option<Restored>, Option<String>) {
        if model != Model::FastDvdNet {
            self.reset_stream();
        }
        if model == Model::Aucun || cancelled() {
            return (None, None);
        }
        let temporal = model == Model::FastDvdNet;
        if temporal == still {
            return (
                None,
                Some(if temporal {
                    "FastDVDnet utilise cinq trames du direct".into()
                } else {
                    format!("{} · fige l’image", model.name())
                }),
            );
        }
        if model.is_text() && source.width() < source.height() * 2 {
            return (
                None,
                Some("Ouvre ou capture une zone contenant un mot horizontal".into()),
            );
        }
        let dims = source.dimensions();
        let count = u64::from(dims.0) * u64::from(dims.1);
        if count > if temporal { 76_800 } else { 16_000_000 } {
            return (None, Some("Dimensions hors budget de restauration".into()));
        }
        if temporal {
            if self.blocked == Some(dims) {
                return (
                    None,
                    Some("FastDVDnet suspendu · délai de calcul dépassé".into()),
                );
            }
            if self.frames.back().is_some_and(|(frame, stamp)| {
                frame.dimensions() != dims
                    || received.saturating_duration_since(*stamp) > Duration::from_millis(200)
            }) {
                self.reset_stream();
            }
            if self
                .frames
                .back()
                .is_none_or(|(_, stamp)| *stamp != received)
            {
                self.frames.push_back((Arc::clone(source), received));
            }
            if self.frames.len() < 5 {
                return (
                    None,
                    Some(format!("FastDVDnet · {}/5 trames", self.frames.len())),
                );
            }
        }
        let (reference, stamp) = if temporal {
            (Arc::clone(&self.frames[2].0), self.frames[2].1)
        } else {
            (Arc::clone(source), received)
        };
        let result = self
            .run_full(model, engine, &reference, &cancelled)
            .or_else(|error| {
                if !cancelled()
                    && engine != Engine::Cpu
                    && self
                        .session
                        .as_ref()
                        .is_some_and(|(_, _, _, provider)| *provider == "DirectML")
                {
                    self.run_full(model, Engine::Cpu, &reference, &cancelled)
                } else {
                    Err(error)
                }
            });
        if temporal {
            self.frames.pop_front();
        }
        match result {
            Ok((restored, backend, solve)) => {
                if temporal && solve > Duration::from_millis(100) {
                    self.blocked = Some(dims);
                }
                (
                    Some((restored, reference, stamp)),
                    Some(format!(
                        "{} · {backend} · {:.1} ms",
                        model.name(),
                        solve.as_secs_f64() * 1000.0
                    )),
                )
            }
            Err(error) => {
                if temporal {
                    self.blocked = Some(dims);
                }
                (None, Some(format!("{} · {error}", model.name())))
            }
        }
    }

    fn run_full(
        &mut self,
        model: Model,
        engine: Engine,
        source: &RgbaImage,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(RgbaImage, &'static str, Duration), String> {
        if model == Model::UvDoc {
            let scale = (1600.0 / f64::from(source.width().max(source.height()))).min(1.0);
            let w = (f64::from(source.width()) * scale).round().max(16.0) as u32;
            let h = (f64::from(source.height()) * scale).round().max(16.0) as u32;
            if (w, h) == source.dimensions() {
                return self.run(model, engine, source);
            }
            let reduced = imageops::resize(source, w, h, imageops::FilterType::Triangle);
            return self.run(model, engine, &reduced);
        }
        if model == Model::Span {
            let start = Instant::now();
            let mut provider = "CPU";
            let result = crate::tiles::process(source, 2, 192, 24, |tile| {
                if cancelled() {
                    return Err("Calcul interrompu".into());
                }
                let (output, backend, _) = self.run(model, engine, tile)?;
                provider = backend;
                Ok(output)
            })?;
            if cancelled() {
                return Err("Calcul interrompu".into());
            }
            let mut bounded = crate::sr::bicubic(source, crate::sr::Model::Span);
            use rayon::prelude::*;
            bounded
                .par_chunks_exact_mut(4)
                .zip(result.par_chunks_exact(4))
                .for_each(|(pixel, model)| {
                    for c in 0..3 {
                        let delta = (i16::from(model[c]) - i16::from(pixel[c])).clamp(-16, 16);
                        pixel[c] = (i16::from(pixel[c]) + delta * 3 / 4).clamp(0, 255) as u8;
                    }
                });
            return Ok((bounded, provider, start.elapsed()));
        }
        if u64::from(source.width()) * u64::from(source.height()) <= 1_048_576 || model.is_text() {
            return self.run(model, engine, source);
        }
        let start = Instant::now();
        if model == Model::FseNet {
            // Estimate illumination across the whole page and keep the original fine detail.
            let (w, h) = source.dimensions();
            let small = imageops::thumbnail(source, 1000, 1000);
            let (corrected, backend, _) = self.run(model, engine, &small)?;
            let base = imageops::resize(&small, w, h, imageops::FilterType::CatmullRom);
            let corrected = imageops::resize(&corrected, w, h, imageops::FilterType::CatmullRom);
            let output = RgbaImage::from_fn(w, h, |x, y| {
                let mut pixel = *source.get_pixel(x, y);
                for c in 0..3 {
                    let correction = i16::from(corrected.get_pixel(x, y)[c])
                        - i16::from(base.get_pixel(x, y)[c]);
                    pixel[c] = (i16::from(pixel[c]) + correction).clamp(0, 255) as u8;
                }
                pixel
            });
            return Ok((output, backend, start.elapsed()));
        }
        let mut backend = "CPU";
        let result = crate::tiles::process(source, 1, 384, 32, |tile| {
            if cancelled() {
                return Err("Calcul interrompu".into());
            }
            let (output, provider, _) = self.run(model, engine, tile)?;
            backend = provider;
            Ok(output)
        })?;
        Ok((result, backend, start.elapsed()))
    }

    fn run(
        &mut self,
        model: Model,
        engine: Engine,
        source: &RgbaImage,
    ) -> Result<(RgbaImage, &'static str, Duration), String> {
        if self
            .session
            .as_ref()
            .is_none_or(|(current, backend, ..)| *current != model || *backend != engine)
        {
            self.session = Some(open(model, engine)?);
        }
        let (_, _, session, provider) = self.session.as_mut().ok_or("Session absente")?;
        let input = session.inputs.first().ok_or("Entrée ONNX absente")?;
        let ValueType::Tensor { shape, .. } = &input.input_type else {
            return Err("Entrée ONNX non tensorielle".into());
        };
        let expected = if model == Model::FastDvdNet { 15 } else { 3 };
        if session.inputs.len() != 1 || shape.len() != 4 || (shape[1] > 0 && shape[1] != expected) {
            return Err(format!(
                "Le graphe doit accepter NCHW avec {expected} canaux"
            ));
        }
        let (source_w, source_h) = source.dimensions();
        let alignment = match model {
            Model::FastDvdNet => 4,
            Model::FseNet => 32,
            Model::UvDoc => 1,
            _ => 16,
        };
        let aligned = |v: u32| v.div_ceil(alignment) * alignment;
        let w = u32::try_from(shape[3]).unwrap_or_else(|_| aligned(source_w));
        let h = u32::try_from(shape[2]).unwrap_or_else(|_| aligned(source_h));
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 4_194_304 {
            return Err("Taille du tenseur d’entrée hors limites".into());
        }
        let resize = (shape[3] > 0 && w != source_w) || (shape[2] > 0 && h != source_h);
        let frames: Vec<&RgbaImage> = if model == Model::FastDvdNet {
            self.frames
                .iter()
                .map(|(frame, _)| frame.as_ref())
                .collect()
        } else {
            vec![source]
        };
        let start = Instant::now();
        let mut data = Vec::with_capacity(w as usize * h as usize * expected as usize);
        for frame in frames {
            let scaled;
            let frame = if resize {
                scaled = imageops::resize(frame, w, h, imageops::FilterType::CatmullRom);
                &scaled
            } else {
                frame
            };
            for i in 0..3 {
                let channel = if model == Model::UvDoc { 2 - i } else { i };
                for y in 0..h {
                    for x in 0..w {
                        data.push(
                            f32::from(
                                frame
                                    .get_pixel(x.min(frame.width() - 1), y.min(frame.height() - 1))
                                    [channel],
                            ) / 255.0,
                        );
                    }
                }
            }
        }
        let input = Tensor::from_array(([1, expected as usize, h as usize, w as usize], data))
            .map_err(|e| e.to_string())?;
        let outputs = session
            .run(ort::inputs![input])
            .map_err(|e| e.to_string())?;
        let output = (0..outputs.len())
            .find_map(|index| {
                let value = &outputs[index];
                let (shape, data) = value.try_extract_tensor::<f32>().ok()?;
                (shape.len() == 4 && shape[0] == 1 && shape[1] >= 3).then_some((shape, data))
            })
            .ok_or("Sortie ONNX RGB introuvable")?;
        let (shape, values) = output;
        let out_w = u32::try_from(shape[3]).map_err(|_| "Largeur invalide")?;
        let out_h = u32::try_from(shape[2]).map_err(|_| "Hauteur invalide")?;
        let plane = u64::from(out_w) * u64::from(out_h);
        if plane == 0 || plane > 12_000_000 || values.len() < plane as usize * 3 {
            return Err("Sortie ONNX hors limites".into());
        }
        let scale = if model == Model::Span { 2 } else { 1 };
        if values.iter().any(|value| !value.is_finite()) {
            return Err("Sortie ONNX invalide".into());
        }
        if !model.is_text() && (out_w, out_h) != (w * scale, h * scale) {
            return Err("Dimensions de sortie inattendues".into());
        }
        let raw = RgbaImage::from_fn(out_w, out_h, |x, y| {
            let index = (y * out_w + x) as usize;
            let rgb = |c: usize| {
                (values[c * plane as usize + index].clamp(0.0, 1.0) * 255.0).round() as u8
            };
            image::Rgba([rgb(0), rgb(1), rgb(2), 255])
        });
        let mut restored = if model.is_text() {
            imageops::resize(
                &raw,
                source_w * 2,
                source_h * 2,
                imageops::FilterType::CatmullRom,
            )
        } else if resize {
            imageops::resize(&raw, source_w, source_h, imageops::FilterType::CatmullRom)
        } else {
            imageops::crop_imm(&raw, 0, 0, source_w * scale, source_h * scale).to_image()
        };
        if model == Model::UvDoc {
            return Ok((restored, provider, start.elapsed()));
        }
        let factor = if model.is_text() { 2 } else { scale };
        for (x, y, pixel) in restored.enumerate_pixels_mut() {
            pixel[3] = source.get_pixel(x / factor, y / factor)[3];
        }
        Ok((restored, provider, start.elapsed()))
    }
}

fn open(model: Model, engine: Engine) -> Result<(Model, Engine, Session, &'static str), String> {
    let path = directory()
        .ok_or("Dossier de modèles introuvable")?
        .join(model.file());
    if !path.is_file() {
        return Err(format!("Graphe ONNX absent · neural/{}", model.file()));
    }
    init()?;
    if engine != Engine::Cpu {
        if let Ok(session) = Session::builder().and_then(|b| {
            b.with_memory_pattern(false)?
                .with_parallel_execution(false)?
                .with_execution_providers([DirectMLExecutionProvider::default()
                    .build()
                    .error_on_failure()])?
                .commit_from_file(&path)
        }) {
            return Ok((model, engine, session, "DirectML"));
        }
    }
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
    let session = Session::builder()
        .and_then(|b| b.with_intra_threads(threads)?.commit_from_file(path))
        .map_err(|error| error.to_string())?;
    Ok((model, engine, session, "CPU"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Nécessite UVDoc, SPAN, BC16 et ONNX Runtime"]
    fn runs_new_document_models_at_odd_dimensions() {
        let mut worker = Restorer::default();
        let image = Arc::new(RgbaImage::from_fn(257, 193, |x, y| {
            let value = if (y + x / 37) % 21 < 2 { 72 } else { 234 };
            image::Rgba([value, value, value, 255])
        }));
        for (model, scale) in [
            (Model::DocumentDenoise, 1),
            (Model::HurrDeblur, 1),
            (Model::UvDoc, 1),
            (Model::Span, 2),
        ] {
            assert!(model.installed(), "{}", model.name());
            let (result, status) =
                worker.apply(model, Engine::Cpu, &image, Instant::now(), true, || false);
            println!("{status:?}");
            let (output, ..) = result.unwrap_or_else(|| panic!("{status:?}"));
            assert_eq!(output.dimensions(), (257 * scale, 193 * scale));
            assert!(output.pixels().all(|p| p[3] == 255));
            if scale == 1 {
                assert_ne!(output, *image);
            } else {
                assert_ne!(output, crate::sr::bicubic(&image, crate::sr::Model::Span));
            }
        }
    }

    #[test]
    #[ignore = "Nécessite les modèles ONNX et leur runtime Windows"]
    fn restores_with_installed_graphs() {
        let mut worker = Restorer::default();
        let still = Arc::new(RgbaImage::from_fn(128, 64, |x, y| {
            let value = 90 + ((x * 17 + y * 13) % 70) as u8;
            image::Rgba([value, value, value, 211])
        }));
        let start = Instant::now();
        for model in [
            Model::NafNet,
            Model::NafDeblur,
            Model::FseNet,
            Model::Tsrn,
            Model::TextGestalt,
        ] {
            if !model.installed() {
                continue;
            }
            let (result, status) = worker.apply(model, Engine::Cpu, &still, start, true, || false);
            println!("{status:?}");
            let (output, ..) = result.unwrap();
            let scale = if model.is_text() { 2 } else { 1 };
            assert_eq!(output.dimensions(), (128 * scale, 64 * scale));
            assert!(output.pixels().all(|p| p[3] == 211));
            assert_ne!(output, *still);
        }
        for index in 0..5 {
            let (result, status) = worker.apply(
                Model::FastDvdNet,
                Engine::Cpu,
                &still,
                start + Duration::from_millis(30 * index),
                false,
                || false,
            );
            if index < 4 {
                assert!(result.is_none());
            } else {
                let (output, _, stamp) = result.unwrap_or_else(|| panic!("{status:?}"));
                assert_eq!(stamp, start + Duration::from_millis(60));
                assert_eq!(output.dimensions(), still.dimensions());
                assert_ne!(output, *still);
                println!("{status:?}");
            }
        }
    }
}
