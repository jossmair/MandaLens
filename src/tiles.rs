use image::{imageops, GenericImage, RgbaImage};

/// Run an image model with real neighbours around each tile, then keep only its centre.
pub fn process(
    source: &RgbaImage,
    scale: u32,
    step: u32,
    halo: u32,
    mut infer: impl FnMut(&RgbaImage) -> Result<RgbaImage, String>,
) -> Result<RgbaImage, String> {
    let (width, height) = source.dimensions();
    let mut output = RgbaImage::new(width * scale, height * scale);
    for y in (0..height).step_by(step as usize) {
        for x in (0..width).step_by(step as usize) {
            let right = (x + step).min(width);
            let bottom = (y + step).min(height);
            let left = x.saturating_sub(halo);
            let top = y.saturating_sub(halo);
            let tile_width = (right + halo).min(width) - left;
            let tile_height = (bottom + halo).min(height) - top;
            let tile = imageops::crop_imm(source, left, top, tile_width, tile_height).to_image();
            let restored = infer(&tile)?;
            if restored.dimensions() != (tile_width * scale, tile_height * scale) {
                return Err("Le modèle a renvoyé une tuile de taille inattendue".into());
            }
            let core = imageops::crop_imm(
                &restored,
                (x - left) * scale,
                (y - top) * scale,
                (right - x) * scale,
                (bottom - y) * scale,
            );
            output
                .copy_from(&*core, x * scale, y * scale)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_edge_tiles_and_keeps_the_correct_neighbours() {
        let input = RgbaImage::from_fn(37, 23, |x, y| image::Rgba([x as u8, y as u8, 6, 255]));
        let output = process(&input, 2, 9, 3, |tile| {
            Ok(imageops::resize(
                tile,
                tile.width() * 2,
                tile.height() * 2,
                imageops::FilterType::Nearest,
            ))
        })
        .unwrap();
        let reference = imageops::resize(&input, 74, 46, imageops::FilterType::Nearest);
        assert_eq!(output, reference);
    }
}
