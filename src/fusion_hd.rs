use crate::pipeline::luma;
use image::RgbaImage;
use rayon::prelude::*;

/// Previous estimate stays in sensor coordinates. Align it to the latest exposure
/// so a changed stroke always has a current observation to fall back to.
#[derive(Default)]
pub struct FusionHd {
    previous: Option<RgbaImage>,
    count: u32,
    sharpness: f32,
    rejected: bool,
}

fn registration(current: &RgbaImage, old: &RgbaImage) -> Option<(f32, f32, f32)> {
    let (w, h) = current.dimensions();
    if w < 12 || h < 12 || old.dimensions() != (w, h) {
        return None;
    }
    let step = (w.max(h) / 48).max(2) as usize;
    let cost = |dx: i32, dy: i32| {
        let mut sum = 0.;
        let mut abs = 0.;
        let mut n = 0.;
        for y in (4..h - 4).step_by(step) {
            for x in (4..w - 4).step_by(step) {
                let a = luma(&current[(x, y)].0) as f32;
                let b = luma(&old[((x as i32 + dx) as u32, (y as i32 + dy) as u32)].0) as f32;
                sum += a - b;
                abs += (a - b).abs().min(64.);
                n += 1.;
            }
        }
        (abs / n, sum / n)
    };
    let (mut best, mut dx, mut dy) = (cost(0, 0), 0, 0);
    for y in -2..=2 {
        for x in -2..=2 {
            let c = cost(x, y);
            if c.0 + 0.35 < best.0 {
                best = c;
                dx = x;
                dy = y;
            }
        }
    }
    if best.0 > 16. || best.1.abs() > 12. {
        return None;
    }
    let refine = |a: f32, b: f32| {
        let curvature = a + b - 2. * best.0;
        if curvature < 1.0 {
            0.
        } else {
            ((a - b) / (2. * curvature)).clamp(-0.5, 0.5)
        }
    };
    let sx = refine(cost(dx - 1, dy).0, cost(dx + 1, dy).0);
    let sy = refine(cost(dx, dy - 1).0, cost(dx, dy + 1).0);
    // Subpixel estimates near the noise floor blur a stationary page on every pass.
    let resolve = |v: f32| if v.abs() < 0.20 { 0. } else { v };
    Some((
        dx as f32 + resolve(sx),
        dy as f32 + resolve(sy),
        if best.1.abs() < 0.75 { 0. } else { best.1 },
    ))
}

fn stroke_contrast(src: &RgbaImage) -> f32 {
    let (w, h) = src.dimensions();
    let step = (w.max(h) / 96).max(1) as usize;
    let mut sum = 0f32;
    let mut n = 0;
    for y in (1..h).step_by(step) {
        for x in (1..w).step_by(step) {
            let v = luma(&src[(x, y)].0);
            let gradient = v
                .abs_diff(luma(&src[(x - 1, y)].0))
                .max(v.abs_diff(luma(&src[(x, y - 1)].0)));
            sum += f32::from(gradient.saturating_sub(18)).powi(2);
            n += 1;
        }
    }
    sum / n.max(1) as f32
}

impl FusionHd {
    pub fn push(&mut self, current: &RgbaImage, limit: u32) -> (RgbaImage, u32) {
        let score = stroke_contrast(current);
        let mut out = current.clone();
        if self.count > 0 && self.sharpness > 35. && score < self.sharpness * 0.48 {
            // Display the new scene immediately, exclude an isolated focus transient.
            if !self.rejected {
                self.rejected = true;
                return (out, 0);
            }
            self.previous = None;
        }
        self.rejected = false;
        self.sharpness = score;
        if let Some((old, (dx, dy, shift))) = self
            .previous
            .as_ref()
            .and_then(|old| registration(current, old).map(|offset| (old, offset)))
        {
            let (w, h) = out.dimensions();
            self.count = (self.count + 1).min(limit.max(1));
            let history = 1. - 1. / self.count as f32;
            out.par_chunks_exact_mut(w as usize * 4)
                .enumerate()
                .for_each(|(y, row)| {
                    let v = y as f32 + dy;
                    if v < 0. || v >= (h - 1) as f32 {
                        return;
                    }
                    let j = v as u32;
                    let fy = v - j as f32;
                    for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let u = x as f32 + dx;
                        if u < 0. || u >= (w - 1) as f32 {
                            continue;
                        }
                        let i = u as u32;
                        let fx = u - i as f32;
                        let pred: [f32; 3] = std::array::from_fn(|c| {
                            let a = old[(i, j)][c] as f32;
                            let b = old[(i + 1, j)][c] as f32;
                            let d = old[(i, j + 1)][c] as f32;
                            let e = old[(i + 1, j + 1)][c] as f32;
                            (a + (b - a) * fx) * (1. - fy) + (d + (e - d) * fx) * fy + shift
                        });
                        let delta = (0..3)
                            .map(|c| (p[c] as f32 - pred[c]).abs())
                            .fold(0., f32::max);
                        let weight = history * ((32. - delta) / 14.).clamp(0., 1.);
                        for c in 0..3 {
                            p[c] = (p[c] as f32 + (pred[c] - p[c] as f32) * weight).round() as u8;
                        }
                    }
                });
        } else {
            self.count = 1;
        }
        self.previous = Some(out.clone());
        (out, self.count)
    }
}

/// Reconstruct luminance from distinct subpixel samples. The last independent
/// exposure is excluded from reconstruction and used to check forward prediction.
pub fn reconstruct(
    raw: &RgbaImage,
    processed: &RgbaImage,
    frames: &[std::sync::Arc<RgbaImage>],
    intensity: u8,
) -> Option<RgbaImage> {
    use image::imageops::{resize, FilterType};
    let (w, h) = raw.dimensions();
    if frames.len() < 4
        || raw.dimensions() != processed.dimensions()
        || w < 16
        || h < 16
        || u64::from(w) * u64::from(h) > 2_200_000
        || intensity == 0
    {
        return None;
    }
    let mut views = Vec::new();
    let mut phases = 0u8;
    for frame in frames {
        let Some((dx, dy, exposure)) = registration(raw, frame) else {
            continue;
        };
        let fx = dx - dx.round();
        let fy = dy - dy.round();
        if fx.abs().max(fy.abs()) < 0.21 {
            continue;
        }
        phases |= 1 << ((fx.abs() > 0.21) as u8 + 2 * (fy.abs() > 0.21) as u8);
        views.push((frame, dx, dy, exposure));
    }
    if phases.count_ones() < 2 || views.len() < 3 {
        return None;
    }
    let check = views.pop()?;
    let width = (w * 2) as usize;
    let height = (h * 2) as usize;
    let up = resize(raw, w * 2, h * 2, FilterType::CatmullRom);
    let initial: Vec<f32> = up.pixels().map(|p| f32::from(luma(&p.0))).collect();
    let mut estimate = initial.clone();
    // A sensor observation covers a 2x2 footprint on the doubled grid.
    let footprint = |x: u32, y: u32, dx: f32, dy: f32| {
        let xx = ((x as f32 - dx) * 2.).round() as usize;
        let yy = ((y as f32 - dy) * 2.).round() as usize;
        let a = yy * width + xx;
        [a, a + 1, a + width, a + width + 1]
    };
    for _ in 0..2 {
        for (frame, dx, dy, light) in &views {
            for y in 4..h - 4 {
                for x in 4..w - 4 {
                    let ids = footprint(x, y, *dx, *dy);
                    let predicted = ids.iter().map(|&i| estimate[i]).sum::<f32>() * 0.25;
                    let residual = f32::from(luma(&frame[(x, y)].0)) + light - predicted;
                    if residual.abs() > 24. {
                        continue;
                    }
                    for i in ids {
                        estimate[i] = (estimate[i] + 0.32 * residual)
                            .clamp(initial[i] - 10., initial[i] + 10.);
                    }
                }
            }
        }
    }
    let (mut before, mut after, mut edges) = (0., 0., 0u32);
    let (frame, dx, dy, light) = check;
    for y in (4..h - 4).step_by(2) {
        for x in (4..w - 4).step_by(2) {
            if luma(&raw[(x, y)].0)
                .abs_diff(luma(&raw[(x + 1, y)].0))
                .max(luma(&raw[(x, y)].0).abs_diff(luma(&raw[(x, y + 1)].0)))
                < 12
            {
                continue;
            }
            let ids = footprint(x, y, dx, dy);
            let sample = f32::from(luma(&frame[(x, y)].0)) + light;
            let error = |v: &[f32]| {
                (ids.iter().map(|&i| v[i]).sum::<f32>() * 0.25 - sample)
                    .abs()
                    .min(32.)
            };
            before += error(&initial);
            after += error(&estimate);
            edges += 1;
        }
    }
    if edges < 64 || after >= before * 0.97 {
        return None;
    }
    let mut result = resize(
        processed,
        width as u32,
        height as u32,
        FilterType::CatmullRom,
    );
    result
        .par_chunks_exact_mut(4)
        .enumerate()
        .for_each(|(i, p)| {
            let delta = (estimate[i] - initial[i]) * f32::from(intensity.min(100)) / 100.;
            for c in &mut p[..3] {
                *c = (f32::from(*c) + delta).round() as u8;
            }
        });
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corpus_100_sequences() {
        let (mut raw, mut fused, mut strokes) = (0f64, 0f64, 0);
        let tick = std::time::Instant::now();
        for seed in 0..100u32 {
            let reference = RgbaImage::from_fn(96, 72, |x, y| {
                let v = if (x + seed) % 21 == 4 && y > 25 {
                    61
                } else if (x + seed) % 13 == 0 || y % 9 == 0 {
                    173
                } else {
                    220
                };
                image::Rgba([v, v, v, 255])
            });
            let mut state = seed + 1;
            let mut fusion = FusionHd::default();
            for i in 0..8 {
                let mut frame = reference.clone();
                for p in frame.pixels_mut() {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    let v = (i32::from(p[0]) + ((state >> 24) % 23) as i32 - 11) as u8;
                    p.0 = [v, v, v, 255];
                }
                let (out, n) = fusion.push(&frame, 8);
                assert_eq!(n, i + 1);
                if i == 7 {
                    for ((a, b), r) in frame.pixels().zip(out.pixels()).zip(reference.pixels()) {
                        raw += (a[0] as f64 - r[0] as f64).powi(2);
                        fused += (b[0] as f64 - r[0] as f64).powi(2);
                        strokes += u32::from((b[0] < 110) != (r[0] < 110));
                    }
                }
            }
            let mut change = reference.clone();
            change.put_pixel(30, 30, image::Rgba([11, 8, 3, 255]));
            assert_eq!(fusion.push(&change, 8).0[(30, 30)], change[(30, 30)]);
        }
        println!(
            "100 sequences, gain {:.2} dB, erreurs masque {}, duree {:?}",
            10. * (raw / fused).log10(),
            strokes,
            tick.elapsed()
        );
        assert!(raw / fused > 3.);
        assert_eq!(strokes, 0);
    }
    #[test]
    #[ignore = "Requiert le fichier IDX de test MNIST dans target/qa"]
    fn handwritten_paper_benchmark() {
        use image::Rgba;
        let data = std::fs::read("target/qa/mnist.idx").unwrap();
        assert_eq!(&data[..4], &[0, 0, 8, 3]);
        let mut error = [0f64; 4];
        let mut ink = [0u64; 4];
        let mut white = [0f64; 4];
        let mut background = 0u64;
        let mut better = 0;
        for seed in 0..100usize {
            let mut correct = [0f64; 4];
            // Three distinct digit scans per card. Numerator, denominator and exponent.
            let truth = RgbaImage::from_fn(128, 96, |x, y| {
                let mut color = if x % 16 == 0 || y % 16 == 0 {
                    [208, 214, 236]
                } else {
                    [253, 252, 251]
                };
                if x == 15 {
                    color = [228, 146, 151];
                }
                if (30..68).contains(&x) && y == 46 {
                    color = [36, 36, 49];
                }
                for (k, (left, top)) in [(35, 14), (35, 49), (69, 6)].into_iter().enumerate() {
                    if (left..left + 28).contains(&x) && (top..top + 28).contains(&y) {
                        let a = data
                            [16 + (seed * 3 + k) * 784 + ((y - top) * 28 + x - left) as usize]
                            as u32;
                        for (c, v) in color.iter_mut().enumerate() {
                            *v = ((u32::from(*v) * (255 - a) + [34, 44, 80][c] * a) / 255) as u8;
                        }
                    }
                }
                Rgba([color[0], color[1], color[2], 255])
            });
            let mut fusion = FusionHd::default();
            let mut state = seed as u32 + 1;
            for n in 0..8 {
                let frame = RgbaImage::from_fn(128, 96, |x, y| {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    let noise = ((state >> 24) % 17) as f32 - 8.;
                    let light = 0.55
                        + 0.3 * ((x + seed as u32) % 256) as f32 / 255.
                        + 0.12 * y as f32 / 95.;
                    let mut p = truth[(x, y)];
                    for c in 0..3 {
                        p[c] = (f32::from(p[c]) * light + noise).clamp(0., 255.) as u8;
                    }
                    p
                });
                let (fused, _) = fusion.push(&frame, 8);
                if n != 7 {
                    continue;
                }
                let mut before = frame.clone();
                crate::paper::improve(&mut before);
                let mut hybrid = fused.clone();
                crate::paper::improve(&mut hybrid);
                for (i, img) in [&frame, &before, &fused, &hybrid].into_iter().enumerate() {
                    for (raw, ideal) in img.pixels().zip(truth.pixels()) {
                        let d = f64::from(luma(&raw.0)) - f64::from(luma(&ideal.0));
                        correct[i] += d * d;
                        ink[i] += u64::from((luma(&raw.0) < 125) != (luma(&ideal.0) < 125));
                        if ideal[0] == 253 {
                            white[i] += f64::from(luma(&raw.0));
                            if i == 0 {
                                background += 1;
                            }
                        }
                    }
                }
                let dir = std::path::Path::new("target/qa/copies");
                std::fs::create_dir_all(dir).unwrap();
                for (kind, img) in [
                    ("brut", &frame),
                    ("papier", &before),
                    ("fusion", &hybrid),
                    ("reference", &truth),
                ] {
                    img.save(dir.join(format!("{seed:03}-{kind}.png"))).unwrap();
                }
                if seed == 0 {
                    let mut demo = RgbaImage::new(128 * 3, 96);
                    for (i, img) in [&frame, &hybrid, &truth].into_iter().enumerate() {
                        image::imageops::replace(&mut demo, img, (i * 128) as i64, 0);
                    }
                    demo.save("target/qa/feuille-comparaison.png").unwrap();
                }
            }
            better += u32::from(correct[3] < correct[1]);
            for i in 0..4 {
                error[i] += correct[i];
            }
        }
        for i in 0..4 {
            println!(
                "{} PSNR {:.2} dB, blanc {:.1}, pixels de masque differents {}",
                ["brut", "papier 0.14", "fusion", "hybride"][i],
                10. * (255f64.powi(2) * 128. * 96. * 100. / error[i]).log10(),
                white[i] / background as f64,
                ink[i]
            );
        }
        println!("Hybride plus proche que papier seul sur {better}/100");
    }
    #[test]
    #[ignore = "Chronométrage CPU Release du moteur sur mire Full HD"]
    fn full_hd_budget() {
        let mut fusion = FusionHd::default();
        let mut rng = 17u32;
        let mut times = vec![];
        for n in 0..12 {
            let mut frame = RgbaImage::from_fn(1920, 1080, |x, y| {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = if (x % 64 == 0) || (y % 64 == 0) {
                    164
                } else {
                    212
                };
                let v = (v + ((rng >> 24) % 17) as i32 - 8) as u8;
                image::Rgba([v, v, v, 255])
            });
            let tick = std::time::Instant::now();
            frame = fusion.push(&frame, 8).0;
            crate::paper::improve(&mut frame);
            crate::paper::grid(&mut frame, 20);
            std::hint::black_box(frame);
            if n > 1 {
                times.push(tick.elapsed().as_secs_f64() * 1000.);
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "1920x1080 fusion + papier + carreaux · mediane {:.1} ms · max {:.1} ms",
            times[5], times[9]
        );
    }
    #[test]
    fn complementary_views_must_predict_unseen_samples() {
        use std::sync::Arc;
        let canvas = RgbaImage::from_fn(330, 250, |x, y| {
            let value = if x % 23 < 3 || y % 31 < 4 || (x + y * 2) % 47 < 5 {
                45
            } else {
                210
            };
            image::Rgba([value, value, value, 255])
        });
        let sample = |sx, sy| {
            Arc::new(RgbaImage::from_fn(160, 120, |x, y| {
                let x = x * 2 + 3 + sx;
                let y = y * 2 + 3 + sy;
                let v = ([(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)]
                    .iter()
                    .map(|&q| u32::from(canvas[q][0]))
                    .sum::<u32>()
                    / 4) as u8;
                image::Rgba([v, v, v, 255])
            }))
        };
        let raw = sample(0, 0);
        assert!(reconstruct(&raw, &raw, &vec![Arc::clone(&raw); 8], 100).is_none());
        let views = [
            (1, 0),
            (0, 1),
            (1, 1),
            (2, 1),
            (1, 2),
            (3, 1),
            (2, 3),
            (0, 0),
        ]
        .map(|(x, y)| sample(x, y));
        let result = reconstruct(&raw, &raw, &views, 100).expect("Vues complémentaires");
        let baseline =
            image::imageops::resize(&*raw, 320, 240, image::imageops::FilterType::CatmullRom);
        let error = |im: &RgbaImage| -> f64 {
            (12..228)
                .flat_map(|y| (12..308).map(move |x| (x, y)))
                .map(|(x, y)| {
                    (f64::from(im[(x, y)][0]) - f64::from(canvas[(3 + x, 3 + y)][0])).powi(2)
                })
                .sum()
        };
        let gain = 10. * (error(&baseline) / error(&result)).log10();
        println!("Gain resolution multivue sur mire connue {gain:.2} dB");
        assert!(gain > 0.);
    }
    #[test]
    fn slanted_edge_retains_resolution() {
        // Known 1:8 edge slope gives eight regularly spaced samples per sensor pixel.
        let mut rng = 99u32;
        let mut fusion = FusionHd::default();
        let mut scores = [0.; 2];
        for n in 0..8 {
            let frame = RgbaImage::from_fn(144, 128, |x, y| {
                let distance = x as f64 - 60. - y as f64 / 8.;
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let value =
                    (130. + 79. * (distance / 1.2).tanh() + f64::from(((rng >> 24) % 17) as u8)
                        - 8.)
                        .round() as u8;
                image::Rgba([value, value, value, 255])
            });
            let (fused, _) = fusion.push(&frame, 8);
            if n != 7 {
                continue;
            }
            for (j, im) in [&frame, &fused].into_iter().enumerate() {
                let mut esf = [0f64; 129];
                let mut bins = [0u32; 129];
                for y in 8..120 {
                    for x in 40..100 {
                        let i = (x as i32 - 60) * 8 - y as i32 + 64;
                        if (0..129).contains(&i) {
                            esf[i as usize] += f64::from(im[(x, y)][0]);
                            bins[i as usize] += 1;
                        }
                    }
                }
                for (v, n) in esf.iter_mut().zip(bins) {
                    *v /= f64::from(n);
                }
                let line: Vec<_> = esf
                    .windows(2)
                    .enumerate()
                    .map(|(i, v)| {
                        (v[1] - v[0])
                            * (0.5 - 0.5 * (2. * std::f64::consts::PI * i as f64 / 127.).cos())
                    })
                    .collect();
                let dc = line.iter().sum::<f64>().abs();
                for f in 1..=500 {
                    let freq = f as f64 / 1000.;
                    let (mut re, mut im) = (0., 0.);
                    for (i, &v) in line.iter().enumerate() {
                        let angle = 2. * std::f64::consts::PI * freq * i as f64 / 8.;
                        re += v * angle.cos();
                        im += v * angle.sin();
                    }
                    if re.hypot(im) / dc <= 0.5 {
                        scores[j] = freq;
                        break;
                    }
                }
            }
        }
        println!(
            "MTF50 synthetique (cycles/pixel horizontal) brut {:.3}, fusion {:.3}",
            scores[0], scores[1]
        );
        assert!(scores[0] > 0.1 && (scores[0] - scores[1]).abs() < 0.035);
    }
}
