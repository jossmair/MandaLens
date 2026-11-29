use image::{imageops, RgbaImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

pub const MAX_PIXELS: u64 = 300_000;
const WEIGHTS: &[u8] = include_bytes!("../assets/models/fsrcnn-x2.f32");
const FSRCNN_SHAPES: [(usize, usize, usize); 8] = [
    (5, 1, 56),
    (1, 56, 12),
    (3, 12, 12),
    (3, 12, 12),
    (3, 12, 12),
    (3, 12, 12),
    (1, 12, 56),
    (1, 56, 4),
];

const ESPCN_X2_WEIGHTS: &[u8] = include_bytes!("../assets/models/espcn-x2.f32");
const ESPCN_X2_SHAPES: [(usize, usize, usize); 3] = [(5, 1, 64), (3, 64, 32), (3, 32, 4)];
const ESPCN_WEIGHTS: &[u8] = include_bytes!("../assets/models/espcn-x3.f32");
const ESPCN_SHAPES: [(usize, usize, usize); 4] = [(5, 1, 64), (3, 64, 64), (3, 64, 32), (3, 32, 9)];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum Model {
    #[default]
    Aucun,
    Fsrcnn,
    Espcn,
    RealEsrgan,
    EspcnX2,
    Span,
}

impl Model {
    pub fn scale(self) -> u32 {
        match self {
            Self::Aucun => 1,
            Self::Fsrcnn | Self::EspcnX2 | Self::Span => 2,
            Self::Espcn => 3,
            Self::RealEsrgan => 4,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Aucun => "Désactivé",
            Self::Fsrcnn => "FSRCNN ×2",
            Self::Espcn => "ESPCN ×3",
            Self::EspcnX2 => "ESPCN ×2",
            Self::Span => "SPAN ×2",
            Self::RealEsrgan => "Real-ESRGAN ×4",
        }
    }

    pub fn pixel_limit(self, still: bool) -> u64 {
        match (self, still) {
            (Self::Fsrcnn, true) => MAX_PIXELS,
            (Self::Espcn | Self::EspcnX2, true) => 65_536,
            (Self::Span, true) => 300_000,
            (Self::Fsrcnn, false) => 49_152,
            (Self::Espcn | Self::EspcnX2, false) => 12_288,
            (Self::RealEsrgan, true) => 1_000_000,
            (Self::Aucun, _) | (Self::RealEsrgan | Self::Span, false) => 0,
        }
    }

    pub(crate) fn layers(self) -> Option<&'static [Layer]> {
        static FSRCNN: OnceLock<Option<Vec<Layer>>> = OnceLock::new();
        static ESPCN_X2: OnceLock<Option<Vec<Layer>>> = OnceLock::new();
        static ESPCN: OnceLock<Option<Vec<Layer>>> = OnceLock::new();
        match self {
            Self::Aucun | Self::RealEsrgan | Self::Span => None,
            Self::Fsrcnn => FSRCNN.get_or_init(|| decode(WEIGHTS, self)).as_deref(),
            Self::Espcn => ESPCN.get_or_init(|| decode(ESPCN_WEIGHTS, self)).as_deref(),
            Self::EspcnX2 => ESPCN_X2
                .get_or_init(|| decode(ESPCN_X2_WEIGHTS, self))
                .as_deref(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Activation {
    Linear,
    Relu,
    Prelu,
    Tanh,
}
pub(crate) struct Layer {
    pub(crate) kernel: usize,
    pub(crate) inputs: usize,
    pub(crate) outputs: usize,
    pub(crate) weights: Vec<f32>,
    pub(crate) bias: Vec<f32>,
    pub(crate) slope: Vec<f32>,
    pub(crate) activation: Activation,
}

fn decode(bytes: &[u8], model: Model) -> Option<Vec<Layer>> {
    let (header, shapes): (&[u8], &[(usize, usize, usize)]) = match model {
        Model::Fsrcnn => (b"MLSR\x01\0\0\0", &FSRCNN_SHAPES),
        Model::Espcn => (b"MLSR\x02\0\0\0", &ESPCN_SHAPES),
        Model::EspcnX2 => (b"MLSR\x03\0\0\0", &ESPCN_X2_SHAPES),
        Model::Aucun | Model::RealEsrgan | Model::Span => return None,
    };
    if bytes.get(..8)? != header || !bytes[8..].len().is_multiple_of(4) {
        return None;
    }
    let values = bytes[8..]
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect::<Vec<_>>();
    if values.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let mut values = values.as_slice();
    let mut layers = Vec::new();
    for (index, &(kernel, inputs, outputs)) in shapes.iter().enumerate() {
        let final_layer = index + 1 == shapes.len();
        let fs = model == Model::Fsrcnn;
        let activation = if final_layer {
            if model == Model::EspcnX2 {
                Activation::Tanh
            } else {
                Activation::Linear
            }
        } else if fs {
            Activation::Prelu
        } else {
            Activation::Relu
        };
        let (weights, tail) = values.split_at_checked(kernel * kernel * inputs * outputs)?;
        let (bias, tail) = tail.split_at_checked(if fs && final_layer { 1 } else { outputs })?;
        let (slope, tail) = tail.split_at_checked(if fs && !final_layer { outputs } else { 0 })?;
        values = tail;
        layers.push(Layer {
            kernel,
            inputs,
            outputs,
            weights: weights.to_vec(),
            bias: bias.to_vec(),
            slope: slope.to_vec(),
            activation,
        });
    }
    values.is_empty().then_some(layers)
}

fn convolution(input: &[f32], width: usize, height: usize, layer: &Layer) -> Vec<f32> {
    let mut output = vec![0.0; width * height * layer.outputs];
    let pad = layer.kernel / 2;
    output
        .par_chunks_exact_mut(width * layer.outputs)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, pixel) in row.chunks_exact_mut(layer.outputs).enumerate() {
                if layer.bias.len() == 1 {
                    pixel.fill(layer.bias[0]);
                } else {
                    pixel.copy_from_slice(&layer.bias);
                }
                for ky in 0..layer.kernel {
                    let Some(iy) = (y + ky).checked_sub(pad).filter(|iy| *iy < height) else {
                        continue;
                    };
                    for kx in 0..layer.kernel {
                        let Some(ix) = (x + kx).checked_sub(pad).filter(|ix| *ix < width) else {
                            continue;
                        };
                        let idx = (iy * width + ix) * layer.inputs;
                        let offset = (ky * layer.kernel + kx) * layer.inputs * layer.outputs;
                        let weights = &layer.weights[offset..][..layer.inputs * layer.outputs];
                        for (&sample, coeffs) in input[idx..][..layer.inputs]
                            .iter()
                            .zip(weights.chunks_exact(layer.outputs))
                        {
                            for (value, &weight) in pixel.iter_mut().zip(coeffs) {
                                *value += sample * weight;
                            }
                        }
                    }
                }
                match layer.activation {
                    Activation::Linear => {}
                    Activation::Tanh => pixel.iter_mut().for_each(|v| *v = v.tanh()),
                    Activation::Relu => pixel.iter_mut().for_each(|v| *v = v.max(0.0)),
                    Activation::Prelu => {
                        for (value, &slope) in pixel.iter_mut().zip(&layer.slope) {
                            if *value < 0.0 {
                                *value *= slope;
                            }
                        }
                    }
                }
            }
        });
    output
}

pub fn enhance(source: &RgbaImage, model: Model) -> Result<RgbaImage, &'static str> {
    let (w, h) = source.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > model.pixel_limit(true) {
        return Err("Dimensions hors budget pour le modèle");
    }
    let layers = model.layers().ok_or("Poids du modèle invalides")?;
    let mut signal = luminance(source);
    for layer in layers {
        signal = convolution(&signal, w as usize, h as usize, layer);
    }
    Ok(compose(source, model, &signal))
}

fn luma(p: &[u8]) -> f32 {
    (0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])) / 255.0
}

pub(crate) fn luminance(source: &RgbaImage) -> Vec<f32> {
    source
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| luma(pixel))
        .collect()
}

pub(crate) fn compose(source: &RgbaImage, model: Model, signal: &[f32]) -> RgbaImage {
    let w = source.width();
    let scale = model.scale() as usize;
    let mut result = bicubic(source, model);
    let stride = w as usize * scale;
    result
        .par_chunks_exact_mut(stride * 4)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let sharp = signal[((y / scale) * w as usize + x / scale) * scale * scale
                    + (y % scale) * scale
                    + x % scale];
                // Bound the learned luminance residual relative to the bicubic reference.
                let delta = ((sharp - luma(pixel)) * 255.0).clamp(-14.0, 14.0) * 0.75;
                for channel in &mut pixel[..3] {
                    *channel = (f32::from(*channel) + delta).round().clamp(0.0, 255.0) as u8;
                }
            }
        });
    result
}

pub fn bicubic(source: &RgbaImage, model: Model) -> RgbaImage {
    let scale = model.scale();
    imageops::resize(
        source,
        source.width() * scale,
        source.height() * scale,
        imageops::FilterType::CatmullRom,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn espcn_matches_scale_and_retains_alpha() {
        let model = Model::Espcn;
        let input = RgbaImage::from_fn(12, 8, |x, y| {
            let v = ((x * 21 + y * 7) % 255) as u8;
            image::Rgba([v, v, v, 255])
        });
        let output = enhance(&input, model).unwrap();
        assert_eq!(output.dimensions(), (36, 24));
        let reference = bicubic(&input, model);
        assert_ne!(output, reference);
        assert!(output.pixels().all(|p| p[3] == 255));
        assert!(decode(ESPCN_WEIGHTS, Model::Fsrcnn).is_none());
        let output = enhance(&input, Model::EspcnX2).unwrap();
        assert_eq!(output.dimensions(), (24, 16));
        assert_ne!(output, bicubic(&input, Model::EspcnX2));
    }

    #[test]
    fn actual_weights_double_dimensions_and_bound_residual() {
        let input = RgbaImage::from_fn(32, 24, |x, y| {
            let v = ((x * 8 + y * 11) % 255) as u8;
            image::Rgba([v, v, v, 255])
        });
        let start = std::time::Instant::now();
        let actual = enhance(&input, Model::Fsrcnn).unwrap();
        println!(
            "FSRCNN ×2 sur 32 × 24 : {:.2} ms",
            start.elapsed().as_secs_f64() * 1000.0
        );
        let reference = imageops::resize(&input, 64, 48, imageops::FilterType::CatmullRom);
        assert_eq!(actual.dimensions(), (64, 48));
        assert_ne!(actual, reference);
        assert!(actual
            .as_raw()
            .iter()
            .zip(reference.as_raw())
            .all(|(a, b)| a.abs_diff(*b) <= 11));
        assert!(decode(&WEIGHTS[..100], Model::Fsrcnn).is_none());
    }
}
