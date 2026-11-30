use crate::pipeline::luma;
use image::RgbaImage;
use rayon::prelude::*;

pub const PROFILE: &str = "direct-net";
pub const FAST_AI: &str = "direct-ia-rapide";
pub const DETAIL_AI: &str = "direct-ia-detail";
const COLUMNS: usize = 32;
const ROWS: usize = 24;
const CELLS: usize = COLUMNS * ROWS;

pub fn canonical_profile(id: &str) -> &str {
    match id {
        "hd-auto" | "hd-direct" | "hd-live-x2" | FAST_AI | DETAIL_AI => PROFILE,
        _ => id,
    }
}

#[derive(Default)]
pub struct Direct {
    size: (u32, u32),
    light_x: Vec<AxisSample>,
    light_y: Vec<AxisSample>,
    luma: Vec<u8>,
}

#[derive(Clone, Copy)]
struct AxisSample {
    left: usize,
    right: usize,
    weight: i32,
}

fn axis_map(size: usize, cells: usize) -> Vec<AxisSample> {
    (0..size)
        .map(|i| {
            // Interpolate between the centres of consecutive lighting cells.
            let position = (((2 * i + 1) * cells * 128 / size) as i32 - 128)
                .clamp(0, (cells as i32 - 1) * 256);
            let left = (position / 256) as usize;
            AxisSample {
                left,
                right: (left + 1).min(cells - 1),
                weight: position % 256,
            }
        })
        .collect()
}

fn interpolate(left: i32, right: i32, weight: i32) -> i32 {
    (left * (256 - weight) + right * weight + 128) / 256
}

fn percentile(hist: &[u32; 256], count: u32, percent: u32) -> u8 {
    let mut remaining = (count * percent).div_ceil(100).max(1);
    hist.iter()
        .position(|&value| {
            remaining = remaining.saturating_sub(value);
            remaining == 0
        })
        .unwrap_or(255) as u8
}

struct Tone {
    gains: [i32; CELLS],
    tone: [i32; 256],
    noise: i32,
}

fn tone(image: &RgbaImage, gray: &[u8]) -> Tone {
    let width = image.width() as usize;
    let height = image.height() as usize;
    let pixels = image.as_raw().as_chunks::<4>().0;
    let step = (width.max(height) / 280).max(1);
    let mut tile_hist = [[0u16; 64]; CELLS];
    let mut counts = [0u32; CELLS];
    let mut tile_chroma = [0u32; CELLS];
    let mut neutral = 0u32;
    let mut total = 0u32;
    let mut hist = [0u32; 256];
    let (mut flat_diff, mut flat_count) = (0u32, 0u32);
    let (mut across, mut downwards) = (0u32, 0u32);
    for y in (0..height).step_by(step) {
        let row = y * width;
        for x in (0..width).step_by(step) {
            let [r, g, b, a] = pixels[row + x];
            if a == 0 {
                continue;
            }
            let value = gray[row + x];
            let chroma = r.max(g).max(b) - r.min(g).min(b);
            let cell = (y * ROWS / height) * COLUMNS + x * COLUMNS / width;
            let right = value.abs_diff(gray[row + (x + 1).min(width - 1)]);
            let down = value.abs_diff(gray[(y + 1).min(height - 1) * width + x]);
            across += u32::from(right >= 10);
            downwards += u32::from(down >= 10);
            if right <= 20 && down <= 20 {
                flat_diff += u32::from(right.min(down));
                flat_count += 1;
            }
            counts[cell] += 1;
            tile_hist[cell][usize::from(value) / 4] += 1;
            tile_chroma[cell] += u32::from(chroma);
            hist[value as usize] += 1;
            total += 1;
            neutral += u32::from(chroma <= 38 && value >= 104);
        }
    }
    let white = f32::from(percentile(&hist, total, 95));
    let black = f32::from(percentile(&hist, total, 5));
    let middle = f32::from(percentile(&hist, total, 50));
    let whites = std::array::from_fn::<_, CELLS, _>(|i| {
        if counts[i] == 0 {
            white as u8
        } else {
            let mut remaining = (counts[i] * 4).div_ceil(5);
            let bin = tile_hist[i]
                .iter()
                .position(|&count| {
                    remaining = remaining.saturating_sub(u32::from(count));
                    remaining == 0
                })
                .unwrap_or(63);
            (bin * 4 + 2) as u8
        }
    });
    let mut ordered = whites;
    let paper_white = f32::from(*ordered.select_nth_unstable(CELLS * 4 / 5).1);
    // A large soft boundary can be part of the subject. Only estimate a page's
    // lighting when fine transitions are present in both directions.
    let crossing_edges = across.min(downwards) as f32 / total.max(1) as f32;
    let document_detail = ((crossing_edges - 0.004) / 0.014).clamp(0.0, 1.0);
    let paper = ((neutral as f32 / total.max(1) as f32 - 0.43) / 0.25).clamp(0.0, 1.0)
        * ((paper_white - 132.0) / 48.0).clamp(0.0, 1.0)
        * document_detail;
    let gains = std::array::from_fn(|i| {
        let local = f32::from(whites[i]);
        let colour = tile_chroma[i] as f32 / counts[i].max(1) as f32;
        let confidence =
            ((68.0 - colour) / 40.0).clamp(0.0, 1.0) * ((local - 22.0) / 22.0).clamp(0.0, 1.0);
        let gain = ((paper_white - 7.0) / local.max(50.0) - 1.0).clamp(-0.11, 2.0);
        (256.0 * (1.0 + gain * confidence * paper)).round() as i32
    });

    let missing_contrast = ((170.0 - (white - black)) / 170.0).clamp(0.0, 0.80);
    let contrast = missing_contrast * (0.18 + 0.30 * (1.0 - paper));
    let pivot = middle.clamp(88.0, 179.0);
    let lift = ((110.0 - middle) * 0.26).clamp(0.0, 18.0)
        + ((199.0 - white) * 0.10).clamp(0.0, 10.0) * (1.0 - paper);
    let tone = std::array::from_fn(|i| {
        let value = i as f32;
        let weight = (value * (255.0 - value) / 13_200.0).clamp(0.0, 1.0);
        (((value - pivot) * contrast + lift) * weight)
            .clamp(-20.0, 32.0)
            .round() as i32
    });
    let noise = (6 + flat_diff as i32 * 4 / flat_count.max(1) as i32).clamp(6, 24);
    Tone { gains, tone, noise }
}

impl Direct {
    pub fn apply(&mut self, image: &mut RgbaImage) {
        if image.is_empty() {
            return;
        }
        let (width, height) = (image.width() as usize, image.height() as usize);
        if self.size != image.dimensions() {
            self.size = image.dimensions();
            self.light_x = axis_map(width, COLUMNS);
            self.light_y = axis_map(height, ROWS);
        }
        self.luma.resize(width * height, 0);
        self.luma
            .par_iter_mut()
            .zip(image.par_chunks_exact(4))
            .with_min_len(4096)
            .for_each(|(value, pixel)| *value = luma(pixel));

        let effect = tone(image, &self.luma);
        let gray = &self.luma;
        image
            .par_chunks_exact_mut(width * 4)
            .with_min_len(12)
            .enumerate()
            .for_each(|(y, row)| {
                let blend = self.light_y[y];
                let gains: [i32; COLUMNS] = std::array::from_fn(|i| {
                    interpolate(
                        effect.gains[blend.left * COLUMNS + i],
                        effect.gains[blend.right * COLUMNS + i],
                        blend.weight,
                    )
                });
                let above = &gray[y.saturating_sub(1) * width..][..width];
                let center = &gray[y * width..][..width];
                let below = &gray[(y + 1).min(height - 1) * width..][..width];
                for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let y = i32::from(center[x]);
                    let north = i32::from(above[x]);
                    let south = i32::from(below[x]);
                    let west = i32::from(center[x.saturating_sub(1)]);
                    let east = i32::from(center[(x + 1).min(width - 1)]);
                    let low = y.min(north.min(south)).min(west.min(east));
                    let high = y.max(north.max(south)).max(west.max(east));
                    let span = high - low;
                    let residual = (4 * y - north - south - west - east) / 4;
                    // Smooth flat noise. On real edges, steepen only the captured gradient.
                    let adjusted = if span < effect.noise {
                        y - 3 * residual / 5
                    } else {
                        let strength = (span - effect.noise).clamp(0, 20);
                        let detail = (residual * strength / 20).clamp(-10, 10);
                        (y + detail).clamp(low, high)
                    };
                    let blend = self.light_x[x];
                    let gain = interpolate(gains[blend.left], gains[blend.right], blend.weight);
                    let target =
                        ((adjusted * gain + 128) / 256 + effect.tone[y as usize]).clamp(0, 255);
                    // Shift all colour channels equally, stopping before any channel clips.
                    let [r, g, b, _] = *pixel;
                    let lift = (target - y).clamp(
                        -i32::from(r.min(g).min(b)),
                        255 - i32::from(r.max(g).max(b)),
                    );
                    for channel in &mut pixel[..3] {
                        *channel = (i32::from(*channel) + lift) as u8;
                    }
                }
            });
    }
}

#[cfg(test)]
#[path = "direct_tests.rs"]
mod tests;
