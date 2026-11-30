use image::{imageops, GrayImage, Luma, RgbaImage};
use ort::{session::Session, value::Tensor};
use std::{collections::HashMap, path::PathBuf};

mod handwriting;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Text,
    Handwriting,
    Formula,
}

pub struct Reading {
    pub text: String,
    pub confidence: Option<f32>,
    pub uncertain_lines: Vec<usize>,
}

fn folder() -> Result<PathBuf, String> {
    if cfg!(test) {
        return Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/ocr"));
    }
    std::env::current_exe()
        .map(|path| path.with_file_name("ocr"))
        .map_err(|error| error.to_string())
}

pub fn available(mode: Mode) -> bool {
    let files: &[&str] = match mode {
        Mode::Text => &["text-det.onnx", "text-rec.onnx", "latin-dictionary.txt"],
        Mode::Handwriting => &["handwriting-rec.onnx", "handwriting-dictionary.txt"],
        Mode::Formula => &["formula.onnx", "formula-tokenizer.json"],
    };
    folder().is_ok_and(|path| files.iter().all(|file| path.join(file).is_file()))
}

pub fn read(image: &RgbaImage, mode: Mode) -> Result<Reading, String> {
    if image.width() < 8 || image.height() < 8 {
        return Err("Sélection trop petite pour être lue.".into());
    }
    if !available(mode) {
        return Err("Modèle OCR absent du dossier portable.".into());
    }
    crate::restoration::init()?;
    match mode {
        Mode::Text => read_page(image),
        Mode::Handwriting => handwriting::read(image),
        Mode::Formula => read_formula(image),
    }
}

fn session(name: &str) -> Result<Session, String> {
    let file = folder()?.join(name);
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
    Session::builder()
        .and_then(|builder| builder.with_intra_threads(threads)?.commit_from_file(file))
        .map_err(|error| error.to_string())
}

#[derive(Clone, Copy)]
struct Region {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl Region {
    fn width(self) -> u32 {
        self.right - self.left
    }

    fn height(self) -> u32 {
        self.bottom - self.top
    }

    fn centre(self) -> u32 {
        self.top + self.height() / 2
    }

    fn into_source(self, map: (u32, u32), source: (u32, u32)) -> Self {
        let dx = self.height().div_ceil(3).max(3);
        let dy = self.height().div_ceil(3).max(3);
        let x = |value: u32| {
            ((u64::from(value.min(map.0)) * u64::from(source.0)) / u64::from(map.0)) as u32
        };
        let y = |value: u32| {
            ((u64::from(value.min(map.1)) * u64::from(source.1)) / u64::from(map.1)) as u32
        };
        Self {
            left: x(self.left.saturating_sub(dx)),
            top: y(self.top.saturating_sub(dy)),
            right: x(self.right + dx),
            bottom: y(self.bottom + dy),
        }
    }
}

fn detect(image: &RgbaImage) -> Result<Vec<Region>, String> {
    detect_regions(image, 96)
}

fn detect_regions(image: &RgbaImage, limit: usize) -> Result<Vec<Region>, String> {
    let ratio = (1280.0 / image.width().max(image.height()) as f64).min(1.5);
    let aligned = |size: u32| ((size as f64 * ratio).round() as u32).div_ceil(32).max(1) * 32;
    let (width, height) = (aligned(image.width()), aligned(image.height()));
    let reduced = imageops::resize(image, width, height, imageops::FilterType::Triangle);
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    for (channel, (mean, std)) in [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)]
        .into_iter()
        .enumerate()
    {
        pixels.extend(
            reduced
                .pixels()
                .map(|pixel| (f32::from(pixel[2 - channel]) / 255.0 - mean) / std),
        );
    }
    let input = Tensor::from_array(([1, 3, height as usize, width as usize], pixels))
        .map_err(|error| error.to_string())?;
    let mut detector = session("text-det.onnx")?;
    let outputs = detector
        .run(ort::inputs![input])
        .map_err(|error| error.to_string())?;
    let (shape, probabilities) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|error| error.to_string())?;
    if shape.len() != 4 || shape[..2] != [1, 1] {
        return Err("Sortie du détecteur OCR invalide.".into());
    }
    let (map_width, map_height) = (shape[3] as u32, shape[2] as u32);
    if map_width == 0 || map_height == 0 || probabilities.len() != (map_width * map_height) as usize
    {
        return Err("Taille du détecteur OCR invalide.".into());
    }
    Ok(line_regions(probabilities, map_width, map_height)
        .into_iter()
        .take(limit)
        .map(|rect| rect.into_source((map_width, map_height), image.dimensions()))
        .collect())
}

fn line_regions(prob: &[f32], width: u32, height: u32) -> Vec<Region> {
    let mut used = vec![false; prob.len()];
    let mut neighbours = Vec::new();
    let mut regions = Vec::new();
    let stride = width as usize;
    for (i, &score) in prob.iter().enumerate() {
        if score < 0.34 || used[i] {
            continue;
        }
        used[i] = true;
        neighbours.clear();
        neighbours.push(i);
        let mut index = 0;
        let (x, y) = (i as u32 % width, i as u32 / width);
        let mut rect = Region {
            left: x,
            top: y,
            right: x + 1,
            bottom: y + 1,
        };
        let mut strength = 0.0;
        while let Some(&pixel) = neighbours.get(index) {
            index += 1;
            strength += prob[pixel];
            let (x, y) = (pixel as u32 % width, pixel as u32 / width);
            rect.left = rect.left.min(x);
            rect.right = rect.right.max(x + 1);
            rect.top = rect.top.min(y);
            rect.bottom = rect.bottom.max(y + 1);
            for j in [
                (x > 0).then(|| pixel - 1),
                (x + 1 < width).then(|| pixel + 1),
                (y > 0).then(|| pixel - stride),
                (y + 1 < height).then(|| pixel + stride),
            ]
            .into_iter()
            .flatten()
            {
                if !used[j] && prob[j] >= 0.34 {
                    used[j] = true;
                    neighbours.push(j);
                }
            }
        }
        if rect.width() >= 5
            && rect.height() >= 4
            && neighbours.len() >= 18
            && strength / neighbours.len() as f32 >= 0.48
        {
            regions.push(rect);
        }
    }
    regions.sort_unstable_by_key(|rect| (rect.centre(), rect.left));
    let mut start = 0;
    while start < regions.len() {
        let baseline = regions[start];
        let tolerance = baseline.height().div_ceil(2).max(3);
        let end = start
            + regions[start..]
                .partition_point(|rect| rect.centre() <= baseline.centre() + tolerance);
        regions[start..end].sort_unstable_by_key(|rect| rect.left);
        start = end;
    }
    regions
}

fn read_page(image: &RgbaImage) -> Result<Reading, String> {
    let dictionary = std::fs::read_to_string(folder()?.join("latin-dictionary.txt"))
        .map_err(|error| error.to_string())?;
    let alphabet = std::iter::once("")
        .chain(dictionary.lines())
        .chain(std::iter::once(" "))
        .collect::<Vec<_>>();
    let regions = detect(image)?;
    let mut recognition = session("text-rec.onnx")?;
    let mut lines = Vec::new();
    let mut confidence = 0.0;
    let mut characters = 0;
    let mut prior: Option<Region> = None;
    for rect in regions {
        let patch =
            imageops::crop_imm(image, rect.left, rect.top, rect.width(), rect.height()).to_image();
        let (text, score, count) = recognise_line(&mut recognition, &patch, &alphabet)?;
        if text.is_empty() {
            continue;
        }
        if prior.is_some_and(|last| {
            last.centre().abs_diff(rect.centre()) <= last.height().min(rect.height()) / 3
                && last.left < rect.left
        }) {
            if let Some(line) = lines.last_mut() {
                let line: &mut String = line;
                line.push(' ');
                line.push_str(&text);
            }
        } else {
            lines.push(text);
        }
        prior = Some(rect);
        confidence += score;
        characters += count;
    }
    if lines.is_empty() {
        return Err("Aucun texte lisible détecté dans cette image.".into());
    }
    Ok(Reading {
        text: lines.join("\n"),
        confidence: Some(confidence / characters.max(1) as f32),
        uncertain_lines: Vec::new(),
    })
}

fn recognise_line(
    session: &mut Session,
    image: &RgbaImage,
    alphabet: &[&str],
) -> Result<(String, f32, usize), String> {
    let resized_width = ((48 * u64::from(image.width())).div_ceil(u64::from(image.height().max(1))))
        .clamp(4, 1536) as u32;
    let width = resized_width.div_ceil(32).max(2) * 32;
    let scaled = imageops::resize(image, resized_width, 48, imageops::FilterType::Triangle);
    let mut pixels = vec![0.0f32; (3 * 48 * width) as usize];
    for channel in 0..3 {
        for (x, y, pixel) in scaled.enumerate_pixels() {
            pixels[(channel * 48 * width as usize) + (y * width + x) as usize] =
                f32::from(pixel[2 - channel]) / 127.5 - 1.0;
        }
    }
    let value = Tensor::from_array(([1, 3, 48, width as usize], pixels))
        .map_err(|error| error.to_string())?;
    let outputs = session
        .run(ort::inputs![value])
        .map_err(|error| error.to_string())?;
    let (shape, probability) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|error| error.to_string())?;
    if shape.len() != 3 || shape[0] != 1 || shape[2] as usize != alphabet.len() {
        return Err("Le dictionnaire OCR ne correspond pas au modèle.".into());
    }
    Ok(decode_ctc(probability, alphabet))
}

fn decode_ctc(probability: &[f32], alphabet: &[&str]) -> (String, f32, usize) {
    let mut text = String::new();
    let mut prior = 0;
    let mut score = 0.0;
    let mut count = 0;
    for row in probability.chunks_exact(alphabet.len()) {
        if let Some((index, &confidence)) = row.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))
        {
            if index != 0 && index != prior {
                text.push_str(alphabet[index]);
                score += confidence;
                count += 1;
            }
            prior = index;
        }
    }
    (text.trim().into(), score, count)
}

fn read_formula(image: &RgbaImage) -> Result<Reading, String> {
    let mut mono = GrayImage::from_fn(image.width(), image.height(), |x, y| {
        Luma([crate::pipeline::luma(&image[(x, y)].0)])
    });
    let (mut low, mut high) = (255, 0);
    for value in mono.as_raw() {
        low = low.min(*value);
        high = high.max(*value);
    }
    if high.saturating_sub(low) < 17 {
        return Err("Sélectionne une formule avec des traits visibles.".into());
    }
    let limit = u16::from(low) + u16::from(high - low) * 200 / 255;
    let mut bounds = None::<Region>;
    for (x, y, value) in mono.enumerate_pixels() {
        if u16::from(value[0]) < limit {
            let region = bounds.get_or_insert(Region {
                left: x,
                top: y,
                right: x + 1,
                bottom: y + 1,
            });
            region.left = region.left.min(x);
            region.right = region.right.max(x + 1);
            region.bottom = y + 1;
        }
    }
    if let Some(rect) = bounds {
        mono =
            imageops::crop_imm(&mono, rect.left, rect.top, rect.width(), rect.height()).to_image();
    }
    const SIZE: u32 = 384;
    let ratio = SIZE as f64 / mono.width().max(mono.height()) as f64;
    let w = (mono.width() as f64 * ratio).round().max(1.0) as u32;
    let h = (mono.height() as f64 * ratio).round().max(1.0) as u32;
    let reduced = imageops::resize(&mono, w, h, imageops::FilterType::Lanczos3);
    let mut padded = GrayImage::new(SIZE, SIZE);
    imageops::replace(
        &mut padded,
        &reduced,
        i64::from((SIZE - w) / 2),
        i64::from((SIZE - h) / 2),
    );
    let data = padded
        .into_raw()
        .into_iter()
        .map(|value| (f32::from(value) / 255.0 - 0.7931) / 0.1738)
        .collect::<Vec<_>>();
    let input = Tensor::from_array(([1, 1, SIZE as usize, SIZE as usize], data))
        .map_err(|error| error.to_string())?;
    let mut formula = session("formula.onnx")?;
    let outputs = formula
        .run(ort::inputs![input])
        .map_err(|error| error.to_string())?;
    let (_, ids) = outputs[0]
        .try_extract_tensor::<i64>()
        .map_err(|error| error.to_string())?;
    let data = std::fs::read(folder()?.join("formula-tokenizer.json"))
        .map_err(|error| error.to_string())?;
    let text = decode_formula(ids, &data)?;
    if text.is_empty() {
        return Err("Aucune formule reconnue dans cette zone.".into());
    }
    Ok(Reading {
        text,
        confidence: None,
        uncertain_lines: Vec::new(),
    })
}

#[derive(serde::Deserialize)]
struct Tokenizer {
    model: TokenModel,
    added_tokens: Vec<Special>,
}

#[derive(serde::Deserialize)]
struct TokenModel {
    vocab: HashMap<String, i64>,
}

#[derive(serde::Deserialize)]
struct Special {
    id: i64,
    special: bool,
}

fn decode_formula(ids: &[i64], data: &[u8]) -> Result<String, String> {
    let config: Tokenizer = serde_json::from_slice(data).map_err(|error| error.to_string())?;
    let vocab = config
        .model
        .vocab
        .iter()
        .map(|(token, id)| (*id, token))
        .collect::<HashMap<_, _>>();
    let mut bytes = Vec::new();
    let mut byte_map = HashMap::new();
    let mut extra = 256;
    for byte in 0..=255u8 {
        let code = if matches!(byte, 33..=126 | 161..=172 | 174..=255) {
            u32::from(byte)
        } else {
            let code = extra;
            extra += 1;
            code
        };
        if let Some(ch) = char::from_u32(code) {
            byte_map.insert(ch, byte);
        }
    }
    for &id in ids.iter().take(1024).take_while(|&&id| id != 2) {
        if config
            .added_tokens
            .iter()
            .any(|token| token.id == id && token.special)
        {
            continue;
        }
        if let Some(value) = vocab.get(&id) {
            for ch in value.chars() {
                if let Some(&byte) = byte_map.get(&ch) {
                    bytes.push(byte);
                } else {
                    bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                }
            }
        }
    }
    Ok(String::from_utf8_lossy(&bytes).trim().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctc_preserves_repeated_letters_only_across_the_blank() {
        let alphabet = ["", "a", "é"];
        let tokens = [1, 1, 0, 1, 2, 2];
        let input = tokens
            .into_iter()
            .flat_map(|token| (0..3).map(move |value| f32::from(value == token)))
            .collect::<Vec<_>>();
        assert_eq!(decode_ctc(&input, &alphabet), ("aaé".into(), 3.0, 3));
    }

    #[test]
    #[ignore = "Nécessite les modèles et la bibliothèque ONNX Runtime du portable"]
    fn reads_french_and_a_mathematical_fraction() {
        let fixture = |data: &[u8]| image::load_from_memory(data).unwrap().into_rgba8();
        let page = fixture(include_bytes!("testdata/ocr-francais.png"));
        let text = read(&page, Mode::Text).unwrap();
        assert!(text.text.contains("équation"), "{}", text.text);
        assert!(text.text.contains("géométrie"), "{}", text.text);
        let expression = fixture(include_bytes!("testdata/ocr-fraction.png"));
        let formula = read(&expression, Mode::Formula).unwrap();
        let compact: String = formula
            .text
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        assert!(
            compact.contains(r"\frac{3}{8}") && compact.contains(r"\sqrt{x^{2}+1}"),
            "{}",
            formula.text
        );
    }
}
