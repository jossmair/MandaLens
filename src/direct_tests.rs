use super::Direct;
use crate::{
    engine,
    pipeline::{self, Pipeline, Settings},
};
use image::{imageops, Rgba, RgbaImage};
use std::{fs, hint::black_box, path::Path, time::Instant};

fn contrast(image: &RgbaImage) -> i32 {
    i32::from(pipeline::luma(&image[(51, 48)].0)) - i32::from(pipeline::luma(&image[(49, 48)].0))
}

fn faint_rule() -> RgbaImage {
    imageops::blur(
        &RgbaImage::from_fn(160, 96, |x, _| {
            if x < 50 {
                Rgba([107, 107, 107, 255])
            } else {
                Rgba([179, 179, 179, 255])
            }
        }),
        1.3,
    )
}

#[test]
fn direct_strengthens_a_soft_edge_and_preserves_colour_and_alpha() {
    let mut source = faint_rule();
    source[(3, 3)] = Rgba([30, 88, 177, 181]);
    let before = contrast(&source);
    let chroma = |px: Rgba<u8>| {
        (
            i16::from(px[1]) - i16::from(px[0]),
            i16::from(px[2]) - i16::from(px[1]),
        )
    };
    let expected = chroma(source[(3, 3)]);
    Direct::default().apply(&mut source);
    assert!(
        contrast(&source) > before + 5,
        "{before} → {}",
        contrast(&source)
    );
    assert_eq!(source.dimensions(), (160, 96));
    assert_eq!(chroma(source[(3, 3)]), expected);
    assert_eq!(source[(3, 3)][3], 181);
}

#[test]
fn direct_smooths_noise_without_reusing_pixels_from_a_previous_frame() {
    let mut noise = RgbaImage::from_fn(220, 110, |x, y| {
        let offset = ((x.wrapping_mul(19_349_663) ^ y.wrapping_mul(73_856_093)) % 13) as i32 - 6;
        Rgba([
            (180 + offset) as u8,
            (180 + offset) as u8,
            (180 + offset) as u8,
            255,
        ])
    });
    let variance = |image: &RgbaImage| {
        let pixels = image.pixels().map(|p| f64::from(p[0]));
        let n = f64::from(image.width()) * f64::from(image.height());
        let mean = pixels.clone().sum::<f64>() / n;
        pixels.map(|x| (x - mean).powi(2)).sum::<f64>() / n
    };
    let before = variance(&noise);
    let mut engine = Direct::default();
    engine.apply(&mut noise);
    assert!(
        variance(&noise) < before * 0.75,
        "{before} → {}",
        variance(&noise)
    );
    let mut new_frame = faint_rule();
    let mut fresh = new_frame.clone();
    engine.apply(&mut new_frame);
    Direct::default().apply(&mut fresh);
    assert_eq!(new_frame, fresh);
}

fn mix_75(output: &mut RgbaImage, source: &RgbaImage) {
    output
        .iter_mut()
        .zip(source.iter())
        .for_each(|(a, b)| *a = ((3 * u16::from(*a) + u16::from(*b) + 2) / 4) as u8);
}

#[test]
#[ignore = "Nécessite le corpus OSR dans target/qa/osr."]
fn osr_compare_live_presets() {
    use crate::sr::{self, LiveDetail, Model};
    let folder = Path::new("target/qa/osr");
    let mut paths = fs::read_dir(folder.join("capture"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
        .collect::<Vec<_>>();
    paths.sort();
    assert_eq!(paths.len(), 237);
    let mut samples = 0;
    let mut errors = [0.0; 3];
    let mut net = Pipeline::default();
    let settings = pipeline::profile(crate::direct::PROFILE).unwrap();
    for path in paths.iter().step_by(5) {
        let source = image::open(path).unwrap().thumbnail(384, 384).to_rgba8();
        let truth = image::open(folder.join("reference").join(path.file_name().unwrap()))
            .unwrap()
            .thumbnail(384, 384)
            .to_rgba8();
        assert_eq!(source.dimensions(), truth.dimensions());
        let mut output = net.process(&source, &settings);
        mix_75(&mut output, &source);
        for (error, model) in errors
            .iter_mut()
            .zip([Model::Aucun, Model::Fsrcnn, Model::EspcnX2])
        {
            let mut rendered = output.clone();
            if model != Model::Aucun {
                LiveDetail::default()
                    .apply(&mut rendered, model, false, 75, |sample| {
                        sr::enhance(sample, model)
                            .map(|image| (image, "CPU"))
                            .map_err(str::to_owned)
                    })
                    .unwrap();
            }
            *error += rendered
                .pixels()
                .zip(truth.pixels())
                .flat_map(|(a, b)| {
                    (0..3).map(move |channel| f64::from(a[channel]) - f64::from(b[channel]))
                })
                .map(|difference| difference * difference)
                .sum::<f64>();
        }
        samples += truth.pixels().len() * 3;
    }
    let db = errors.map(|error| 10.0 * (255.0_f64.powi(2) * samples as f64 / error).log10());
    println!("PSNR RGB sur 48 paires OSR à 75 %, CPU · Direct net {:.3} dB · FSRCNN {:.3} dB · ESPCN {:.3} dB", db[0], db[1], db[2]);
}

#[test]
#[ignore = "Nécessite les 237 paires OSR dans target/qa/osr. Exécuter en Release."]
fn osr_direct_net() {
    let folder = Path::new("target/qa/osr");
    let mut paths: Vec<_> = fs::read_dir(folder.join("capture"))
        .unwrap()
        .map(|path| path.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "png"))
        .collect();
    paths.sort();
    let (mut count, mut wins_raw, mut wins_auto) = (0, 0, 0);
    let (mut errors, mut sample_count) = ([0.0; 3], 0);
    let mut processor = Pipeline::default();
    let direct = pipeline::profile(crate::direct::PROFILE).unwrap();
    for path in paths {
        let reference = folder.join("reference").join(path.file_name().unwrap());
        let source = image::open(&path).unwrap().thumbnail(384, 384).to_rgba8();
        let truth = image::open(reference)
            .unwrap()
            .thumbnail(384, 384)
            .to_rgba8();
        assert_eq!(source.dimensions(), truth.dimensions());
        let analysis = engine::analyze(&source);
        let mut auto = Settings {
            engine_mode: engine::Mode::Eco,
            natural_paper: analysis.detail > 1.0 && analysis.high > 140 && analysis.low < 150,
            ..Settings::default()
        };
        engine::tune(&mut auto, analysis, false);
        auto.temporal = 0.0;
        let mut old = Pipeline::default().process(&source, &auto);
        mix_75(&mut old, &source);
        let mut new = processor.process(&source, &direct);
        mix_75(&mut new, &source);
        let rgb_error = |img: &RgbaImage| {
            img.pixels()
                .zip(truth.pixels())
                .flat_map(|(a, b)| (0..3).map(move |i| f64::from(a[i]) - f64::from(b[i])))
                .map(|diff| diff * diff)
                .sum::<f64>()
        };
        let sample = [rgb_error(&source), rgb_error(&old), rgb_error(&new)];
        wins_raw += u32::from(sample[2] < sample[0]);
        wins_auto += u32::from(sample[2] < sample[1]);
        for (total, error) in errors.iter_mut().zip(sample) {
            *total += error;
        }
        count += 1;
        sample_count += source.pixels().len() * 3;
    }
    let db = errors.map(|error| 10.0 * (255.0_f64.powi(2) * sample_count as f64 / error).log10());
    println!(
        "{count} paires photographiques · PSNR brut {:.2} dB / Automatique 0.16.3 {:.2} dB / Direct net {:.2} dB · {wins_raw} mieux que le brut / {wins_auto} mieux que l’ancien mode",
        db[0], db[1], db[2]
    );
    assert_eq!(count, 237);
    assert!(db[2] > db[1] && wins_raw > count / 2);
}

#[test]
#[ignore = "Mesure CPU hors capture et affichage, à exécuter en Release."]
fn cadence_direct_net() {
    let settings = pipeline::profile(crate::direct::PROFILE).unwrap();
    for (width, height) in [(1280, 720), (1920, 1080), (1920, 1440)] {
        let source = RgbaImage::from_fn(width, height, |x, y| {
            let luma = (170 + (x * 60 / width)
                - if (x / 5 + y / 8).is_multiple_of(13) {
                    65
                } else {
                    0
                }) as u8;
            Rgba([luma, luma, luma, 255])
        });
        let mut samples = Vec::with_capacity(40);
        let mut pipeline = Pipeline::default();
        black_box(pipeline.process(&source, &settings));
        for _ in 0..40 {
            let start = Instant::now();
            black_box(pipeline.process(black_box(&source), &settings));
            samples.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(f64::total_cmp);
        println!(
            "{width} × {height} · médiane {:.2} ms · P95 {:.2} ms",
            (samples[19] + samples[20]) / 2.0,
            samples[37]
        );
    }
}
