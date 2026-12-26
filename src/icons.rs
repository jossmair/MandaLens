use crate::language::{tr, Language};
use eframe::egui::{self, Color32, TextureHandle, Ui};
use image::{imageops, RgbaImage};
use std::sync::OnceLock;

pub const ACCENT: Color32 = Color32::from_rgb(63, 201, 255);

#[derive(Clone, Copy, Hash)]
#[repr(u8)]
pub enum Icon {
    Play,
    Stop,
    Screen,
    Folder,
    Camera,
    Sliders,
    Crop,
    Pause,
    Rotate,
    Compare,
    Pen,
    PhotoOptions,
    Engine = 14,
    Resolution,
    Document,
    Fusion,
    TextWord,
    Live,
    Ai,
    ImageSettings,
    Phone,
    AnglePlus,
    AngleMinus,
    AngleReset,
    UsbDeveloper,
    UsbCable,
    UsbAuthorize,
    Fullscreen,
    Loupe,
    Reveal,
    FrozenPolish,
    FrozenPaper,
    FrozenShadows,
    FrozenContrast,
    FrozenDeblur,
    FrozenDenoise,
    FrozenStraighten,
    FrozenFlatten,
    FrozenAngle,
    FrozenUpscale,
    FrozenGrayscale,
    FrozenReset,
    Gear,
    FocusMask,
    Handwriting,
}

// Keep the original blue lens and metal highlights. Only the neutral
// lettering needs a light ink when displayed on the night background.
fn original_logo(dark: bool) -> Option<RgbaImage> {
    let mut logo = image::load_from_memory(include_bytes!("../assets/mandalens-logo.png"))
        .ok()?
        .into_rgba8();
    let (width, height) = logo.dimensions();
    let mut queue = std::collections::VecDeque::from([(0, 0)]);
    while let Some((x, y)) = queue.pop_front() {
        let pixel = logo.get_pixel_mut(x, y);
        if pixel[3] == 0 || pixel[0].min(pixel[1]).min(pixel[2]) < 226 {
            continue;
        }
        pixel[3] = 0;
        if x > 0 {
            queue.push_back((x - 1, y));
        }
        if y > 0 {
            queue.push_back((x, y - 1));
        }
        if x + 1 < width {
            queue.push_back((x + 1, y));
        }
        if y + 1 < height {
            queue.push_back((x, y + 1));
        }
    }
    for (_, y, pixel) in logo.enumerate_pixels_mut() {
        if y < height * 7 / 10 {
            continue;
        }
        let [r, g, b, _] = pixel.0;
        if r.min(g).min(b) >= 226 {
            pixel[3] = 0;
        } else if dark && b.abs_diff(r) < 40 {
            *pixel = image::Rgba([202 + r / 6, 216 + g / 7, 227 + b / 10, 255]);
        }
    }
    Some(logo)
}

fn mark() -> &'static Option<RgbaImage> {
    static IMAGE: OnceLock<Option<RgbaImage>> = OnceLock::new();
    IMAGE.get_or_init(|| {
        let logo = original_logo(false)?;
        let side = logo.height() * 7 / 10;
        let helmet = imageops::crop_imm(&logo, (logo.width() - side) / 2, 0, side, side);
        Some(imageops::resize(
            &helmet.to_image(),
            96,
            96,
            imageops::FilterType::Lanczos3,
        ))
    })
}

pub fn app_icon() -> egui::IconData {
    mark()
        .as_ref()
        .map_or_else(egui::IconData::default, |icon| egui::IconData {
            rgba: icon.as_raw().clone(),
            width: icon.width(),
            height: icon.height(),
        })
}

pub fn brand_mark(ui: &mut Ui, size: f32) {
    let id = egui::Id::new("mandalens-brand");
    let cached = ui.ctx().data(|data| data.get_temp::<TextureHandle>(id));
    let texture = cached.or_else(|| {
        let icon = mark().as_ref()?;
        let texture = load_texture(ui, "MandaLens", icon);
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, texture.clone()));
        Some(texture)
    });
    if let Some(texture) = texture {
        ui.add(icon_image(&texture, size));
    }
}

fn load_texture(ui: &Ui, name: impl Into<String>, pixels: &RgbaImage) -> TextureHandle {
    ui.ctx().load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(
            [pixels.width() as usize, pixels.height() as usize],
            pixels.as_raw(),
        ),
        egui::TextureOptions::LINEAR,
    )
}

fn texture(ui: &Ui, icon: Icon) -> Option<TextureHandle> {
    static NIGHT: OnceLock<Option<RgbaImage>> = OnceLock::new();
    static DAY: OnceLock<Option<RgbaImage>> = OnceLock::new();
    let dark = ui.visuals().dark_mode;
    let key = egui::Id::new(("atelier-icon", icon, dark));
    if let Some(texture) = ui.ctx().data(|data| data.get_temp::<TextureHandle>(key)) {
        return Some(texture);
    }
    let (cache, bytes): (_, &[u8]) = if dark {
        (&NIGHT, include_bytes!("../assets/atelier-icones-nuit.png"))
    } else {
        (&DAY, include_bytes!("../assets/atelier-icones-clair.png"))
    };
    let atlas = cache
        .get_or_init(|| {
            image::load_from_memory(bytes)
                .ok()
                .map(image::DynamicImage::into_rgba8)
        })
        .as_ref()?;
    let index = icon as u32;
    let pixels = imageops::crop_imm(atlas, (index % 7) * 96, (index / 7) * 96, 96, 96).to_image();
    let handle = load_texture(ui, format!("MandaLens {index}"), &pixels);
    ui.ctx()
        .data_mut(|data| data.insert_temp(key, handle.clone()));
    Some(handle)
}

fn icon_image(texture: &TextureHandle, size: f32) -> egui::Image<'_> {
    egui::Image::new(texture)
        .fit_to_exact_size(egui::vec2(size, size))
        .corner_radius(5)
}

pub fn button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    button_sized(ui, icon, label, enabled, selected, 39.0)
}

pub fn button_sized(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    selected: bool,
    side: f32,
) -> egui::Response {
    let label = tr(label);
    let texture = texture(ui, icon);
    let button = texture.as_ref().map_or_else(
        || egui::Button::new(label),
        |texture| egui::Button::image(icon_image(texture, side - 7.0)),
    );
    let button = button
        .min_size(egui::vec2(side, side - 1.0))
        .corner_radius(12)
        .frame(true);
    let selection = ui.visuals().selection;
    let button = if selected {
        button.fill(selection.bg_fill).stroke(selection.stroke)
    } else {
        button.stroke(egui::Stroke::NONE)
    };
    let response = ui.add_enabled(enabled, button);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if selected {
        let indicator = response.rect.center_bottom() - egui::vec2(0.0, 2.0);
        ui.painter().line_segment(
            [
                indicator - egui::vec2(5.0, 0.0),
                indicator + egui::vec2(5.0, 0.0),
            ],
            egui::Stroke::new(2.0_f32, selection.stroke.color),
        );
    }
    if response.contains_pointer() && !ui.input(|input| input.pointer.any_down()) {
        response.show_tooltip_ui(|ui| tooltip(ui, icon, label));
    }
    response
}

pub fn named_button<'a>(ui: &mut Ui, icon: Icon, label: &'a str) -> egui::Button<'a> {
    let label = tr(label);
    texture(ui, icon)
        .map_or_else(
            || egui::Button::new(label),
            |texture| {
                egui::Button::image_and_text(
                    egui::Image::new((texture.id(), egui::Vec2::splat(22.0))),
                    label,
                )
            },
        )
        .corner_radius(9)
}

pub fn chevron(ui: &mut Ui, angle: f32, label: &str) -> egui::Response {
    let id = egui::Id::new("texture-chevron-barre");
    let texture = asset_texture(ui, id, include_bytes!("../assets/mandalens-chevron.png"));
    let button = if let Some(texture) = texture.as_ref() {
        let graphic = egui::Image::new(texture)
            .fit_to_exact_size(egui::vec2(17.0, 11.7))
            .rotate(angle, egui::vec2(0.5, 0.5));
        egui::Button::image(graphic)
    } else {
        let symbol = if angle.abs() < 0.1 {
            "⌃"
        } else if angle.abs() > 3.0 {
            "⌄"
        } else if angle > 0.0 {
            "›"
        } else {
            "‹"
        };
        egui::Button::new(symbol)
    };
    let response = ui.add(
        button
            .small()
            .min_size(egui::vec2(29.0, 24.0))
            .stroke(egui::Stroke::NONE)
            .corner_radius(9),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response.on_hover_text(tr(label))
}

pub fn gear(ui: &mut Ui) -> egui::Response {
    let gear = texture(ui, Icon::Gear);
    let button = match gear.as_ref() {
        Some(texture) => egui::Button::image(icon_image(texture, 24.0)),
        None => egui::Button::new(tr("Paramètres")),
    };
    let response = ui.add(
        button
            .min_size(egui::vec2(29.0, 29.0))
            .stroke(egui::Stroke::NONE)
            .corner_radius(9),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("Paramètres"))
    });
    response.on_hover_text(tr("Paramètres"))
}

fn asset_texture(ui: &Ui, id: egui::Id, bytes: &[u8]) -> Option<TextureHandle> {
    let cached = ui.ctx().data(|data| data.get_temp::<TextureHandle>(id));
    cached.or_else(|| {
        let pixels = image::load_from_memory(bytes).ok()?.into_rgba8();
        let handle = load_texture(ui, "Illustration MandaLens", &pixels);
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, handle.clone()));
        Some(handle)
    })
}

pub fn emblem(ui: &mut Ui, icon: Icon) {
    emblem_sized(ui, icon, 38.0);
}

pub fn emblem_sized(ui: &mut Ui, icon: Icon, size: f32) {
    if let Some(texture) = texture(ui, icon) {
        ui.add(icon_image(&texture, size));
    }
}

pub fn language_button(
    ui: &mut Ui,
    language: Language,
    label: &str,
    selected: bool,
) -> egui::Response {
    let flag = asset_texture(
        ui,
        egui::Id::new(("interface-flag", language.name())),
        language.flag(),
    );
    let button = flag.as_ref().map_or_else(
        || egui::Button::new(label),
        |flag| {
            egui::Button::image_and_text(
                egui::Image::new((flag.id(), egui::vec2(30.0, 20.0))).corner_radius(3),
                label,
            )
        },
    );
    ui.add(
        button
            .selected(selected)
            .min_size(egui::vec2(0.0, 36.0))
            .corner_radius(9),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn settings_entry(
    ui: &mut Ui,
    icon: Icon,
    title: &str,
    selected: bool,
    compact: bool,
) -> egui::Response {
    let width = ui.available_width();
    let accent = ui.visuals().selection.stroke.color;
    let color = if selected {
        accent
    } else {
        ui.visuals().text_color()
    };
    let label = (!compact).then(|| {
        ui.painter().layout(
            title.into(),
            egui::FontId::proportional(15.0),
            color,
            (width - 54.0).max(64.0),
        )
    });
    let height = label
        .as_ref()
        .map_or(40.0, |text| (text.size().y + 14.0).max(40.0));
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, title)
    });
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 10, ui.visuals().selection.bg_fill);
        painter.rect_filled(
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 2.0, rect.center().y),
                egui::vec2(3.0, 19.0),
            ),
            2,
            accent,
        );
    } else if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, 10, ui.visuals().widgets.hovered.bg_fill);
    }
    let center = if compact {
        rect.center()
    } else {
        egui::pos2(rect.left() + 23.0, rect.center().y)
    };
    if let Some(handle) = texture(ui, icon) {
        icon_image(&handle, 24.0).paint_at(
            ui,
            egui::Rect::from_center_size(center, egui::Vec2::splat(24.0)),
        );
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(label) = label {
        painter.galley(
            egui::pos2(rect.left() + 44.0, center.y - label.size().y * 0.5),
            label,
            color,
        );
        response
    } else {
        response.on_hover_text(title)
    }
}

pub fn settings_tab(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> egui::Response {
    let label = tr(label);
    let texture = texture(ui, icon);
    let button = if let Some(texture) = texture.as_ref() {
        egui::Button::image_and_text(icon_image(texture, 20.0), label)
    } else {
        egui::Button::new(label)
    };
    ui.add(button.selected(selected).corner_radius(9))
}

pub fn mode_card(
    ui: &mut Ui,
    icon: Icon,
    title: &str,
    caption: &str,
    selected: bool,
) -> egui::Response {
    let title = tr(title);
    let caption = tr(caption);
    let width = ui.available_width();
    let narrow = width < 235.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, if narrow { 86.0 } else { 76.0 }),
        egui::Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, selected, title)
    });
    let visuals = ui.visuals();
    let widgets = visuals.widgets.style(&response);
    let fill = if selected {
        visuals.selection.bg_fill
    } else if response.hovered() {
        widgets.weak_bg_fill
    } else {
        visuals.faint_bg_color
    };
    let stroke = if selected {
        visuals.selection.stroke.color
    } else {
        widgets.bg_stroke.color
    };
    ui.painter().rect(
        rect,
        14,
        fill,
        egui::Stroke::new(1.0_f32, stroke),
        egui::StrokeKind::Inside,
    );
    let edge = egui::vec2(12., 10.);
    let icon_size = if narrow { 32. } else { 46. };
    if let Some(tex) = texture(ui, icon) {
        icon_image(&tex, icon_size).paint_at(
            ui,
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + edge.x + icon_size / 2., rect.center().y),
                egui::Vec2::splat(icon_size),
            ),
        );
    }
    let indicator = egui::pos2(rect.right() - 18., rect.center().y);
    ui.painter()
        .circle_stroke(indicator, 6.5, egui::Stroke::new(1.2_f32, stroke));
    if selected {
        ui.painter().circle_filled(indicator, 3.1, stroke);
    }
    let text_left = rect.left() + icon_size + edge.x + 10.;
    let text_width = (indicator.x - text_left - 13.).max(36.);
    let caption = ui.painter().layout(
        caption.to_owned(),
        egui::FontId::proportional(13.),
        visuals.weak_text_color(),
        text_width,
    );
    let text_height = 20. + caption.size().y + 2.;
    let top = rect.center().y - text_height / 2.;
    ui.painter().text(
        egui::pos2(text_left, top),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(17.),
        visuals.strong_text_color(),
    );
    ui.painter().galley(
        egui::pos2(text_left, top + 22.),
        caption,
        visuals.weak_text_color(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if selected {
        response.on_hover_text(tr("Cliquer à nouveau pour revenir à l’image originale"))
    } else {
        response
    }
}

fn welcome_pixels(dark: bool, width: u32) -> Option<RgbaImage> {
    static SOURCE: [OnceLock<Option<RgbaImage>>; 2] = [OnceLock::new(), OnceLock::new()];
    let source = SOURCE[dark as usize]
        .get_or_init(|| {
            let mut pixels = original_logo(dark)?;
            // The original has a white matte. Transparent pixels must contribute
            // no colour to the reconstruction filter.
            for p in pixels.pixels_mut() {
                if p[3] == 0 {
                    p.0 = [0; 4];
                }
            }
            Some(pixels)
        })
        .as_ref()?;
    let height = ((width * source.height() + source.width() / 2) / source.width()).max(1);
    let mut pixels = imageops::resize(source, width, height, imageops::FilterType::Lanczos3);
    for p in pixels.pixels_mut() {
        let alpha = u32::from(p[3]);
        if alpha == 0 {
            p.0 = [0; 4];
        } else if alpha < 255 {
            for c in &mut p.0[..3] {
                *c = ((u32::from(*c) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    Some(pixels)
}

pub fn wordmark(ui: &mut Ui, width: f32) {
    let dark = ui.visuals().dark_mode;
    let scale = ui.ctx().pixels_per_point();
    let physical = (width * scale).round().max(1.0) as u32;
    let key = egui::Id::new(("original-blue", dark));
    let cached = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(key))
        .filter(|t| t.size()[0] == physical as usize);
    let logo = cached.or_else(|| {
        let pixels = welcome_pixels(dark, physical)?;
        let texture = load_texture(ui, "MandaLens", &pixels);
        ui.ctx()
            .data_mut(|data| data.insert_temp(key, texture.clone()));
        Some(texture)
    });
    if let Some(logo) = logo {
        let size = logo.size_vec2() / scale;
        ui.add(
            egui::Image::new(&logo)
                .fit_to_exact_size(size)
                .corner_radius(14),
        );
    }
}

fn tooltip(ui: &mut Ui, icon: Icon, label: &str) {
    let (title, hotkey) = label
        .rsplit_once(" · ")
        .filter(|(_, key)| {
            key.starts_with('F') && key[1..].bytes().all(|byte| byte.is_ascii_digit())
        })
        .map_or((label, None), |(title, key)| (title, Some(key)));
    ui.horizontal(|ui| {
        emblem(ui, icon);
        ui.label(egui::RichText::new(tr(title)).size(14.0).strong());
        if let Some(key) = hotkey {
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .corner_radius(5)
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    ui.visuals().widgets.noninteractive.bg_stroke.color,
                ))
                .inner_margin(egui::Margin::symmetric(5, 2))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(key).monospace().small());
                });
        }
    });
}

#[cfg(test)]
mod branding_tests {
    #[test]
    fn welcome_logo_has_antialiased_edges_at_display_scale() {
        for (dark, width) in [(true, 435), (false, 290)] {
            let pixels = super::welcome_pixels(dark, width).unwrap();
            assert_eq!(pixels.width(), width);
            assert!(
                pixels
                    .pixels()
                    .filter(|p| (20..235).contains(&p[3]))
                    .count()
                    > 300
            );
            assert_eq!(pixels.get_pixel(0, 0).0, [0; 4]);
            if let Ok(folder) = std::env::var("ML_LOGO_PREVIEW") {
                pixels.save(format!("{folder}/logo-{width}.png")).unwrap();
            }
        }
    }
    #[test]
    fn dark_brand_assets_have_transparent_surroundings() {
        for bytes in [
            include_bytes!("../assets/mandalens-logo-sombre.png").as_slice(),
            include_bytes!("../assets/mandalens-marque-sombre.png").as_slice(),
        ] {
            let image = image::load_from_memory(bytes).unwrap().into_rgba8();
            let (w, h) = image.dimensions();
            for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                assert!(image[(x, y)][3] <= 1);
            }
            assert!(image.pixels().any(|p| p[3] == 255));
            assert!(image.pixels().filter(|p| p[3] == 0).count() > (w * h / 5) as usize);
        }
    }
}
