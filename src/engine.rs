use image::RgbaImage;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
pub enum Mode {
    #[default]
    Manuel,
    Eco,
    Equilibre,
    Qualite,
    Fidelite,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Analysis {
    pub mean: u8,
    pub low: u8,
    pub high: u8,
    pub clipped: f32,
    pub detail: f32,
    pub noise: f32,
}

pub fn analyze(image: &RgbaImage) -> Analysis {
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 {
        return Analysis::default();
    }
    let step = (w.max(h) / 96).max(1) as usize;
    let mut hist = [0u32; 256];
    let (mut sum, mut count, mut gradient, mut noise) = (0u64, 0u32, 0u64, 0u64);
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let gray = |x, y| crate::pipeline::luma(&image.get_pixel(x, y).0);
            let value = gray(x, y);
            let right = gray((x + 1).min(w - 1), y);
            let below = gray(x, (y + 1).min(h - 1));
            let first = value.abs_diff(right);
            let second = value.abs_diff(below);
            gradient += u64::from(first) + u64::from(second);
            if first < 14 && second < 14 {
                noise += u64::from(first.min(second));
            }
            hist[usize::from(value)] += 1;
            sum += u64::from(value);
            count += 1;
        }
    }
    let percentile = |limit| {
        let mut seen = 0;
        hist.iter()
            .position(|&n| {
                seen += n;
                seen >= limit
            })
            .unwrap_or(255) as u8
    };
    Analysis {
        mean: (sum / u64::from(count)) as u8,
        low: percentile((count / 20).max(1)),
        high: percentile((count - count / 20).max(1)),
        clipped: (hist[250..].iter().sum::<u32>() + hist[..6].iter().sum::<u32>()) as f32
            / count as f32,
        detail: gradient as f32 / (2.0 * count as f32),
        noise: noise as f32 / count as f32,
    }
}

pub fn tune(settings: &mut crate::pipeline::Settings, analysis: Analysis, slow: bool) {
    if settings.engine_mode == Mode::Manuel {
        return;
    }
    use crate::pipeline::Noise;
    let limited = settings.engine_mode == Mode::Eco || slow;
    let fidelity = settings.engine_mode == Mode::Fidelite;
    if fidelity {
        settings.neural = false;
        settings.clahe = settings.clahe.min(0.2);
        settings.sharpen = settings.sharpen.min(0.35);
    }
    let ramp = |value: f32, low: f32, high: f32| {
        let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mean = f32::from(analysis.mean);
    let highlight = ramp(mean, 154.0, 192.0) * ramp(f32::from(analysis.low), 48.0, 82.0);
    settings.highlight_recovery = settings
        .highlight_recovery
        .max(highlight * if fidelity { 0.36 } else { 0.65 });
    settings.gamma = settings
        .gamma
        .max(1.0 + 0.18 * (1.0 - ramp(mean, 70.0, 110.0)));
    let dynamic = f32::from(analysis.high.saturating_sub(analysis.low));
    settings.contrast = settings
        .contrast
        .max(1.0 + 0.10 * (1.0 - ramp(dynamic, 82.0, 122.0)) * (1.0 - ramp(mean, 150.0, 180.0)));
    settings.temporal = settings.temporal.max(0.30 * ramp(analysis.noise, 1.8, 3.2));
    if settings.engine_mode == Mode::Qualite && !limited {
        settings.sharpen = settings
            .sharpen
            .max(0.26 * (1.0 - ramp(analysis.detail, 1.0, 3.6)));
    }
    if limited {
        settings.clahe = 0.0;
        settings.sharpen = 0.0;
        settings.shadows = 0.0;
        settings.noise = Noise::Aucun;
    }
}

#[derive(Default)]
pub struct Exposure {
    reference: Option<f32>,
    previous: Option<Analysis>,
}

impl Exposure {
    pub fn apply(&mut self, image: &mut RgbaImage, enabled: bool) {
        if !enabled || image.is_empty() {
            *self = Self::default();
            return;
        }
        let now = analyze(image);
        let mean = f32::from(now.mean);
        let current_span = now.high.saturating_sub(now.low);
        let reference = match (self.reference, self.previous) {
            (Some(reference), Some(previous))
                if previous.mean.abs_diff(now.mean) <= 34
                    && previous
                        .high
                        .saturating_sub(previous.low)
                        .abs_diff(current_span)
                        < 20 =>
            {
                reference + (mean - reference) * 0.11
            }
            _ => mean,
        };
        self.previous = Some(now);
        self.reference = Some(reference);
        let correction = (reference - mean).clamp(-14.0, 14.0).round() as i16;
        if correction != 0 {
            image.par_chunks_exact_mut(4).for_each(|pixel| {
                for value in &mut pixel[..3] {
                    *value = (i16::from(*value) + correction).clamp(0, 255) as u8;
                }
            });
        }
    }
}
#[derive(Default)]
pub struct Fusion {
    history: Option<RgbaImage>,
}

impl Fusion {
    pub fn apply(&mut self, frame: &mut RgbaImage, strength: f32) {
        let scale = (strength.clamp(0.0, 1.0) * 128.0).round() as u16;
        if scale == 0 || frame.is_empty() {
            self.history = None;
            return;
        }
        if let Some(previous) = self
            .history
            .as_ref()
            .filter(|h| h.dimensions() == frame.dimensions())
        {
            frame
                .par_chunks_exact_mut(4)
                .zip(previous.par_chunks_exact(4))
                .for_each(|(current, old)| {
                    let change = current[..3]
                        .iter()
                        .zip(old)
                        .map(|(a, b)| a.abs_diff(*b))
                        .max()
                        .unwrap_or(0);
                    if change < 12 {
                        let weight = scale * (12 - u16::from(change)) / 12;
                        for (a, &b) in current[..3].iter_mut().zip(old) {
                            *a = ((u16::from(*a) * (256 - weight) + u16::from(b) * weight + 128)
                                >> 8) as u8;
                        }
                    }
                });
        }
        self.history = Some(frame.clone());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn exposure_stabilizes_alternating_light_and_resets_for_a_scene_change() {
        let mut exposure = Exposure::default();
        let frame = |v| RgbaImage::from_pixel(8, 8, image::Rgba([v, v, v, 255]));
        let mut base = frame(108);
        let mut flash = frame(126);
        exposure.apply(&mut base, true);
        exposure.apply(&mut flash, true);
        assert_eq!(base.get_pixel(0, 0)[0], 108);
        assert!(flash.get_pixel(0, 0)[0].abs_diff(108) <= 5);
        let mut new_scene = frame(195);
        exposure.apply(&mut new_scene, true);
        assert_eq!(new_scene.get_pixel(0, 0)[0], 195);
    }

    use super::*;
    #[test]
    fn fusion_smooths_noise_without_reusing_a_changed_stroke() {
        let mut fusion = Fusion::default();
        let mut first = RgbaImage::from_pixel(10, 10, image::Rgba([200, 200, 200, 255]));
        fusion.apply(&mut first, 1.0);
        let mut next = RgbaImage::from_pixel(10, 10, image::Rgba([194, 194, 194, 255]));
        next.put_pixel(3, 3, image::Rgba([135, 135, 135, 255]));
        fusion.apply(&mut next, 1.0);
        assert!(next[(0, 0)][0] > 194);
        assert_eq!(next[(3, 3)][0], 135);
    }
}
