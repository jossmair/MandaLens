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

fn mark() -> &'static Option<RgbaImage> {
    static IMAGE: OnceLock<Option<RgbaImage>> = OnceLock::new();
    IMAGE.get_or_init(|| {
        image::load_from_memory(include_bytes!("../assets/mandalens-marque-sombre.png"))
            .ok()
            .map(|mark| mark.thumbnail(96, 96).into_rgba8())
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
    static ATLAS: OnceLock<Option<RgbaImage>> = OnceLock::new();
    static USB_ATLAS: OnceLock<Option<RgbaImage>> = OnceLock::new();
    static FROZEN_ATLAS: OnceLock<Option<RgbaImage>> = OnceLock::new();
    static CLASS_ATLAS: OnceLock<Option<RgbaImage>> = OnceLock::new();
    static HEADER_ATLAS: OnceLock<Option<RgbaImage>> = OnceLock::new();
    let id = egui::Id::new(("mandalens-titane", icon));
    if let Some(handle) = ui.ctx().data(|data| data.get_temp::<TextureHandle>(id)) {
        return Some(handle);
    }
    let index = icon as u32;
    let cell = match icon {
        Icon::AnglePlus
        | Icon::AngleMinus
        | Icon::AngleReset
        | Icon::UsbDeveloper
        | Icon::UsbCable
        | Icon::UsbAuthorize => {
            let atlas = USB_ATLAS
                .get_or_init(|| {
                    image::load_from_memory(include_bytes!("../assets/mandalens-commandes-usb.png"))
                        .ok()
                        .map(image::DynamicImage::into_rgba8)
                })
                .as_ref()?;
            let index = index - Icon::AnglePlus as u32;
            imageops::crop_imm(atlas, (index % 3) * 80, (index / 3) * 80, 80, 80).to_image()
        }
        Icon::Stop | Icon::Phone => {
            let bytes: &[u8] = if matches!(icon, Icon::Stop) {
                include_bytes!("../assets/mandalens-arret-power.png")
            } else {
                include_bytes!("../assets/mandalens-telephone-bleu.png")
            };
            image::load_from_memory(bytes).ok()?.into_rgba8()
        }
        Icon::Gear => settings_icon(),
        Icon::FocusMask => focus_mask_icon(),
        Icon::Handwriting => handwriting_icon(),
        Icon::FrozenPolish
        | Icon::FrozenPaper
        | Icon::FrozenShadows
        | Icon::FrozenContrast
        | Icon::FrozenDeblur
        | Icon::FrozenDenoise
        | Icon::FrozenStraighten
        | Icon::FrozenFlatten
        | Icon::FrozenAngle
        | Icon::FrozenUpscale
        | Icon::FrozenGrayscale
        | Icon::FrozenReset => {
            let atlas = FROZEN_ATLAS
                .get_or_init(|| {
                    image::load_from_memory(include_bytes!(
                        "../assets/mandalens-outils-figes-v2.png"
                    ))
                    .ok()
                    .map(image::DynamicImage::into_rgba8)
                })
                .as_ref()?;
            let cell = index - Icon::FrozenPolish as u32;
            imageops::crop_imm(atlas, cell % 4 * 80, cell / 4 * 80, 80, 80).to_image()
        }
        Icon::Loupe | Icon::Reveal => {
            let atlas = CLASS_ATLAS
                .get_or_init(|| {
                    image::load_from_memory(include_bytes!("../assets/mandalens-outils-classe.png"))
                        .ok()
                        .map(image::DynamicImage::into_rgba8)
                })
                .as_ref()?;
            let x = (index - Icon::Loupe as u32) * 80;
            imageops::crop_imm(atlas, x, 0, 80, 80).to_image()
        }
        Icon::Ai | Icon::Fullscreen | Icon::ImageSettings => {
            let atlas = HEADER_ATLAS
                .get_or_init(|| {
                    image::load_from_memory(include_bytes!(
                        "../assets/mandalens-barre-bleu-acier.png"
                    ))
                    .ok()
                    .map(image::DynamicImage::into_rgba8)
                })
                .as_ref()?;
            let x = match icon {
                Icon::Ai => 0,
                Icon::Fullscreen => 80,
                _ => 160,
            };
            imageops::crop_imm(atlas, x, 0, 80, 80).to_image()
        }
        _ => {
            let atlas = ATLAS
                .get_or_init(|| {
                    image::load_from_memory(include_bytes!("../assets/mandalens-titane.png"))
                        .ok()
                        .map(image::DynamicImage::into_rgba8)
                })
                .as_ref()?;
            imageops::crop_imm(atlas, (index % 5) * 80, (index / 5) * 80, 80, 80).to_image()
        }
    };
    let handle = load_texture(ui, format!("Icône MandaLens {index}"), &cell);
    ui.ctx()
        .data_mut(|data| data.insert_temp(id, handle.clone()));
    Some(handle)
}

fn icon_image(texture: &TextureHandle, size: f32) -> egui::Image<'_> {
    egui::Image::new(texture)
        .fit_to_exact_size(egui::vec2(size, size))
        .corner_radius(5)
}

fn focus_mask_icon() -> RgbaImage {
    let icon = RgbaImage::from_fn(160, 160, |x, y| {
        let rounded = |half_width: f32, half_height: f32, radius: f32| {
            let x = (x as f32 * 0.5 - 39.75).abs() - half_width + radius;
            let y = (y as f32 * 0.5 - 39.75).abs() - half_height + radius;
            x.max(0.0).hypot(y.max(0.0)) <= radius
        };
        let blue = (y / 5) as u8;
        let pixel = if !rounded(36.0, 28.0, 8.0) {
            [0, 0, 0, 0]
        } else if !rounded(33.0, 25.0, 6.0) {
            [28, 107, 168 - blue, 255]
        } else if rounded(17.5, 13.0, 2.0) {
            [9, 87 + blue, 143 + blue, 255]
        } else if rounded(21.0, 16.5, 5.0) {
            [25, 220 - blue / 2, 252, 255]
        } else if x.abs_diff(80) + y.abs_diff(80) < 62 {
            [13, 42, 72, 255]
        } else {
            [8, 27, 49, 255]
        };
        image::Rgba(pixel)
    });
    imageops::resize(&icon, 80, 80, imageops::FilterType::Triangle)
}

fn handwriting_icon() -> RgbaImage {
    let line = [
        (15.0, 51.0),
        (23.0, 47.0),
        (35.0, 24.0),
        (39.0, 29.0),
        (27.0, 49.0),
        (36.0, 51.0),
        (47.0, 38.0),
        (48.0, 48.0),
        (54.0, 49.0),
        (62.0, 40.0),
        (65.0, 45.0),
    ];
    let icon = RgbaImage::from_fn(160, 160, |x, y| {
        let point = egui::pos2(x as f32 * 0.5, y as f32 * 0.5);
        let edge = egui::vec2((point.x - 40.0).abs() - 29.0, (point.y - 40.0).abs() - 23.0);
        let round = edge.max(egui::Vec2::ZERO).length();
        let stroke = line.windows(2).any(|pair| {
            let start = egui::pos2(pair[0].0, pair[0].1);
            let delta = egui::pos2(pair[1].0, pair[1].1) - start;
            let factor = ((point - start).dot(delta) / delta.length_sq()).clamp(0.0, 1.0);
            point.distance(start + delta * factor) <= 2.5
        });
        image::Rgba(if round > 7.0 {
            [0, 0, 0, 0]
        } else if stroke {
            [78, 222, 255, 255]
        } else if round > 4.0 {
            [63, 133, 175, 255]
        } else if (54.0..=56.0).contains(&point.y) && (14.0..=66.0).contains(&point.x) {
            [20, 72, 109, 255]
        } else {
            [9, 31, 53, 255]
        })
    });
    imageops::resize(&icon, 80, 80, imageops::FilterType::Triangle)
}

fn settings_icon() -> RgbaImage {
    let gear = RgbaImage::from_fn(160, 160, |x, y| {
        let x = x as f32 * 0.5 - 39.75;
        let y = y as f32 * 0.5 - 39.75;
        let radius = x.hypot(y);
        let tooth = std::f32::consts::FRAC_PI_4;
        let angle = (y.atan2(x) + tooth * 0.5).rem_euclid(tooth) - tooth * 0.5;
        let edge = 28.0 + (1.0 - ((angle.abs() - 0.15) / 0.07).clamp(0.0, 1.0)) * 8.0;
        let rgba = if radius > edge {
            [0, 0, 0, 0]
        } else if radius > edge - 2.3 {
            [24, 66, 99, 255]
        } else if radius > edge - 4.7 {
            [247, 253, 255, 255]
        } else if radius > 14.7 {
            let light = ((18.0 - x - y) * 0.65).clamp(0.0, 48.0) as u8;
            [165 + light, 199 + light, 221 + light / 2, 255]
        } else if radius > 12.4 {
            [56, 164, 208, 255]
        } else {
            [11, 31, 49, 255]
        };
        image::Rgba(rgba)
    });
    imageops::resize(&gear, 80, 80, imageops::FilterType::Triangle)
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
    let texture = texture(ui, icon);
    let button = texture.as_ref().map_or_else(
        || egui::Button::new(label),
        |texture| egui::Button::image(icon_image(texture, side - 7.0)),
    );
    let button = button
        .min_size(egui::vec2(side, side - 1.0))
        .corner_radius(12)
        .frame(true);
    let button = if selected {
        button
            .fill(Color32::from_rgb(12, 48, 70))
            .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(55, 120, 155)))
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
            egui::Stroke::new(2.0_f32, ACCENT),
        );
    }
    if response.contains_pointer() && !ui.input(|input| input.pointer.any_down()) {
        response.show_tooltip_ui(|ui| tooltip(ui, icon, label));
    }
    response
}

pub fn named_button<'a>(ui: &mut Ui, icon: Icon, label: &'a str) -> egui::Button<'a> {
    texture(ui, icon)
        .map_or_else(
            || egui::Button::new(label),
            |texture| {
                egui::Button::image_and_text(
                    egui::Image::new((texture.id(), egui::Vec2::splat(26.0))),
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
    response.on_hover_text(label)
}

pub fn gear(ui: &mut Ui) -> egui::Response {
    let gear = texture(ui, Icon::Gear);
    let button = match gear.as_ref() {
        Some(texture) => egui::Button::image(icon_image(texture, 24.0)),
        None => egui::Button::new("Paramètres"),
    };
    let response = ui.add(
        button
            .min_size(egui::vec2(29.0, 29.0))
            .stroke(egui::Stroke::NONE)
            .corner_radius(9),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Paramètres"));
    response.on_hover_text("Paramètres")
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

pub fn settings_tab(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> egui::Response {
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
        ACCENT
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
        ui.painter().circle_filled(indicator, 3.1, ACCENT);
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
        response.on_hover_text("Cliquer à nouveau pour revenir à l’image originale")
    } else {
        response
    }
}

pub fn wordmark(ui: &mut Ui, width: f32) {
    if !ui.visuals().dark_mode {
        if let Some(mark) = asset_texture(
            ui,
            egui::Id::new("marque-accueil-clair"),
            include_bytes!("../assets/mandalens-marque-sombre.png"),
        ) {
            ui.add(icon_image(&mark, (width * 0.45).min(128.0)));
        }
        ui.add_space(4.0);
        let mut title = egui::text::LayoutJob::default();
        for (text, color) in [
            ("Manda", ui.visuals().strong_text_color()),
            ("Lens", ui.visuals().selection.stroke.color),
        ] {
            title.append(
                text,
                0.0,
                egui::TextFormat {
                    font_id: egui::FontId::proportional((width * 0.17).min(42.0)),
                    color,
                    ..Default::default()
                },
            );
        }
        ui.label(title);
        return;
    }
    let id = egui::Id::new("logo-mandalens-original");
    if let Some(logo) = asset_texture(
        ui,
        id,
        include_bytes!("../assets/mandalens-logo-sombre.png"),
    ) {
        let size = logo.size_vec2() * (width / logo.size_vec2().x);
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
        ui.label(egui::RichText::new(title).size(14.0).strong());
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
