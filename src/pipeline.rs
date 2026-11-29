use crate::gpu::{Engine, Gpu};
use image::{imageops, GrayImage, RgbaImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Noise {
    #[default]
    Aucun,
    Median,
    Gaussien,
    Bilateral,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Threshold {
    #[default]
    Aucun,
    Moyenne,
    Gaussien,
    Sauvola,
    Otsu,
    Bradley,
    Niblack,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub student_paper: bool,
    pub classic_paper: bool,
    pub auto_document: bool,
    pub intensity: u8,
    pub fusion_frames: u32,
    pub natural_paper: bool,
    pub direct_net: bool,
    pub grid_strength: u8,
    pub paper_style: u8,
    pub brightness: f32,
    pub engine_mode: crate::engine::Mode,
    pub temporal: f32,
    pub anti_flicker: bool,
    pub neural: bool,
    pub neural_model: crate::sr::Model,
    pub neural_live: bool,
    pub restoration: crate::restoration::Model,
    pub output_height: u32,
    pub highlight_recovery: f32,
    pub contrast: f32,
    pub gamma: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub tint: f32,
    pub white_balance: bool,
    pub grayscale: bool,
    pub invert: bool,
    pub levels: bool,
    pub automatic: bool,
    pub locked: bool,
    pub shadows: f32,
    pub clahe: f32,
    pub clip: f32,
    pub tile: u32,
    pub sharpen: f32,
    pub radius: f32,
    pub edge: f32,
    pub noise: Noise,
    pub threshold: Threshold,
    pub window: u32,
    pub sensitivity: f32,
    pub binary_mix: f32,
    pub rotation: u32,
    pub rotation_degrees: u16,
    pub perspective: bool,
    pub corners: crate::perspective::Corners,
    pub zoom: f32,
    pub upscale: f32,
    pub lanczos: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            student_paper: false,
            classic_paper: false,
            auto_document: true,
            intensity: 100,
            fusion_frames: 0,
            natural_paper: false,
            direct_net: false,
            grid_strength: 0,
            paper_style: 0,
            brightness: 0.0,
            engine_mode: crate::engine::Mode::Manuel,
            temporal: 0.0,
            anti_flicker: false,
            neural: false,
            neural_model: crate::sr::Model::Aucun,
            neural_live: false,
            restoration: crate::restoration::Model::Aucun,
            output_height: 0,
            highlight_recovery: 0.0,
            contrast: 1.0,
            gamma: 1.0,
            saturation: 1.0,
            temperature: 0.0,
            tint: 0.0,
            white_balance: false,
            grayscale: false,
            invert: false,
            levels: false,
            automatic: false,
            locked: false,
            shadows: 0.0,
            clahe: 0.0,
            clip: 2.0,
            tile: 96,
            sharpen: 0.0,
            radius: 1.2,
            edge: 3.0,
            noise: Noise::Aucun,
            threshold: Threshold::Aucun,
            window: 31,
            sensitivity: 9.0,
            binary_mix: 1.0,
            rotation: 0,
            rotation_degrees: 0,
            perspective: false,
            corners: crate::perspective::FRAME,
            zoom: 1.0,
            upscale: 1.0,
            lanczos: false,
        }
    }
}

impl Settings {
    pub fn rotation_angle(&self) -> u16 {
        ((self.rotation % 4 * 90 + u32::from(self.rotation_degrees)) % 360) as u16
    }

    pub fn set_rotation_angle(&mut self, angle: u16) {
        self.rotation = 0;
        self.rotation_degrees = angle % 360;
    }
}

pub const PROFILES: [(&str, &str); 13] = [
    ("original", "Original"),
    ("automatique", "Automatique"),
    ("copie", "Copie d’élève"),
    ("crayon", "Crayon à papier"),
    ("imprime", "Document imprimé"),
    ("noir-et-blanc", "Noir et blanc"),
    ("manuel", "Manuel scolaire"),
    ("geometrie", "Géométrie"),
    ("faible-luminosite", "Faible luminosité"),
    ("sciences", "Objets et sciences"),
    ("accessibilite", "Accessibilité"),
    ("eclairage-difficile", "Éclairage difficile"),
    ("mandapaper", "MandaPaper"),
];

pub fn profile(id: &str) -> Option<Settings> {
    let s = match crate::direct::canonical_profile(id) {
        "original" => Settings::default(),
        crate::direct::PROFILE => Settings {
            direct_net: true,
            ..Settings::default()
        },
        crate::direct::FAST_AI | crate::direct::DETAIL_AI => Settings {
            direct_net: true,
            neural_live: true,
            neural_model: if id == crate::direct::FAST_AI {
                crate::sr::Model::Fsrcnn
            } else {
                crate::sr::Model::EspcnX2
            },
            ..Settings::default()
        },
        "hd-paper" => Settings {
            student_paper: true,
            classic_paper: true,
            grid_strength: 20,
            fusion_frames: 4,
            ..Settings::default()
        },
        "mandapaper" => Settings {
            shadows: 0.55,
            highlight_recovery: 0.15,
            white_balance: true,
            engine_mode: crate::engine::Mode::Fidelite,
            ..Settings::default()
        },
        "eclairage-difficile" => Settings {
            highlight_recovery: 0.88,
            white_balance: true,
            ..Settings::default()
        },
        "automatique" => Settings {
            automatic: true,
            sharpen: 0.35,
            ..Settings::default()
        },
        "copie" => Settings {
            shadows: 0.60,
            clahe: 0.40,
            sharpen: 0.55,
            ..Settings::default()
        },
        "crayon" => Settings {
            shadows: 0.45,
            clahe: 0.7,
            sharpen: 0.8,
            noise: Noise::Bilateral,
            ..Settings::default()
        },
        "imprime" => Settings {
            levels: true,
            sharpen: 0.6,
            contrast: 1.15,
            ..Settings::default()
        },
        "noir-et-blanc" => Settings {
            threshold: Threshold::Sauvola,
            ..Settings::default()
        },
        "manuel" => Settings {
            white_balance: true,
            sharpen: 0.35,
            contrast: 1.06,
            ..Settings::default()
        },
        "geometrie" => Settings {
            sharpen: 0.65,
            edge: 2.0,
            clahe: 0.2,
            ..Settings::default()
        },
        "faible-luminosite" => Settings {
            gamma: 1.35,
            levels: true,
            noise: Noise::Bilateral,
            clahe: 0.25,
            ..Settings::default()
        },
        "sciences" => Settings {
            sharpen: 0.35,
            ..Settings::default()
        },
        "accessibilite" => Settings {
            contrast: 1.3,
            zoom: 1.5,
            levels: true,
            ..Settings::default()
        },
        _ => return None,
    };
    Some(s)
}

pub fn luma(px: &[u8]) -> u8 {
    ((54 * u32::from(px[0]) + 183 * u32::from(px[1]) + 19 * u32::from(px[2]) + 128) >> 8) as u8
}

pub fn histogram(src: &RgbaImage) -> [u32; 256] {
    let mut hist = [0; 256];
    for px in src.as_raw().as_chunks::<4>().0 {
        hist[luma(px) as usize] += 1;
    }
    hist
}

fn percentile(hist: &[u32; 256], ratio: f32) -> f32 {
    let target = (hist.iter().sum::<u32>() as f32 * ratio).ceil().max(1.0) as u32;
    let mut total = 0;
    for (i, &n) in hist.iter().enumerate() {
        total += n;
        if total >= target {
            return i as f32;
        }
    }
    255.0
}

pub struct Tone {
    pub lut: [u8; 256],
    pub gains: [f32; 3],
    pub shifts: [f32; 3],
    pub saturation: f32,
    pub invert: bool,
}

#[derive(Default)]
pub struct Pipeline {
    levels: Option<[f32; 2]>,
    gains: Option<[f32; 3]>,
    signature: Option<[f32; 16]>,
    stable: u32,
    exposure: Option<f32>,
    fusion: crate::engine::Fusion,
    exposure_stabilizer: crate::engine::Exposure,
    direct: crate::direct::Direct,
}

impl Pipeline {
    #[cfg(test)]
    pub fn process(&mut self, src: &RgbaImage, s: &Settings) -> RgbaImage {
        self.process_with(src, s, None, Engine::Cpu).0
    }

    pub fn process_with(
        &mut self,
        src: &RgbaImage,
        s: &Settings,
        gpu: Option<&mut Gpu>,
        engine: Engine,
    ) -> (RgbaImage, bool, Option<String>) {
        let settings;
        let mut page_detected = false;
        let (mut out, s) = if s.student_paper
            && !s.classic_paper
            && s.perspective
            && s.corners != crate::perspective::FRAME
        {
            if let Some(rectified) = crate::perspective::rectify(src, s.corners) {
                page_detected = true;
                settings = Settings {
                    perspective: false,
                    ..s.clone()
                };
                (rectified, &settings)
            } else {
                (src.clone(), s)
            }
        } else {
            (src.clone(), s)
        };
        self.exposure_stabilizer.apply(&mut out, s.anti_flicker);
        self.fusion.apply(&mut out, s.temporal);
        self.prepare(&mut out, s);
        if s.direct_net {
            self.direct.apply(&mut out);
        }
        if s.student_paper {
            if s.classic_paper {
                crate::paper::classic(&mut out);
            } else {
                crate::paper::notebook(&mut out, page_detected || s.paper_style == 3);
            }
            crate::paper::grid(&mut out, s.grid_strength);
        } else if s.natural_paper {
            crate::paper::natural(&mut out);
        }
        let mut used = false;
        let mut failure = None;
        if let Some(tone) = self.tone(&out, s) {
            let grayscale_only = tone.saturation == 0.0
                && tone.gains == [1.0; 3]
                && tone.shifts == [0.0; 3]
                && !tone.invert
                && tone
                    .lut
                    .iter()
                    .enumerate()
                    .all(|(index, &value)| index == usize::from(value));
            if grayscale_only {
                out.par_chunks_exact_mut(4)
                    .with_min_len(4096)
                    .for_each(|pixel| {
                        let gray = luma(pixel);
                        pixel[..3].fill(gray);
                    });
            } else if let Some(gpu) =
                gpu.filter(|gpu| gpu.preferred(engine, out.as_raw().len() / 4))
            {
                match gpu.tone(&mut out, &tone) {
                    Ok(()) => used = true,
                    Err(error) => failure = Some(error),
                }
            }
            if !used && !grayscale_only {
                apply_tone(&mut out, &tone);
            }
        }
        self.finish(&mut out, s);
        (geometry(out, s), used, failure)
    }

    /// Lift the paper or the brighter midtones and sharpen the captured detail.
    /// This is applied once to each render of the frozen frame.
    pub fn enhance_frozen(&mut self, out: &mut RgbaImage, paper_already_corrected: bool) {
        if out.is_empty() {
            return;
        }
        let sample = sample_grid(out, 80, 60);
        let white = percentile(&histogram(&sample), 0.90);
        let light_neutral = sample
            .pixels()
            .filter(|p| {
                let [r, g, b, _] = p.0;
                luma(&p.0) >= 115 && r.max(g).max(b) - r.min(g).min(b) <= 32
            })
            .count();
        if !paper_already_corrected && white >= 150.0 && light_neutral * 5 >= sample.len() / 4 * 3 {
            let mut corrected = out.clone();
            crate::paper::improve(&mut corrected);
            out.par_chunks_exact_mut(4)
                .zip(corrected.par_chunks_exact(4))
                .for_each(|(px, paper)| {
                    for c in 0..3 {
                        px[c] = ((u16::from(px[c]) + 3 * u16::from(paper[c]) + 2) / 4) as u8;
                    }
                });
        } else if !paper_already_corrected {
            let lift = ((247.0 - white) * 0.26).clamp(0.0, 23.0);
            out.par_chunks_exact_mut(4).for_each(|px| {
                let luminance = f32::from(luma(px));
                let highlights = ((luminance - 88.0) / 126.0).clamp(0.0, 1.0);
                let available = f32::from(255 - *px[..3].iter().max().unwrap_or(&255));
                shift(px, (lift * highlights).min(available));
            });
        }
        self.finish(
            out,
            &Settings {
                sharpen: 0.55,
                radius: 0.9,
                edge: 3.0,
                ..Settings::default()
            },
        );
    }

    pub fn prepare(&mut self, out: &mut RgbaImage, s: &Settings) {
        if out.is_empty() {
            return;
        }
        match s.noise {
            Noise::Aucun => {}
            Noise::Median => *out = neighborhood(out, false),
            Noise::Gaussien => {
                let smoothed = gaussian(&gray(out), 0.7);
                out.par_chunks_exact_mut(4)
                    .zip(smoothed.as_raw().par_iter())
                    .for_each(|(px, &value)| {
                        shift(px, f32::from(value) - f32::from(luma(px)));
                    });
            }
            Noise::Bilateral => *out = neighborhood(out, true),
        }
        if s.shadows > 0.0 {
            correct_shadows(out, s.shadows.clamp(0.0, 1.0));
        }
    }

    fn tone(&mut self, out: &RgbaImage, s: &Settings) -> Option<Tone> {
        if out.is_empty() {
            return None;
        }
        if s.levels || s.automatic || s.white_balance {
            self.analyze(out, s.locked);
        }
        let [black, white] = if s.levels || s.automatic {
            self.levels.unwrap_or([0.0, 255.0])
        } else {
            [0.0, 255.0]
        };
        let gains = if s.white_balance || s.automatic {
            self.gains.unwrap_or([1.0; 3])
        } else {
            [1.0; 3]
        };
        let recovery = self.highlight_amount(out, s);
        if recovery > 0.0
            || s.levels
            || s.automatic
            || s.white_balance
            || s.brightness != 0.0
            || s.contrast != 1.0
            || s.gamma != 1.0
            || s.saturation != 1.0
            || s.temperature != 0.0
            || s.tint != 0.0
            || s.grayscale
            || s.invert
        {
            let lut: [u8; 256] = std::array::from_fn(|i| {
                let leveled = ((i as f32 - black) / (white - black).max(32.0)).clamp(0.0, 1.0);
                let lit = leveled
                    + s.brightness
                        * if s.brightness > 0.0 {
                            1.0 - leveled
                        } else {
                            leveled
                        };
                let contrasted = ((lit - 0.5) * s.contrast + 0.5).clamp(0.0, 1.0);
                // Monotonic highlight shoulder with a steep upper slope to retain bright detail.
                let contrasted =
                    contrasted - recovery * contrasted * (0.10 + 0.56 * (1.0 - contrasted));
                byte(
                    255.0
                        * contrasted
                            .clamp(0.0, 1.0)
                            .powf(1.0 / s.gamma.clamp(0.25, 4.0)),
                )
            });
            return Some(Tone {
                lut,
                gains,
                shifts: [s.temperature * 25.0, s.tint * 25.0, -s.temperature * 25.0],
                saturation: if s.grayscale { 0.0 } else { s.saturation },
                invert: s.invert && s.threshold == Threshold::Aucun,
            });
        }
        None
    }

    fn highlight_amount(&mut self, out: &RgbaImage, settings: &Settings) -> f32 {
        let strength = settings.highlight_recovery.clamp(0.0, 1.0);
        if strength == 0.0 {
            self.exposure = None;
            return 0.0;
        }
        if settings.locked {
            if let Some(exposure) = self.exposure {
                return strength * exposure;
            }
        }
        let reduced = sample_grid(out, 64, 48);
        let upper = percentile(&histogram(&reduced), 0.75);
        let target = ((upper - 138.0) / 88.0).clamp(0.0, 1.0);
        let smoothed = self
            .exposure
            .map_or(target, |old| old + (target - old) * 0.07);
        self.exposure = Some(smoothed);
        strength * smoothed
    }

    fn finish(&mut self, out: &mut RgbaImage, s: &Settings) {
        if out.is_empty() {
            return;
        }
        if s.clahe > 0.0 {
            clahe(
                out,
                s.tile.clamp(16, 256),
                s.clip.clamp(1.0, 8.0),
                s.clahe.clamp(0.0, 1.0),
            );
        }
        if s.sharpen > 0.0 {
            let blurred = gaussian(&gray(out), s.radius.clamp(0.4, 5.0));
            out.par_chunks_exact_mut(4)
                .zip(blurred.as_raw().par_iter())
                .for_each(|(px, &blur)| {
                    let diff = f32::from(luma(px)) - f32::from(blur);
                    let detail = diff.signum() * (diff.abs() - s.edge).max(0.0);
                    shift(px, (detail * s.sharpen).clamp(-22.0, 22.0));
                });
        }
        if s.threshold != Threshold::Aucun {
            threshold(out, s);
        }
    }

    fn analyze(&mut self, out: &RgbaImage, locked: bool) {
        if locked && self.levels.is_some() {
            return;
        }
        let small = sample_grid(out, 96, 72);
        let hist = histogram(&small);
        let mut signature = [0.0; 16];
        let count = small.width() as f32 * small.height() as f32;
        for (i, &n) in hist.iter().enumerate() {
            signature[i / 16] += n as f32 / count;
        }
        let change = self.signature.map_or(0.0, |previous| {
            previous
                .iter()
                .zip(signature)
                .map(|(a, b)| (a - b).abs())
                .sum()
        });
        self.signature = Some(signature);
        self.stable = if change < 0.12 {
            self.stable.saturating_add(1)
        } else {
            0
        };
        if self.levels.is_some() && self.stable < 5 {
            return;
        }
        let low = percentile(&hist, 0.02).min(85.0);
        let high = percentile(&hist, 0.985).max(165.0);
        let mut channels = [0.0; 3];
        let mut samples = 0.0;
        for px in small.as_raw().as_chunks::<4>().0 {
            let lo = px[..3].iter().copied().min().unwrap_or(0);
            let hi = px[..3].iter().copied().max().unwrap_or(0);
            if lo > 110 && hi < 250 && hi - lo < 45 {
                for c in 0..3 {
                    channels[c] += f32::from(px[c]);
                }
                samples += 1.0;
            }
        }
        let gains = if samples > 8.0 {
            let neutral = channels.iter().sum::<f32>() / 3.0;
            channels.map(|value| (neutral / value).clamp(0.85, 1.15))
        } else {
            [1.0; 3]
        };
        let smooth = |old: f32, new: f32| old + (new - old) * 0.035;
        self.levels = Some(self.levels.map_or([low, high], |old| {
            [smooth(old[0], low), smooth(old[1], high)]
        }));
        self.gains = Some(self.gains.map_or(gains, |old| {
            std::array::from_fn(|i| smooth(old[i], gains[i]))
        }));
    }
}

fn apply_tone(out: &mut RgbaImage, tone: &Tone) {
    out.par_chunks_exact_mut(4).for_each(|px| {
        for (i, channel) in px[..3].iter_mut().enumerate() {
            *channel = byte(f32::from(*channel) * tone.gains[i] + tone.shifts[i]);
        }
        let y = f32::from(luma(px));
        shift(px, f32::from(tone.lut[y as usize]) - y);
        let y = f32::from(luma(px));
        for channel in &mut px[..3] {
            *channel = byte(y + tone.saturation * (f32::from(*channel) - y));
            if tone.invert {
                *channel = 255 - *channel;
            }
        }
    });
}

fn rotate_degrees(image: &RgbaImage, angle: u16) -> RgbaImage {
    let (sin, cos) = f32::from(angle).to_radians().sin_cos();
    let (w, h) = (image.width(), image.height());
    let (wf, hf) = (w as f32, h as f32);
    let width = (wf * cos.abs() + hf * sin.abs()).ceil() as u32;
    let height = (wf * sin.abs() + hf * cos.abs()).ceil() as u32;
    let mut rotated = RgbaImage::new(width, height);
    let source = image.as_raw().as_chunks::<4>().0;
    let stride = w as usize;
    let (center_x, center_y) = ((wf - 1.0) * 0.5, (hf - 1.0) * 0.5);
    let (dest_x, dest_y) = ((width as f32 - 1.0) * 0.5, (height as f32 - 1.0) * 0.5);
    rotated
        .par_chunks_exact_mut(width as usize * 4)
        .with_min_len(8)
        .enumerate()
        .for_each(|(row, pixels)| {
            let dy = row as f32 - dest_y;
            let row_x = sin * dy + center_x;
            let row_y = cos * dy + center_y;
            for (col, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let dx = col as f32 - dest_x;
                let x = cos * dx + row_x;
                let y = -sin * dx + row_y;
                if x < -0.5 || y < -0.5 || x > wf - 0.5 || y > hf - 0.5 {
                    continue;
                }
                let x = x.clamp(0.0, wf - 1.0);
                let y = y.clamp(0.0, hf - 1.0);
                let (x0, y0) = (x as usize, y as usize);
                let x1 = (x0 + 1).min(stride - 1);
                let y1 = (y0 + 1).min(h as usize - 1);
                let (fx, fy) = (x.fract(), y.fract());
                let a = source[y0 * stride + x0];
                let b = source[y0 * stride + x1];
                let c = source[y1 * stride + x0];
                let d = source[y1 * stride + x1];
                for channel in 0..4 {
                    let a = f32::from(a[channel]) * (1.0 - fx) + f32::from(b[channel]) * fx;
                    let b = f32::from(c[channel]) * (1.0 - fx) + f32::from(d[channel]) * fx;
                    pixel[channel] = (a * (1.0 - fy) + b * fy).round() as u8;
                }
            }
        });
    rotated
}

pub fn geometry(mut out: RgbaImage, s: &Settings) -> RgbaImage {
    if out.is_empty() {
        return out;
    }
    if s.perspective && s.corners != crate::perspective::FRAME {
        if let Some(corrected) = crate::perspective::rectify(&out, s.corners) {
            out = corrected;
        }
    }
    out = match s.rotation_angle() {
        0 => out,
        90 => imageops::rotate90(&out),
        180 => imageops::rotate180(&out),
        270 => imageops::rotate270(&out),
        angle => rotate_degrees(&out, angle),
    };
    if s.zoom > 1.0 {
        let width = ((out.width() as f32 / s.zoom.clamp(1.0, 8.0)) as u32).max(1);
        let height = ((out.height() as f32 / s.zoom.clamp(1.0, 8.0)) as u32).max(1);
        out = imageops::crop_imm(
            &out,
            (out.width() - width) / 2,
            (out.height() - height) / 2,
            width,
            height,
        )
        .to_image();
    }
    if matches!(s.output_height, 1080 | 1440 | 2160) {
        let scale = (s.output_height as f32 / out.height() as f32)
            .min((3840.0 / out.width() as f32).max(f32::EPSILON));
        let width = (out.width() as f32 * scale).round().max(1.0) as u32;
        let height = (out.height() as f32 * scale).round().max(1.0) as u32;
        if out.dimensions() != (width, height) {
            return imageops::resize(&out, width, height, imageops::FilterType::Lanczos3);
        }
    } else if s.upscale > 1.0 {
        let max_scale = (32_000_000.0 / (out.width() as f32 * out.height() as f32)).sqrt();
        let scale = s.upscale.clamp(1.0, 4.0).min(max_scale);
        if scale > 1.0 {
            let filter = if s.lanczos {
                imageops::FilterType::Lanczos3
            } else {
                imageops::FilterType::CatmullRom
            };
            out = imageops::resize(
                &out,
                (out.width() as f32 * scale) as u32,
                (out.height() as f32 * scale) as u32,
                filter,
            );
        }
    }
    out
}

fn byte(value: f32) -> u8 {
    (value.clamp(0.0, 255.0) + 0.5) as u8
}

fn shift(px: &mut [u8], delta: f32) {
    for channel in &mut px[..3] {
        *channel = byte(f32::from(*channel) + delta);
    }
}

fn gray(src: &RgbaImage) -> GrayImage {
    let mut result = GrayImage::new(src.width(), src.height());
    result
        .par_iter_mut()
        .zip(src.par_chunks_exact(4))
        .for_each(|(value, px)| *value = luma(px));
    result
}

fn sample_grid(src: &RgbaImage, max_width: u32, max_height: u32) -> RgbaImage {
    let width = src.width().min(max_width);
    let height = src.height().min(max_height);
    let pick = |coordinate: u32, original: u32, sampled: u32| {
        ((2 * u64::from(coordinate) + 1) * u64::from(original) / (2 * u64::from(sampled))) as u32
    };
    RgbaImage::from_fn(width, height, |x, y| {
        src[(pick(x, src.width(), width), pick(y, src.height(), height))]
    })
}

fn correct_shadows(out: &mut RgbaImage, amount: f32) {
    let sampled = sample_grid(out, 160, 160);
    let small = gray(&sampled);
    let background = gaussian(&morph(&morph(&small, true), false), 3.0);
    let axis = |source: u32, dest: u32| {
        (0..dest)
            .map(|i| {
                let coordinate = ((i as f32 + 0.5) * source as f32 / dest as f32 - 0.5)
                    .clamp(0.0, (source - 1) as f32);
                (
                    coordinate as u32,
                    (coordinate as u32 + 1).min(source - 1),
                    coordinate.fract(),
                )
            })
            .collect::<Vec<_>>()
    };
    let xs = axis(background.width(), out.width());
    let ys = axis(background.height(), out.height());
    let gains: [f32; 256] = std::array::from_fn(|i| 245.0 / i.max(40) as f32);
    out.par_chunks_mut(xs.len() * 4)
        .zip(ys.par_iter())
        .for_each(|(row, &(y0, y1, dy))| {
            for (px, &(x0, x1, dx)) in row.as_chunks_mut::<4>().0.iter_mut().zip(&xs) {
                let a = f32::from(background[(x0, y0)][0]);
                let b = f32::from(background[(x1, y0)][0]);
                let c = f32::from(background[(x0, y1)][0]);
                let d = f32::from(background[(x1, y1)][0]);
                let t = a + (b - a) * dx;
                let v = c + (d - c) * dx;
                let base = usize::from(byte(t + (v - t) * dy));
                let value = f32::from(luma(px));
                shift(px, ((value * gains[base]).min(255.0) - value) * amount);
            }
        });
}

/// Separable Gaussian with replicated borders and fixed-point weights.
/// Unit-sum weights keep a constant luminance unchanged.
fn gaussian(src: &GrayImage, sigma: f32) -> GrayImage {
    let (w, h) = (src.width() as usize, src.height() as usize);
    let radius = (3.0 * sigma).ceil() as usize;
    let weights: Vec<_> = (0..=2 * radius)
        .map(|i| {
            let distance = i.abs_diff(radius) as f32;
            (-0.5 * (distance / sigma).powi(2)).exp()
        })
        .collect();
    let normalizer = weights.iter().sum::<f32>();
    let mut kernel: Vec<u32> = weights
        .iter()
        .map(|weight| (weight * 256.0 / normalizer).round() as u32)
        .collect();
    kernel[radius] = (kernel[radius] as i32 + 256 - kernel.iter().sum::<u32>() as i32) as u32;
    let mut horizontal = vec![0u16; w * h];
    horizontal
        .par_chunks_mut(w)
        .zip(src.as_raw().par_chunks(w))
        .for_each_init(
            || vec![0u8; w + 2 * radius],
            |pad, (out, input)| {
                pad[..radius].fill(input[0]);
                pad[radius..radius + w].copy_from_slice(input);
                pad[radius + w..].fill(input[w - 1]);
                for (value, window) in out.iter_mut().zip(pad.windows(kernel.len())) {
                    *value = window
                        .iter()
                        .zip(&kernel)
                        .map(|(&v, &weight)| u32::from(v) * weight)
                        .sum::<u32>() as u16;
                }
            },
        );
    let mut out = GrayImage::new(src.width(), src.height());
    out.par_chunks_mut(w).enumerate().for_each_init(
        || vec![0u32; w],
        |sum, (y, row)| {
            sum.fill(0);
            for (i, &weight) in kernel.iter().enumerate() {
                let input_y = (y + i).saturating_sub(radius).min(h - 1);
                let input = &horizontal[input_y * w..][..w];
                for (total, &value) in sum.iter_mut().zip(input) {
                    *total += u32::from(value) * weight;
                }
            }
            for (value, &total) in row.iter_mut().zip(sum.iter()) {
                *value = ((total + 32768) >> 16) as u8;
            }
        },
    );
    out
}

fn morph(src: &GrayImage, max: bool) -> GrayImage {
    GrayImage::from_fn(src.width(), src.height(), |x, y| {
        let mut value = if max { 0 } else { 255 };
        for row in y.saturating_sub(4)..=(y + 4).min(src.height() - 1) {
            for col in x.saturating_sub(4)..=(x + 4).min(src.width() - 1) {
                let sample = src[(col, row)][0];
                value = if max {
                    value.max(sample)
                } else {
                    value.min(sample)
                };
            }
        }
        image::Luma([value])
    })
}

fn neighborhood(src: &RgbaImage, bilateral: bool) -> RgbaImage {
    let width = src.width() as usize;
    let lumas = gray(src);
    let range_weights: [f32; 256] =
        std::array::from_fn(|i| 1.0 / (1.0 + (i as f32 / 12.0).powi(4)));
    let mut out = src.clone();
    out.par_chunks_exact_mut(4).enumerate().for_each(|(i, px)| {
        let (x, y) = ((i % width) as u32, (i / width) as u32);
        let center = luma(px);
        let mut window = [0; 9];
        let mut n = 0;
        let mut sum = 0.0;
        let mut weights = 0.0;
        for row in y.saturating_sub(1)..=(y + 1).min(src.height() - 1) {
            for col in x.saturating_sub(1)..=(x + 1).min(src.width() - 1) {
                let v = lumas[(col, row)][0];
                window[n] = v;
                n += 1;
                if bilateral {
                    let range = range_weights[usize::from(v.abs_diff(center))];
                    let spatial = 1.0 + (x.abs_diff(col) + y.abs_diff(row)) as f32;
                    let weight = range / spatial;
                    sum += weight * f32::from(v);
                    weights += weight;
                }
            }
        }
        let target = if bilateral {
            sum / weights
        } else {
            window[..n].sort_unstable();
            f32::from(window[n / 2])
        };
        shift(px, target - f32::from(center));
    });
    out
}

fn clahe(out: &mut RgbaImage, tile: u32, clip: f32, mix: f32) {
    let (w, h) = out.dimensions();
    let (nx, ny) = (w.div_ceil(tile), h.div_ceil(tile));
    let (tw, th) = (w as f32 / nx as f32, h as f32 / ny as f32);
    let table: Vec<[f32; 256]> = (0..nx * ny)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % nx, i / nx);
            let (x0, x1) = (x * w / nx, (x + 1) * w / nx);
            let (y0, y1) = (y * h / ny, (y + 1) * h / ny);
            let total = (x1 - x0) * (y1 - y0);
            let mut hist = [0u32; 256];
            for row in y0..y1 {
                for col in x0..x1 {
                    hist[luma(&out[(col, row)].0) as usize] += 1;
                }
            }
            if hist.contains(&total) {
                return std::array::from_fn(|i| i as f32);
            }
            let limit = ((clip * total as f32 / 256.0) as u32).max(1);
            let mut excess = 0;
            for entry in &mut hist {
                excess += entry.saturating_sub(limit);
                *entry = (*entry).min(limit);
            }
            for entry in &mut hist {
                *entry += excess / 256;
            }
            let remainder = excess % 256;
            for i in 0..remainder {
                hist[(i * 256 / remainder) as usize] += 1;
            }
            let mut cumulative = 0;
            hist.map(|n| {
                cumulative += n;
                255.0 * cumulative as f32 / total as f32
            })
        })
        .collect();
    out.par_chunks_exact_mut(4).enumerate().for_each(|(i, px)| {
        let x = (((i % w as usize) as f32 + 0.5) / tw - 0.5).clamp(0.0, (nx - 1) as f32);
        let y = (((i / w as usize) as f32 + 0.5) / th - 0.5).clamp(0.0, (ny - 1) as f32);
        let (a, b) = (x as u32, y as u32);
        let (c, d) = ((a + 1).min(nx - 1), (b + 1).min(ny - 1));
        let l = luma(px) as usize;
        let lerp = |v, next, fraction: f32| v * (1.0 - fraction) + next * fraction;
        let top = lerp(
            table[(b * nx + a) as usize][l],
            table[(b * nx + c) as usize][l],
            x.fract(),
        );
        let bottom = lerp(
            table[(d * nx + a) as usize][l],
            table[(d * nx + c) as usize][l],
            x.fract(),
        );
        shift(px, mix * (lerp(top, bottom, y.fract()) - l as f32));
    });
}

fn otsu(hist: &[u32; 256]) -> f32 {
    let total = f64::from(hist.iter().sum::<u32>());
    let sum = hist
        .iter()
        .enumerate()
        .map(|(i, &n)| i as f64 * f64::from(n))
        .sum::<f64>();
    let (mut best, mut result, mut left, mut accum) = (-1.0, 127.0, 0.0, 0.0);
    for (i, &n) in hist.iter().enumerate() {
        left += f64::from(n);
        accum += i as f64 * f64::from(n);
        let right = total - left;
        if left == 0.0 || right == 0.0 {
            continue;
        }
        let variance = left * right * (accum / left - (sum - accum) / right).powi(2);
        if variance > best {
            best = variance;
            result = i as f32;
        }
    }
    result
}

fn threshold(out: &mut RgbaImage, s: &Settings) {
    let (w, h) = (out.width() as usize, out.height() as usize);
    let gray = gray(out);
    let radius = (s.window.clamp(3, 151) / 2) as usize;
    let global = if s.threshold == Threshold::Otsu {
        otsu(&histogram(out))
    } else {
        0.0
    };
    let gaussian = (s.threshold == Threshold::Gaussien)
        .then(|| gaussian(&gray, (radius as f32 / 3.0).max(0.5)));
    let local = matches!(
        s.threshold,
        Threshold::Moyenne | Threshold::Sauvola | Threshold::Bradley | Threshold::Niblack
    );
    let (mut sum, mut squared) = (Vec::new(), Vec::new());
    let stride = w + 1;
    if local {
        sum.resize(stride * (h + 1), 0u64);
        if matches!(s.threshold, Threshold::Sauvola | Threshold::Niblack) {
            squared.resize(sum.len(), 0u64);
        }
        for y in 0..h {
            let (mut row, mut row_sq) = (0, 0);
            for x in 0..w {
                let value = u64::from(gray.as_raw()[y * w + x]);
                let index = (y + 1) * stride + x + 1;
                row += value;
                sum[index] = sum[index - stride] + row;
                if !squared.is_empty() {
                    row_sq += value * value;
                    squared[index] = squared[index - stride] + row_sq;
                }
            }
        }
    }
    out.par_chunks_exact_mut(4).enumerate().for_each(|(i, px)| {
        let value = f32::from(gray.as_raw()[i]);
        let boundary = if let Some(image) = &gaussian {
            f32::from(image.as_raw()[i]) - s.sensitivity
        } else if local {
            let (x, y) = (i % w, i / w);
            let (x0, y0, x1, y1) = (
                x.saturating_sub(radius),
                y.saturating_sub(radius),
                (x + radius + 1).min(w),
                (y + radius + 1).min(h),
            );
            let area = ((x1 - x0) * (y1 - y0)) as f32;
            let region = |buf: &[u64]| {
                (buf[y1 * stride + x1] + buf[y0 * stride + x0]
                    - buf[y1 * stride + x0]
                    - buf[y0 * stride + x1]) as f32
                    / area
            };
            let mean = region(&sum);
            if s.threshold == Threshold::Bradley {
                mean * (1.0 - (s.sensitivity / 100.0).clamp(0.01, 0.8))
            } else if squared.is_empty() {
                mean - s.sensitivity
            } else {
                let deviation = (region(&squared) - mean * mean).max(0.0).sqrt();
                let k = (s.sensitivity / 40.0).clamp(0.01, 0.8);
                if s.threshold == Threshold::Niblack {
                    mean - k * deviation
                } else {
                    mean * (1.0 + k * (deviation / 128.0 - 1.0))
                }
            }
        } else {
            global - (s.sensitivity - 9.0)
        };
        let white = (value > boundary) ^ s.invert;
        let target = if white { 255.0 } else { 0.0 };
        for channel in &mut px[..3] {
            *channel = byte(f32::from(*channel) * (1.0 - s.binary_mix) + target * s.binary_mix);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degree_rotation_preserves_legacy_quarter_turns_and_keeps_the_frame() {
        let source = RgbaImage::from_pixel(60, 40, image::Rgba([30, 90, 210, 255]));
        let mut settings = Settings {
            rotation: 3,
            ..Settings::default()
        };
        assert_eq!(
            geometry(source.clone(), &settings),
            imageops::rotate270(&source)
        );
        settings.set_rotation_angle(45);
        let diagonal = geometry(source.clone(), &settings);
        assert_eq!(diagonal.dimensions(), (71, 71));
        assert_eq!(diagonal[(0, 0)].0[3], 0);
        assert_eq!(diagonal[(35, 35)].0, [30, 90, 210, 255]);
        settings.set_rotation_angle(360);
        assert_eq!(geometry(source.clone(), &settings), source);
    }

    #[test]
    fn one_click_enhancement_lightens_paper_and_sharpens_existing_detail() {
        let paper = RgbaImage::from_fn(270, 180, |x, y| {
            let value = (159 + x / 7) as u8;
            if y % 16 == 0 {
                image::Rgba([value - 29, value - 18, value, 255])
            } else {
                image::Rgba([value + 4, value, value - 4, 255])
            }
        });
        let mut output = paper.clone();
        let mut pipeline = Pipeline::default();
        pipeline.enhance_frozen(&mut output, false);
        assert_eq!(paper.dimensions(), output.dimensions());
        assert!(luma(&output[(50, 90)].0) >= luma(&paper[(50, 90)].0) + 35);
        assert!(output[(90, 80)][2] > output[(90, 80)][0] + 15);

        let edge = RgbaImage::from_fn(96, 64, |x, _| {
            let luminance = match x {
                ..=46 => 52,
                47 => 63,
                48 => 159,
                49..=50 => 219,
                _ => 230,
            };
            image::Rgba([luminance, luminance, luminance, 255])
        });
        let mut sharp = edge.clone();
        pipeline.enhance_frozen(&mut sharp, true);
        assert!(sharp[(48, 30)][0] - sharp[(47, 30)][0] > edge[(48, 30)][0] - edge[(47, 30)][0]);
    }

    #[test]
    fn original_is_exact() {
        let src = RgbaImage::from_fn(21, 7, |x, y| image::Rgba([x as u8, y as u8, 91, 255]));
        assert_eq!(src, Pipeline::default().process(&src, &Settings::default()));
    }

    #[test]
    fn threshold_preserves_a_thin_dark_line() {
        let src = RgbaImage::from_fn(97, 37, |x, _| {
            let v = if x == 48 { 70 } else { 140 + x as u8 };
            image::Rgba([v, v, v, 255])
        });
        for threshold in [
            Threshold::Moyenne,
            Threshold::Gaussien,
            Threshold::Sauvola,
            Threshold::Otsu,
        ] {
            let s = Settings {
                threshold,
                ..Settings::default()
            };
            let out = Pipeline::default().process(&src, &s);
            assert_eq!(out[(48, 18)][0], 0);
            assert_eq!(out[(49, 18)][0], 255);
        }
    }

    #[test]
    fn clahe_keeps_constant_tiles_unchanged() {
        let original = RgbaImage::from_pixel(107, 79, image::Rgba([123, 123, 123, 255]));
        let s = Settings {
            clahe: 1.0,
            tile: 24,
            ..Settings::default()
        };
        assert_eq!(original, Pipeline::default().process(&original, &s));
    }
}

#[cfg(test)]
mod measurements {
    use super::*;
    use std::{hint::black_box, time::Instant};

    #[test]
    #[ignore = "Mesure sur images synthétiques, à exécuter en Release"]
    fn mesure_full_hd() {
        let image = RgbaImage::from_fn(1920, 1080, |x, y| {
            let background = 125 + (x * 105 / 1920) as u8;
            let contrast = if y % 32 < 2 && (x % 50) < 32 { 27 } else { 0 };
            let value = background - contrast;
            image::Rgba([value, value, value, 255])
        });
        for (id, _) in PROFILES.into_iter().take(6) {
            let settings = profile(id).unwrap();
            let mut pipeline = Pipeline::default();
            black_box(pipeline.process(&image, &settings));
            let mut samples = [0.0_f64; 12];
            for time in &mut samples {
                let start = Instant::now();
                black_box(pipeline.process(black_box(&image), &settings));
                *time = start.elapsed().as_secs_f64() * 1000.0;
            }
            samples.sort_by(f64::total_cmp);
            println!(
                "{id}: médiane {:.2} ms, max {:.2} ms, n={}",
                (samples[5] + samples[6]) * 0.5,
                samples[11],
                samples.len()
            );
        }
    }

    #[test]
    fn shadow_correction_improves_background_uniformity() {
        let image = RgbaImage::from_fn(240, 160, |x, y| {
            let base = if x < 120 { 130 } else { 220 };
            let value = if y == 80 { base - 42 } else { base };
            image::Rgba([value, value, value, 255])
        });
        let settings = Settings {
            shadows: 0.85,
            ..Settings::default()
        };
        let output = Pipeline::default().process(&image, &settings);
        assert!(output[(30, 50)][0].abs_diff(output[(200, 50)][0]) < 35);
        assert!(output[(30, 50)][0].saturating_sub(output[(30, 80)][0]) >= 30);
    }
}

#[cfg(test)]
mod highlight_tests {
    use super::*;

    #[test]
    fn difficult_light_reduces_veil_and_retains_bright_detail() {
        let input = RgbaImage::from_fn(128, 24, |x, _| {
            let value = 140 + (x * 115 / 127) as u8;
            image::Rgba([value, value, value, 255])
        });
        let mut settings = profile("eclairage-difficile").unwrap();
        settings.white_balance = false;
        let output = Pipeline::default().process(&input, &settings);
        assert!(output[(64, 0)][0] + 18 < input[(64, 0)][0]);
        assert!(output[(127, 0)][0] > output[(110, 0)][0] + 10);
        for x in 1..128 {
            assert!(output[(x, 0)][0] >= output[(x - 1, 0)][0]);
        }
        let dark = RgbaImage::from_pixel(16, 16, image::Rgba([72, 72, 72, 255]));
        assert_eq!(Pipeline::default().process(&dark, &settings), dark);
    }
}
