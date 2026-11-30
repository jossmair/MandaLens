use super::{decode_ctc, detect_regions, folder, session, Reading, Region};
use image::{imageops, RgbaImage};
use ort::{session::Session, value::Tensor};
use unicode_normalization::UnicodeNormalization;

const HEIGHT: u32 = 96;
const MAX_WIDTH: u32 = 3200;

pub(super) fn read(image: &RgbaImage) -> Result<Reading, String> {
    let lines = locate_lines(image);
    if lines.is_empty() {
        return Err("Aucune ligne manuscrite détectée dans cette zone.".into());
    }
    if lines.len() > 48 {
        return Err("Encadre un seul paragraphe à la fois pour lire toutes les lignes.".into());
    }

    let dictionary = std::fs::read_to_string(folder()?.join("handwriting-dictionary.txt"))
        .map_err(|error| error.to_string())?;
    let alphabet = std::iter::once("")
        .chain(dictionary.lines())
        .collect::<Vec<_>>();
    let mut recognizer = session("handwriting-rec.onnx")?;
    let mut text = Vec::with_capacity(lines.len());
    let mut uncertain_lines = Vec::new();
    let mut confidence = 0.0;
    let mut characters = 0;
    for (index, line) in lines.into_iter().enumerate() {
        let patch =
            imageops::crop_imm(image, line.left, line.top, line.width(), line.height()).to_image();
        let (mut reading, score, count) = recognize_line(&mut recognizer, &patch, &alphabet)?;
        if count == 0 || score < count as f32 * 0.82 {
            uncertain_lines.push(index + 1);
        }
        if reading.is_empty() {
            reading = "[illisible]".into();
        }
        confidence += score;
        characters += count;
        text.push(reading);
    }
    if characters == 0 {
        return Err("Aucun caractère manuscrit reconnu. Essaie une zone plus nette.".into());
    }
    Ok(Reading {
        text: text.join("\n"),
        confidence: Some(confidence / characters as f32),
        uncertain_lines,
    })
}

fn recognize_line(
    session: &mut Session,
    image: &RgbaImage,
    alphabet: &[&str],
) -> Result<(String, f32, usize), String> {
    let width = ((u64::from(HEIGHT) * u64::from(image.width()) + u64::from(image.height()) / 2)
        / u64::from(image.height()))
    .clamp(8, u64::from(MAX_WIDTH)) as u32;
    let scaled = imageops::resize(image, width, HEIGHT, imageops::FilterType::Triangle);
    let input = (0..3)
        .flat_map(|channel| {
            // SquiddleOCR expects RGB in [-1, 1]. Inversion and white padding are in the graph.
            scaled
                .pixels()
                .map(move |pixel| f32::from(pixel[channel]) / 127.5 - 1.0)
        })
        .collect::<Vec<_>>();
    let tensor = Tensor::from_array(([1, 3, HEIGHT as usize, width as usize], input))
        .map_err(|error| error.to_string())?;
    let outputs = session
        .run(ort::inputs![tensor])
        .map_err(|error| error.to_string())?;
    let (shape, probabilities) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|error| error.to_string())?;
    if shape.len() != 3 || shape[0] != 1 || shape[2] as usize != alphabet.len() {
        return Err("Le dictionnaire manuscrit ne correspond pas au modèle ONNX.".into());
    }
    let (text, score, count) = decode_ctc(probabilities, alphabet);
    Ok((text.nfc().collect(), score, count))
}

fn locate_lines(image: &RgbaImage) -> Vec<Region> {
    let bands = attach_small_fragments(ink_bands(image));
    if bands.len() == 1 && image.width() >= image.height().saturating_mul(4) {
        return vec![Region {
            left: 0,
            top: 0,
            right: image.width(),
            bottom: image.height(),
        }];
    }
    let detected = detect_regions(image, 512)
        .map(|regions| attach_small_fragments(join_line_fragments(regions)))
        .unwrap_or_default();
    if detected.len() >= bands.len() {
        detected
    } else {
        bands
    }
}

fn join_line_fragments(mut regions: Vec<Region>) -> Vec<Region> {
    regions.sort_unstable_by_key(|rect| (rect.centre(), rect.left));
    let mut lines: Vec<Region> = Vec::new();
    for rect in regions {
        let best = lines
            .iter_mut()
            .filter(|line| {
                let overlap = rect
                    .bottom
                    .min(line.bottom)
                    .saturating_sub(rect.top.max(line.top));
                overlap * 2 >= rect.height().min(line.height())
                    && line.centre().abs_diff(rect.centre()) <= line.height().max(rect.height()) / 2
            })
            .min_by_key(|line| line.centre().abs_diff(rect.centre()));
        if let Some(line) = best {
            *line = union(*line, rect);
        } else {
            lines.push(rect);
        }
    }
    lines.sort_unstable_by_key(|rect| (rect.centre(), rect.left));
    lines
}

fn union(left: Region, right: Region) -> Region {
    Region {
        left: left.left.min(right.left),
        top: left.top.min(right.top),
        right: left.right.max(right.right),
        bottom: left.bottom.max(right.bottom),
    }
}

fn attach_small_fragments(lines: Vec<Region>) -> Vec<Region> {
    if lines.len() < 2 {
        return lines;
    }
    let mut heights = lines.iter().map(|line| line.height()).collect::<Vec<_>>();
    let middle = heights.len() / 2;
    let typical = *heights.select_nth_unstable(middle).1;
    let (mut baselines, fragments): (Vec<_>, Vec<_>) = lines
        .into_iter()
        .partition(|line| line.height() * 5 >= typical * 2);
    for piece in fragments {
        let gap = |line: &Region| {
            piece
                .top
                .max(line.top)
                .saturating_sub(piece.bottom.min(line.bottom))
        };
        let closest = baselines
            .iter_mut()
            .filter(|line| {
                let overlap = piece
                    .right
                    .min(line.right)
                    .saturating_sub(piece.left.max(line.left));
                gap(line) <= typical / 5 && overlap * 3 >= piece.width().min(line.width())
            })
            .min_by_key(|line| gap(line));
        if let Some(line) = closest {
            *line = union(*line, piece);
        } else {
            baselines.push(piece);
        }
    }
    baselines.sort_unstable_by_key(|line| line.centre());
    baselines
}

fn ink_bands(image: &RgbaImage) -> Vec<Region> {
    let small = imageops::thumbnail(image, 1000, 800);
    let (width, height) = small.dimensions();
    let gray = small
        .pixels()
        .map(|pixel| crate::pipeline::luma(&pixel.0))
        .collect::<Vec<_>>();
    let mut histogram = [0usize; 256];
    for &value in &gray {
        histogram[value as usize] += 1;
    }
    let percentile = |percent: usize| {
        let mut sum = 0;
        histogram
            .iter()
            .position(|count| {
                sum += count;
                sum >= (gray.len() * percent).div_ceil(100)
            })
            .unwrap_or(255) as u8
    };
    let ink = percentile(1);
    let paper = percentile(85);
    if paper.saturating_sub(ink) < 23 {
        return Vec::new();
    }
    let darkness = paper - (paper - ink).div_ceil(2);
    let mut bands: Vec<Region> = Vec::new();
    let max_gap = (height / 160).clamp(2, 5);
    for (y, row) in gray.chunks_exact(width as usize).enumerate() {
        let mut columns = row
            .iter()
            .enumerate()
            .filter(|(_, value)| **value < darkness);
        let Some((left, _)) = columns.next() else {
            continue;
        };
        let mut right = left;
        let mut count = 1;
        for (x, _) in columns {
            right = x;
            count += 1;
        }
        // Long horizontal strokes are usually the paper ruling or a table edge.
        if count < 3 || count * 2 >= width {
            continue;
        }
        let y = y as u32;
        if let Some(last) = bands.last_mut().filter(|rect| y <= rect.bottom + max_gap) {
            last.left = last.left.min(left as u32);
            last.right = last.right.max(right as u32 + 1);
            last.bottom = y + 1;
        } else {
            bands.push(Region {
                left: left as u32,
                top: y,
                right: right as u32 + 1,
                bottom: y + 1,
            });
        }
    }
    bands
        .into_iter()
        .filter(|rect| rect.height() >= 3 && rect.width() >= 9)
        .map(|rect| {
            let padded = Region {
                left: rect.left.saturating_sub(4),
                top: rect.top.saturating_sub(2),
                right: (rect.right + 4).min(width),
                bottom: (rect.bottom + 2).min(height),
            };
            let x = |value: u32| {
                (u64::from(value) * u64::from(image.width()) / u64::from(width)) as u32
            };
            let y = |value: u32| {
                (u64::from(value) * u64::from(image.height()) / u64::from(height)) as u32
            };
            Region {
                left: x(padded.left),
                top: y(padded.top),
                right: x(padded.right),
                bottom: y(padded.bottom),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn ruling_does_not_create_a_handwritten_line() {
        let ruled = RgbaImage::from_fn(360, 130, |x, y| {
            if (35..230).contains(&x)
                && ((20..34).contains(&y) || (76..90).contains(&y))
                && x % 15 < 8
            {
                image::Rgba([27, 38, 71, 255])
            } else if y % 18 == 0 {
                image::Rgba([147, 183, 215, 255])
            } else {
                image::Rgba([248, 247, 240, 255])
            }
        });
        let regions = ink_bands(&ruled);
        assert_eq!(regions.len(), 2);
        assert!(regions[0].centre() < 40 && regions[1].centre() > 70);
    }

    #[test]
    #[ignore = "Requiert les 24 lignes RIMES téléchargées dans target/qa/manuscrit-01715/rimes."]
    fn reads_rimes_lines_and_a_multiline_selection() {
        #[derive(serde::Deserialize)]
        struct Sample {
            name: String,
            text: String,
        }
        fn normalized(text: &str) -> Vec<char> {
            text.replace('’', "'")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .collect()
        }
        fn distance(left: &[char], right: &[char]) -> usize {
            let mut row: Vec<_> = (0..=right.len()).collect();
            for (i, a) in left.iter().enumerate() {
                let mut diagonal = row[0];
                row[0] = i + 1;
                for (j, b) in right.iter().enumerate() {
                    let above = row[j + 1];
                    row[j + 1] = (above + 1)
                        .min(row[j] + 1)
                        .min(diagonal + usize::from(a != b));
                    diagonal = above;
                }
            }
            row[right.len()]
        }
        crate::restoration::init().unwrap();
        let dir = Path::new("target/qa/manuscrit-01715/rimes");
        let samples: Vec<Sample> =
            serde_json::from_slice(&std::fs::read(dir.join("references.json")).unwrap()).unwrap();
        let dictionary =
            std::fs::read_to_string(folder().unwrap().join("handwriting-dictionary.txt")).unwrap();
        let alphabet = std::iter::once("")
            .chain(dictionary.lines())
            .collect::<Vec<_>>();
        let mut model = session("handwriting-rec.onnx").unwrap();
        let mut images = Vec::new();
        let mut errors = 0;
        let mut characters = 0;
        for sample in &samples {
            let image = image::load_from_memory(&std::fs::read(dir.join(&sample.name)).unwrap())
                .unwrap()
                .to_rgba8();
            let output = recognize_line(&mut model, &image, &alphabet).unwrap().0;
            let expected = normalized(&sample.text);
            errors += distance(&normalized(&output), &expected);
            characters += expected.len();
            if images.len() < 3 {
                images.push(image);
            }
        }
        let rate = errors as f64 / characters as f64;
        println!(
            "ONNX Runtime Windows · {} lignes RIMES · {:.2} % d’erreurs par caractère",
            samples.len(),
            rate * 100.0
        );
        assert_eq!(samples.len(), 24);
        assert!(rate < 0.12);

        let width = images.iter().map(RgbaImage::width).max().unwrap() + 80;
        let height = images.iter().map(|line| line.height() + 40).sum::<u32>() + 40;
        let mut page = RgbaImage::from_pixel(width, height, image::Rgba([255, 255, 255, 255]));
        let mut top = 40;
        for line in &images {
            imageops::replace(&mut page, line, 40, i64::from(top));
            top += line.height() + 40;
        }
        let reading = read(&page).unwrap();
        let expected = samples
            .iter()
            .take(3)
            .map(|row| row.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let expected = normalized(&expected);
        let page_rate =
            distance(&normalized(&reading.text), &expected) as f64 / expected.len() as f64;
        println!(
            "Sélection de trois lignes reconstituée · {:.2} % d’erreurs par caractère",
            page_rate * 100.0
        );
        assert_eq!(reading.text.lines().count(), 3);
        assert!(page_rate < 0.20);
    }
}
