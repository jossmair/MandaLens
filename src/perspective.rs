use image::{imageops, Rgba, RgbaImage};
use rayon::prelude::*;

pub type Corners = [[f32; 2]; 4];
pub const FRAME: Corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

pub fn valid(points: Corners) -> bool {
    points.iter().flatten().all(|v| (0.0..=1.0).contains(v))
        && (0..4).all(|i| {
            let [ax, ay] = points[i];
            let [bx, by] = points[(i + 1) % 4];
            let [cx, cy] = points[(i + 2) % 4];
            (bx - ax) * (cy - by) - (by - ay) * (cx - bx) > 0.015
        })
}

pub fn detect(image: &RgbaImage) -> Option<Corners> {
    let small = imageops::thumbnail(image, 160, 120);
    let (w, h) = small.dimensions();
    if w < 24 || h < 24 {
        return None;
    }
    let luminance = |x, y| crate::pipeline::luma(&small[(x, y)].0);
    let mut edges = [
        luminance(0, 0),
        luminance(w - 1, 0),
        luminance(w - 1, h - 1),
        luminance(0, h - 1),
    ];
    edges.sort_unstable();
    let edge = (u16::from(edges[1]) + u16::from(edges[2])) / 2;
    let interior = u16::from(luminance(w / 2, h / 2));
    if interior < edge + 30 {
        return None;
    }
    let threshold = ((interior + edge) / 2) as u8;
    let mut extrema = [f32::INFINITY; 4];
    let mut corners = FRAME;
    let mut found = 0;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            if [(x, y), (x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                .iter()
                .any(|&(x, y)| luminance(x, y) < threshold)
            {
                continue;
            }
            let (u, v) = (x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32);
            for (i, score) in [u + v, v - u, -u - v, u - v].into_iter().enumerate() {
                if score < extrema[i] {
                    extrema[i] = score;
                    corners[i] = [u, v];
                }
            }
            found += 1;
        }
    }
    if found < w * h / 14 || found > 9 * w * h / 10 || !valid(corners) {
        return None;
    }
    let [a, b, c, d] = corners;
    let area = ((b[0] - d[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - d[1])).abs() * 0.5;
    (area > 0.14).then_some(corners)
}

pub fn rectify(source: &RgbaImage, corners: Corners) -> Option<RgbaImage> {
    if source.width() < 2 || source.height() < 2 || !valid(corners) {
        return None;
    }
    if corners == FRAME {
        return Some(source.clone());
    }
    let [a, b, c, d] = corners;
    let (dx1, dx2, dx3) = (b[0] - c[0], d[0] - c[0], a[0] - b[0] + c[0] - d[0]);
    let (dy1, dy2, dy3) = (b[1] - c[1], d[1] - c[1], a[1] - b[1] + c[1] - d[1]);
    let determinant = dx1 * dy2 - dx2 * dy1;
    if determinant.abs() < 0.00001 {
        return None;
    }
    let g = (dx3 * dy2 - dx2 * dy3) / determinant;
    let h = (dx1 * dy3 - dx3 * dy1) / determinant;
    let distance = |p: [f32; 2], q: [f32; 2]| {
        ((p[0] - q[0]) * source.width() as f32).hypot((p[1] - q[1]) * source.height() as f32)
    };
    let width = distance(a, b)
        .max(distance(d, c))
        .round()
        .clamp(2.0, source.width() as f32) as u32;
    let height = distance(a, d)
        .max(distance(b, c))
        .round()
        .clamp(2.0, source.height() as f32) as u32;
    let mut result = RgbaImage::new(width, height);
    result
        .par_chunks_exact_mut(4)
        .enumerate()
        .for_each(|(i, pixel)| {
            let u = (i % width as usize) as f32 / (width - 1) as f32;
            let v = (i / width as usize) as f32 / (height - 1) as f32;
            let div = g * u + h * v + 1.0;
            let project = |channel: usize| {
                (a[channel]
                    + (b[channel] * (1.0 + g) - a[channel]) * u
                    + (d[channel] * (1.0 + h) - a[channel]) * v)
                    / div
            };
            let x = project(0).clamp(0.0, 1.0) * (source.width() - 1) as f32;
            let y = project(1).clamp(0.0, 1.0) * (source.height() - 1) as f32;
            let (x0, y0) = (x as u32, y as u32);
            let (x1, y1) = (
                (x0 + 1).min(source.width() - 1),
                (y0 + 1).min(source.height() - 1),
            );
            let p: Rgba<u8> = Rgba(std::array::from_fn(|channel| {
                let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
                let a = mix(
                    f32::from(source[(x0, y0)][channel]),
                    f32::from(source[(x1, y0)][channel]),
                    x.fract(),
                );
                let b = mix(
                    f32::from(source[(x0, y1)][channel]),
                    f32::from(source[(x1, y1)][channel]),
                    x.fract(),
                );
                mix(a, b, y.fract()).round() as u8
            }));
            pixel.copy_from_slice(&p.0);
        });
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_and_rectifies_bright_trapezoid() {
        let src = RgbaImage::from_fn(160, 100, |x, y| {
            let white = (15..85).contains(&y) && x > 12 + y / 5 && x < 149 - y / 5;
            let value = if white { 232 } else { 49 };
            Rgba([value, value, value, 255])
        });
        let corners = detect(&src).unwrap();
        let result = rectify(&src, corners).unwrap();
        assert!(result.width() < src.width());
        assert!(result.height() < src.height());
        assert_eq!(result[(result.width() / 2, result.height() / 2)][0], 232);
    }

    #[test]
    fn rejects_crossed_corners_and_flat_backgrounds() {
        let [a, b, c, d] = FRAME;
        assert!(!valid([a, c, b, d]));
        assert!(detect(&RgbaImage::from_pixel(64, 64, Rgba([77, 77, 77, 255]))).is_none());
    }
}
