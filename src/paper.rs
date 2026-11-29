use crate::pipeline::luma;
use image::RgbaImage;
use rayon::prelude::*;

/// Retain only the broad lighting change predicted by a restoration model.
/// The text and grid always come from the source pixels.
pub fn keep_ink(source: &RgbaImage, corrected: &mut RgbaImage) {
    if corrected.dimensions() != source.dimensions() || source.is_empty() {
        return;
    }
    use image::imageops::{resize, thumbnail, FilterType};
    let (width, height) = source.dimensions();
    let base = resize(
        &thumbnail(source, 64, 48),
        width,
        height,
        FilterType::Triangle,
    );
    let prediction = resize(
        &thumbnail(corrected, 64, 48),
        width,
        height,
        FilterType::Triangle,
    );
    corrected
        .par_chunks_exact_mut(4)
        .zip(source.par_chunks_exact(4))
        .zip(base.par_chunks_exact(4).zip(prediction.par_chunks_exact(4)))
        .for_each(|((out, raw), (light, target))| {
            for c in 0..3 {
                let shift = i16::from(target[c]) - i16::from(light[c]);
                out[c] = (i16::from(raw[c]) + shift.clamp(-18, 85)).clamp(0, 255) as u8;
            }
            out[3] = raw[3];
        });
}

/// Retain fine coloured and high-contrast strokes when blending a denoising prediction.
pub fn protect_strokes(raw: &RgbaImage, prediction: &mut RgbaImage) {
    if raw.dimensions() != prediction.dimensions() {
        return;
    }
    let (w, h) = raw.dimensions();
    let neighbours = [(0, 1), (1, 0), (0, -1), (-1, 0)];
    prediction
        .par_chunks_exact_mut(4)
        .enumerate()
        .for_each(|(index, pixel)| {
            let (x, y) = (index as u32 % w, index as u32 / w);
            let source = &raw[(x, y)].0;
            let l = luma(source);
            let local = neighbours
                .iter()
                .map(|&(dx, dy)| {
                    luma(
                        &raw[(
                            x.saturating_add_signed(dx).min(w - 1),
                            y.saturating_add_signed(dy).min(h - 1),
                        )]
                            .0,
                    )
                })
                .max()
                .unwrap_or(l);
            let colour = source[..3].iter().max().unwrap() - source[..3].iter().min().unwrap();
            let protection = f32::from(colour.max(local.saturating_sub(l)));
            let mix = (0.62 - 0.02 * protection).clamp(0.08, 0.62);
            for c in 0..3 {
                let shift = (f32::from(pixel[c]) - f32::from(source[c])).clamp(-16.0, 16.0);
                pixel[c] = (f32::from(source[c]) + shift * mix)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            pixel[3] = source[3];
        });
}

/// Estimate paper colour from the bright pixels in each neighbourhood. Ink and
/// grid lines take up a small fraction of each tile and stay out of the estimate.
pub fn improve(image: &mut RgbaImage) {
    correct(image, 1.0, false);
}

/// Balance uneven illumination toward the page's own brighter paper tone.
pub fn natural(image: &mut RgbaImage) {
    correct(image, 0.0, false);
}

pub fn notebook(image: &mut RgbaImage, page_detected: bool) {
    correct(image, if page_detected { 1.0 } else { 0.20 }, false);
}

pub fn classic(image: &mut RgbaImage) {
    correct(image, 1.0, true);
}

fn correct(image: &mut RgbaImage, whitening: f32, classic: bool) {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return;
    }
    let tile = (width.min(height) / 12).clamp(24, 104);
    let columns = width.div_ceil(tile);
    let rows = height.div_ceil(tile);
    let mut paper = Vec::with_capacity((columns * rows) as usize);
    for row in 0..rows {
        for column in 0..columns {
            let left = column * tile;
            let top = row * tile;
            let right = (left + tile).min(width);
            let bottom = (top + tile).min(height);
            let samples = || {
                (top..bottom)
                    .step_by(2)
                    .flat_map(|y| (left..right).step_by(2).map(move |x| (x, y)))
            };
            let mut hist = [0u32; 256];
            let mut count = 0u32;
            for (x, y) in samples() {
                hist[usize::from(luma(&image.get_pixel(x, y).0))] += 1;
                count += 1;
            }
            let mut seen = 0;
            let percentile = hist
                .iter()
                .position(|n| {
                    seen += n;
                    seen >= (count * 4).div_ceil(5)
                })
                .unwrap_or(255) as u8;
            let mut sum = [0.0; 3];
            let mut selected = 0;
            for (x, y) in samples() {
                let pixel = image.get_pixel(x, y);
                if luma(&pixel.0).abs_diff(percentile) <= 5 {
                    for (total, value) in sum.iter_mut().zip(pixel.0) {
                        *total += f32::from(value);
                    }
                    selected += 1;
                }
            }
            paper.push(sum.map(|value| value / selected.max(1) as f32));
        }
    }

    let target = if whitening < 1.0 {
        let mut levels = paper
            .iter()
            .map(|p| 0.212 * p[0] + 0.715 * p[1] + 0.073 * p[2])
            .collect::<Vec<_>>();
        let index = levels.len() * 4 / 5;
        *levels.select_nth_unstable_by(index, f32::total_cmp).1
    } else {
        247.0
    };
    let centres = |coord: usize, count: u32, size: u32| {
        let centre = |i: u32| (i * tile) as f32 + ((size - i * tile).min(tile) - 1) as f32 * 0.5;
        let a = ((coord as f32 / tile as f32 - 0.5).floor().max(0.0) as u32).min(count - 1);
        let b = (a + 1).min(count - 1);
        let blend = ((coord as f32 - centre(a)) / (centre(b) - centre(a)).max(1.0)).clamp(0.0, 1.0);
        (a, b, blend)
    };
    let get = |x: u32, y: u32| paper[(y * columns + x) as usize];
    image
        .par_chunks_exact_mut(width as usize * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let (y0, y1, ty) = centres(y, rows, height);
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x0, x1, tx) = centres(x, columns, width);
                let (a, b, c, d) = (get(x0, y0), get(x1, y0), get(x0, y1), get(x1, y1));
                let local: [f32; 3] = std::array::from_fn(|i| {
                    let upper = a[i] + (b[i] - a[i]) * tx;
                    let lower = c[i] + (d[i] - c[i]) * tx;
                    upper + (lower - upper) * ty
                });
                let background = 0.212 * local[0] + 0.715 * local[1] + 0.073 * local[2];
                let raw = 0.212 * f32::from(pixel[0])
                    + 0.715 * f32::from(pixel[1])
                    + 0.073 * f32::from(pixel[2]);
                let gain = if whitening < 1.0 {
                    let span = local.iter().copied().fold(0., f32::max)
                        - local.iter().copied().fold(255., f32::min);
                    let neutral = ((62. - span) / 36.).clamp(0., 1.);
                    1. + ((target / background.max(64.) - 1.).clamp(-0.12, 0.80)) * neutral
                } else {
                    1.0
                };
                if whitening == 0.0 {
                    for c in &mut pixel[..3] {
                        *c = (f32::from(*c) * gain).round() as u8;
                    }
                    continue;
                }
                let deficit = background - raw;
                let ink = deficit.max(0.0);
                let white = if classic { 255.0 } else { 247.0 };
                let darkness = if classic {
                    (deficit - 2.5).max(0.0) * (255.0 / background.max(90.0)) * 1.18
                } else {
                    ink * (target / background.max(100.0)).min(2.10)
                        * (1.02 + 0.15 * (ink / 10.0).clamp(0.0, 1.0))
                };
                let highlight = if classic {
                    0.0
                } else {
                    (-deficit).max(0.0) * 0.42
                };
                let weight = ((background - 55.0) / 35.0).clamp(0.0, 1.0);
                for (i, channel) in pixel[..3].iter_mut().enumerate() {
                    // Remove the paper's colour cast while preserving the ink's own colour.
                    let difference = local[i] - f32::from(*channel) - deficit;
                    let chroma = if difference.abs() > 3.0 {
                        difference * 1.12
                    } else {
                        0.0
                    };
                    let corrected = (white + highlight - darkness - chroma).clamp(0.0, 255.0);
                    let base = (f32::from(*channel) * gain).min(255.0);
                    let weight = weight * whitening;
                    *channel = (base * (1.0 - weight) + corrected * weight).round() as u8;
                }
            }
        });
}

/// Increase the contrast of an existing fine rule only if the same coloured
/// stroke continues on both sides and the surrounding paper is brighter.
pub fn grid(image: &mut RgbaImage, amount: u8) {
    let (w, h) = image.dimensions();
    if amount == 0 || w < 7 || h < 7 {
        return;
    }
    let source = image.clone();
    let strength = f32::from(amount.min(100)) / 100.;
    image
        .par_chunks_exact_mut(w as usize * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let y = y as u32;
            if y < 3 || y >= h - 3 {
                return;
            }
            for x in 3..w - 3 {
                let p = source[(x, y)];
                let value = luma(&p.0);
                if !(132..245).contains(&value) || p[2].abs_diff(p[0]) < 6 {
                    continue;
                }
                let coherent = |along: [(u32, u32); 2], across: [(u32, u32); 2]| {
                    along.iter().all(|&q| {
                        p.0[..3]
                            .iter()
                            .zip(source[q].0)
                            .all(|(a, b)| a.abs_diff(b) < 9)
                    }) && across
                        .iter()
                        .all(|&q| luma(&source[q].0) > value.saturating_add(7))
                };
                if coherent([(x - 3, y), (x + 3, y)], [(x, y - 2), (x, y + 2)])
                    || coherent([(x, y - 3), (x, y + 3)], [(x - 2, y), (x + 2, y)])
                {
                    let darken = (f32::from(255 - value) * 0.25 * strength).min(10.).round() as u8;
                    for c in &mut row[x as usize * 4..x as usize * 4 + 3] {
                        *c = c.saturating_sub(darken);
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_shaded_paper_and_preserves_blue_grid_and_faint_pencil() {
        let mut image = RgbaImage::from_fn(360, 240, |x, y| {
            let base = (141 + x * 83 / 359) as u8;
            if y == 73 && (70..290).contains(&x) {
                image::Rgba([base - 23, base - 25, base - 26, 255])
            } else if x % 16 == 0 || y % 16 == 0 {
                image::Rgba([base - 17, base - 12, base.saturating_add(3), 255])
            } else {
                image::Rgba([base, base - 3, base - 6, 255])
            }
        });
        let mut prediction = image::imageops::blur(&image, 4.0);
        keep_ink(&image, &mut prediction);
        image = prediction;
        improve(&mut image);
        for (x, y) in [(35, 53), (113, 99), (223, 91), (321, 211)] {
            assert!(
                image[(x, y)].0[..3].iter().all(|&channel| channel >= 247),
                "{:?}",
                image[(x, y)]
            );
        }
        let grid = image[(112, 53)];
        assert!(grid[2] >= grid[0] + 15);
        let pencil = image[(129, 73)];
        assert!(luma(&pencil.0) + 25 < luma(&image[(129, 74)].0));
    }
    #[test]
    fn classic_profile_restores_the_white_point_of_the_previous_notebook() {
        let source = RgbaImage::from_pixel(96, 64, image::Rgba([154, 153, 151, 255]));
        let mut legacy = source.clone();
        classic(&mut legacy);
        let mut cautious = source;
        notebook(&mut cautious, false);
        assert_eq!(legacy[(48, 32)].0, [255, 255, 255, 255]);
        assert!(cautious[(48, 32)][0] < 200);
    }

    #[test]
    #[ignore = "Requiert les paires OSR préparées par scripts/prepare-osr.py"]
    fn osr_photos() {
        let folder = std::path::Path::new("target/qa/osr");
        let mut sums = [0f64; 6];
        let mut wins = [0; 6];
        let mut count = 0;
        let mut n = 0;
        let mut paths: Vec<_> = std::fs::read_dir(folder.join("capture"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        paths.sort();
        for path in paths {
            let raw = image::open(&path).unwrap().into_rgba8();
            let truth = image::open(folder.join("reference").join(path.file_name().unwrap()))
                .unwrap()
                .into_rgba8();
            assert_eq!(raw.dimensions(), truth.dimensions());
            let mut out = raw.clone();
            improve(&mut out);
            let mut realistic = raw.clone();
            natural(&mut realistic);
            let mut fallback = raw.clone();
            notebook(&mut fallback, false);
            let mut err = [0f64; 6];
            for ((((r, p), t), photo), cautious) in raw
                .pixels()
                .zip(out.pixels())
                .zip(truth.pixels())
                .zip(realistic.pixels())
                .zip(fallback.pixels())
            {
                for c in 0..3 {
                    let a = f64::from(r[c]);
                    let b = f64::from(p[c]);
                    let target = f64::from(t[c]);
                    for (i, v) in [
                        a,
                        b,
                        a + (b - a) * 0.75,
                        a + (b - a) * 0.5,
                        f64::from(photo[c]),
                        f64::from(cautious[c]),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        err[i] += (v - target).powi(2);
                    }
                }
            }
            for i in 0..6 {
                sums[i] += err[i];
                wins[i] += u32::from(err[i] < err[0]);
            }
            n += raw.len() / 4 * 3;
            count += 1;
        }
        println!("{count} photos, echantillons RGB {n}");
        for i in 0..6 {
            println!(
                "{} {:.2} dB · {} paires ameliorees",
                [
                    "brut",
                    "blanc 100",
                    "blanc 75",
                    "blanc 50",
                    "naturel",
                    "Cahier sans contour"
                ][i],
                10. * (255f64.powi(2) * n as f64 / sums[i]).log10(),
                wins[i]
            );
        }
        assert!(count >= 100);
    }
}
