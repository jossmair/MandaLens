use eframe::egui::{self, Color32, Pos2, Rect, TextureHandle, Vec2};
use windows::{
    core::BOOL,
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR},
    },
};

pub struct Display(RECT);

pub fn displays() -> Vec<Display> {
    let mut result: Vec<Display> = Vec::new();
    unsafe extern "system" fn collect(
        _: HMONITOR,
        _: HDC,
        bounds: *mut RECT,
        state: LPARAM,
    ) -> BOOL {
        // Windows calls us synchronously with a live RECT and the original Vec pointer.
        unsafe {
            if let (Some(bounds), Some(result)) =
                (bounds.as_ref(), (state.0 as *mut Vec<Display>).as_mut())
            {
                result.push(Display(*bounds));
            }
        }
        BOOL(1)
    }
    // The Vec lives for the entire enumeration and is accessed only by the callback.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM((&mut result as *mut Vec<Display>) as isize),
        );
    }
    result.sort_by_key(|d| (d.0.left != 0 || d.0.top != 0, d.0.left, d.0.top));
    result
}

impl Display {
    pub fn label(&self, index: usize) -> String {
        format!(
            "Écran {} · {} × {}",
            index + 1,
            self.0.right - self.0.left,
            self.0.bottom - self.0.top
        )
    }

    pub fn viewport(&self, scale: f32) -> egui::ViewportBuilder {
        let x = (self.0.left + self.0.right) as f32 * 0.5 / scale;
        let y = (self.0.top + self.0.bottom) as f32 * 0.5 / scale;
        egui::ViewportBuilder::default()
            .with_title("MandaLens · Projection")
            .with_position([x - 160.0, y - 90.0])
            .with_inner_size([320.0, 180.0])
            .with_decorations(false)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Curtain {
    #[default]
    Image,
    Noir,
    Blanc,
}

pub const UV: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

pub const CENTER: Pos2 = Pos2::new(0.5, 0.5);

pub struct Framing<'a> {
    pub texture: Rect,
    pub visible: Rect,
    pub pan: Option<(&'a mut Pos2, f32)>,
}

pub fn zoomed(zoom: f32, center: Pos2) -> Rect {
    let side = 1.0 / zoom.clamp(1.0, 8.0);
    let half = side * 0.5;
    let center = Pos2::new(
        center.x.clamp(half, 1.0 - half),
        center.y.clamp(half, 1.0 - half),
    );
    Rect::from_center_size(center, Vec2::splat(side))
}

pub fn sub_rect(parent: Rect, child: Rect) -> Rect {
    let point = |p: Pos2| parent.min + p.to_vec2() * parent.size();
    Rect::from_min_max(point(child.min), point(child.max))
}

pub fn source_rect(visible: Rect, crop: Rect) -> Rect {
    let size = visible.size() / crop.size();
    Rect::from_min_size(visible.min - crop.min.to_vec2() * size, size)
}

pub fn pan_image(
    ui: &egui::Ui,
    area: Rect,
    target: Rect,
    id: &'static str,
    zoom: f32,
    center: &mut Pos2,
) {
    if !area.is_positive() || !target.is_positive() {
        return;
    }
    let response = ui.interact(area, ui.id().with(id), egui::Sense::drag());
    if response.dragged_by(egui::PointerButton::Primary) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        let window = zoomed(zoom, *center);
        *center = zoomed(
            zoom,
            window.center() - response.drag_delta() / target.size() * window.size(),
        )
        .center();
    } else if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
}

pub fn draw(
    ctx: &egui::Context,
    image: Option<&TextureHandle>,
    framing: Framing<'_>,
    annotation: &crate::annotations::Annotations,
    curtain: Curtain,
    zoom: f32,
    mut curtain_position: Option<&mut f32>,
) {
    let fill = if curtain == Curtain::Blanc {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(fill))
        .show(ctx, |ui| {
            if curtain == Curtain::Image {
                if let Some(image) = image {
                    let avail = ui.max_rect();
                    let fitted = fit(avail, image.size_vec2() * framing.texture.size());
                    let rect = Rect::from_center_size(fitted.center(), fitted.size() * zoom);
                    let visible = if let Some((center, magnification)) = framing.pan {
                        pan_image(
                            ui,
                            rect.intersect(avail),
                            rect,
                            "zoom-plein-ecran",
                            magnification,
                            center,
                        );
                        zoomed(magnification, *center)
                    } else {
                        framing.visible
                    };
                    let painter = ui.painter().with_clip_rect(avail.intersect(rect));
                    painter.image(
                        image.id(),
                        rect,
                        sub_rect(framing.texture, visible),
                        Color32::WHITE,
                    );
                    annotation.paint(&painter, source_rect(rect, visible));
                    if let Some(position) = &mut curtain_position {
                        reveal(ui, rect, position);
                    }
                }
            }
        });
}

pub fn fit(rect: Rect, size: Vec2) -> Rect {
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    Rect::from_center_size(rect.center(), size * scale)
}

pub fn reveal(ui: &egui::Ui, image: Rect, fraction: &mut f32) {
    let visible = image.intersect(ui.max_rect());
    let edge = image.top() + image.height() * *fraction;
    let handle_y = edge.clamp(
        visible.top() + 9.0,
        visible.bottom().max(visible.top() + 9.0),
    );
    let handle = Rect::from_center_size(
        Pos2::new(visible.center().x, handle_y),
        egui::vec2(96.0, 20.0),
    );
    let response = ui
        .interact(
            handle,
            ui.id().with("correction-reveal"),
            egui::Sense::drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeVertical)
        .on_hover_text("Glissez pour dévoiler la correction");
    if let Some(pointer) = response
        .interact_pointer_pos()
        .filter(|_| response.dragged())
    {
        *fraction = ((pointer.y - image.top()) / image.height()).clamp(0.0, 1.0);
    }
    let painter = ui.painter().with_clip_rect(visible);
    let cutoff = image.top() + image.height() * *fraction;
    if *fraction < 1.0 {
        let hidden = Rect::from_min_max(Pos2::new(image.left(), cutoff), image.max);
        painter.rect_filled(hidden, 0, Color32::from_rgb(6, 12, 22));
    }
    let grip = Rect::from_center_size(handle.center(), egui::vec2(44.0, 5.0));
    painter.rect_filled(grip, 3, Color32::from_rgb(66, 207, 246));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CursorIcon, Event, Modifiers, PointerButton, RawInput};

    #[test]
    fn zoom_pan_uses_hand_cursors_and_clamps_at_image_edges() {
        let ctx = egui::Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(240.0));
        let image = Rect::from_min_size(Pos2::new(30.0, 30.0), Vec2::new(160.0, 100.0));
        let mut center = CENTER;
        let mut pass = |events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    ..RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        pan_image(ui, image, image, "test-pan", 2.0, &mut center);
                    });
                },
            )
            .platform_output
            .cursor_icon
        };
        let grip = image.center();
        let _ = pass(Vec::new());
        assert_eq!(pass(vec![Event::PointerMoved(grip)]), CursorIcon::Grab);
        assert_eq!(
            pass(vec![Event::PointerButton {
                pos: grip,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }]),
            CursorIcon::Grabbing
        );
        let end = grip + Vec2::new(800.0, -300.0);
        assert_eq!(pass(vec![Event::PointerMoved(end)]), CursorIcon::Grabbing);
        assert_eq!(center, Pos2::new(0.25, 0.75));
        assert_eq!(zoomed(2.0, center).min, Pos2::new(0.0, 0.5));
        assert_eq!(zoomed(1.0, center), UV);
    }
}
