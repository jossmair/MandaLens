use crate::pipeline::luma;
use image::RgbaImage;
use rayon::prelude::*;
use std::time::{Duration, Instant};

pub const MAX_OUTPUT_PIXELS: u64 = 10_000_000;

pub struct Burst {
    started: Instant,
    pub target: u32,
}

impl Burst {
    pub fn new(target: u32, started: Instant) -> Self {
        Self { target, started }
    }

    pub fn ready(&self, observations: u32, now: Instant) -> bool {
        let timeout = Duration::from_millis(3_000 + u64::from(self.target) * 150);
        observations >= self.target || now.saturating_duration_since(self.started) >= timeout
    }
}

pub fn supports_double_size(image: &RgbaImage) -> bool {
    let (width, height) = image.dimensions();
    !image.is_empty() && u64::from(width) * u64::from(height) <= MAX_OUTPUT_PIXELS / 4
}

/// Refine the doubled image where three neighbouring samples identify a diagonal.
/// The correction is limited to luminance and stays within the captured local range.
pub fn enlarge_detail(source: &RgbaImage) -> RgbaImage {
    let mut result = crate::sr::bicubic(source, crate::sr::Model::Fsrcnn);
    let (w, h) = source.dimensions();
    result
        .par_chunks_exact_mut(w as usize * 8)
        .enumerate()
        .for_each(|(y, row)| {
            let y = y as u32;
            let sy = y / 2;
            let ty = if y.is_multiple_of(2) {
                sy.saturating_sub(1)
            } else {
                (sy + 1).min(h - 1)
            };
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x = x as u32;
                let sx = x / 2;
                let tx = if x.is_multiple_of(2) {
                    sx.saturating_sub(1)
                } else {
                    (sx + 1).min(w - 1)
                };
                let a = luma(&source[(sx, sy)].0);
                let b = luma(&source[(tx, sy)].0);
                let c = luma(&source[(sx, ty)].0);
                let d = luma(&source[(tx, ty)].0);
                let strength = (f32::from(b.abs_diff(c)) - f32::from(a.abs_diff(d)) - 12.0)
                    .clamp(0.0, 40.0)
                    / 40.0;
                let predicted = 0.75 * f32::from(a) + 0.25 * f32::from(d);
                let delta = ((predicted - f32::from(luma(pixel))) * 0.36 * strength)
                    .round()
                    .clamp(-7.0, 7.0) as i16;
                for channel in &mut pixel[..3] {
                    *channel = (i16::from(*channel) + delta).clamp(0, 255) as u8;
                }
            }
        });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn burst_finishes_with_stable_frames_or_at_the_deadline() {
        let now = Instant::now();
        let burst = Burst::new(8, now);
        assert!(!burst.ready(2, now));
        assert!(burst.ready(8, now));
        assert!(!burst.ready(1, now + Duration::from_secs(4)));
        assert!(burst.ready(1, now + Duration::from_millis(4_200)));
        assert!(burst.ready(0, now + Duration::from_secs(5)));
    }

    #[test]
    fn cpu_path_refines_a_diagonal_and_keeps_color_and_alpha() {
        let source = RgbaImage::from_fn(72, 64, |x, y| {
            let level = if x >= y { 220 } else { 35 };
            Rgba([level, level, level, 212])
        });
        let base = crate::sr::bicubic(&source, crate::sr::Model::Fsrcnn);
        let result = enlarge_detail(&source);
        assert_eq!(result.dimensions(), (144, 128));
        assert_ne!(result, base);
        assert!(result
            .pixels()
            .all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 212));
        assert!(result
            .pixels()
            .zip(base.pixels())
            .all(|(r, b)| r[0].abs_diff(b[0]) <= 7));
    }

    #[test]
    fn full_hd_can_double_but_4k_stays_native() {
        assert!(supports_double_size(&RgbaImage::new(1920, 1080)));
        assert!(!supports_double_size(&RgbaImage::new(3840, 2160)));
    }
}
