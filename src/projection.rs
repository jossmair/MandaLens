use crate::language::tr;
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
    pub navigation: Option<Navigation<'a>>,
    pub mask: Option<MaskOverlay<'a>>,
}

pub enum MaskOverlay<'a> {
    Edit(&'a mut FocusMask),
    Show(Rect),
}

#[derive(Default)]
pub struct FocusMask {
    pub active: bool,
    pub area: Option<Rect>,
    start: Option<Pos2>,
}

impl FocusMask {
    pub fn selecting(&self) -> bool {
        self.active && self.area.is_none()
    }

    pub fn edit(&mut self, ui: &egui::Ui, image: Rect, visible: Rect) {
        if !self.active || !image.is_positive() {
            return;
        }
        let clip = image.intersect(ui.clip_rect());
        if !clip.is_positive() {
            return;
        }
        let painter = ui.painter().with_clip_rect(clip);
        let primary = egui::PointerButton::Primary;
        let source = |p: Pos2| visible.min + (p - image.min) / image.size() * visible.size();
        if let Some(mut area) = self.area {
            let opening = sub_rect(source_rect(image, visible), area);
            for (index, (point, horizontal)) in mask_handles(opening).into_iter().enumerate() {
                let reach = if horizontal {
                    egui::vec2(15.0, 28.0)
                } else {
                    egui::vec2(28.0, 15.0)
                };
                let grip =
                    Rect::from_center_size(point, reach.min(opening.size() * 0.6)).intersect(clip);
                if !grip.is_positive() {
                    continue;
                }
                let cursor = if horizontal {
                    egui::CursorIcon::ResizeHorizontal
                } else {
                    egui::CursorIcon::ResizeVertical
                };
                let response = ui
                    .interact(
                        grip,
                        ui.id().with(("masque-bord", index)),
                        egui::Sense::drag(),
                    )
                    .on_hover_and_drag_cursor(cursor)
                    .on_hover_text(tr("Glisser pour redimensionner"));
                if let Some(pointer) = response
                    .interact_pointer_pos()
                    .filter(|_| response.dragged_by(primary) || response.drag_stopped_by(primary))
                {
                    let point = source(pointer);
                    let minimum = visible.size() * 8.0 / image.size();
                    match index {
                        0 => area.min.x = point.x.clamp(0.0, (area.max.x - minimum.x).max(0.0)),
                        1 => area.max.x = point.x.clamp((area.min.x + minimum.x).min(1.0), 1.0),
                        2 => area.min.y = point.y.clamp(0.0, (area.max.y - minimum.y).max(0.0)),
                        _ => area.max.y = point.y.clamp((area.min.y + minimum.y).min(1.0), 1.0),
                    }
                }
            }
            self.area = Some(area);
            paint_mask(&painter, image, visible, area);
            for (point, horizontal) in mask_handles(sub_rect(source_rect(image, visible), area)) {
                let size = if horizontal {
                    egui::vec2(6.0, 19.0)
                } else {
                    egui::vec2(19.0, 6.0)
                };
                painter.rect(
                    Rect::from_center_size(point, size),
                    3,
                    Color32::from_rgb(0, 123, 176),
                    egui::Stroke::new(1.0_f32, Color32::WHITE),
                    egui::StrokeKind::Outside,
                );
            }
        } else {
            let response = ui
                .interact(clip, ui.id().with("masque-selection"), egui::Sense::drag())
                .on_hover_and_drag_cursor(egui::CursorIcon::Crosshair);
            if response.drag_started_by(primary) {
                self.start = ui
                    .input(|input| input.pointer.press_origin())
                    .map(|p| clip.clamp(p));
            }
            if let (Some(start), Some(end)) = (self.start, response.interact_pointer_pos()) {
                let opening = Rect::from_two_pos(start, clip.clamp(end));
                let area =
                    Rect::from_two_pos(source(opening.min), source(opening.max)).intersect(UV);
                if opening.width().min(opening.height()) >= 8.0 {
                    paint_mask(&painter, image, visible, area);
                    if response.drag_stopped_by(primary) {
                        self.area = Some(area);
                    }
                }
            }
            if response.drag_stopped_by(primary) {
                self.start = None;
            }
        }
    }
}

fn mask_handles(opening: Rect) -> [(Pos2, bool); 4] {
    [
        (opening.left_center(), true),
        (opening.right_center(), true),
        (opening.center_top(), false),
        (opening.center_bottom(), false),
    ]
}

pub fn paint_mask(painter: &egui::Painter, image: Rect, visible: Rect, area: Rect) {
    let opening = sub_rect(source_rect(image, visible), area).intersect(image);
    if !opening.is_positive() {
        painter.rect_filled(image, 0, Color32::WHITE);
        return;
    }
    for blank in [
        Rect::from_min_max(image.min, Pos2::new(image.right(), opening.top())),
        Rect::from_min_max(Pos2::new(image.left(), opening.bottom()), image.max),
        Rect::from_min_max(
            Pos2::new(image.left(), opening.top()),
            opening.left_bottom(),
        ),
        Rect::from_min_max(
            opening.right_top(),
            Pos2::new(image.right(), opening.bottom()),
        ),
    ] {
        if blank.is_positive() {
            painter.rect_filled(blank, 0, Color32::WHITE);
        }
    }
}

pub struct Navigation<'a> {
    pub zoom: &'a mut f32,
    pub center: &'a mut Pos2,
    pub primary_pan: bool,
}

impl Navigation<'_> {
    pub fn mouse(&mut self, ui: &egui::Ui, images: &[Rect]) -> bool {
        let middle = egui::PointerButton::Middle;
        let (pointer, scroll, pressed, held, released, delta, drawing) = ui.input(|input| {
            let pointer = &input.pointer;
            (
                pointer.hover_pos(),
                input.raw_scroll_delta.y,
                pointer.button_pressed(middle),
                pointer.button_down(middle),
                pointer.button_released(middle),
                pointer.delta(),
                pointer.primary_down(),
            )
        });
        let hovered = images.iter().position(|rect| {
            rect.is_positive() && ui.rect_contains_pointer(rect.intersect(ui.max_rect()))
        });
        let id = ui.id().with("image-middle-pan");
        let origin = ui.ctx().data_mut(|data| {
            let origin = if pressed {
                hovered
            } else {
                data.get_temp::<usize>(id)
            };
            if let Some(index) = origin.filter(|_| held && !drawing) {
                data.insert_temp(id, index);
            } else {
                data.remove::<usize>(id);
            }
            origin
        });
        if drawing {
            return false;
        }
        if let (Some(index), Some(pointer)) = (hovered, pointer) {
            if scroll != 0.0 {
                let image = images[index];
                let old = zoomed(*self.zoom, *self.center);
                *self.zoom = (*self.zoom * (scroll * 0.0035).exp()).clamp(1.0, 5.0);
                let offset = (pointer - image.center()) / image.size();
                let new_size = Vec2::splat(1.0 / *self.zoom);
                *self.center =
                    zoomed(*self.zoom, old.center() + offset * (old.size() - new_size)).center();
            }
        }
        if let Some(image) = origin.and_then(|index| images.get(index)) {
            if (held || released) && *self.zoom > 1.0 && image.is_positive() {
                if !pressed {
                    shift_image(*self.zoom, self.center, image.size(), delta);
                }
                return true;
            }
        }
        false
    }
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
        shift_image(zoom, center, target.size(), response.drag_delta());
    } else if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
}

fn shift_image(zoom: f32, center: &mut Pos2, size: Vec2, delta: Vec2) {
    let window = zoomed(zoom, *center);
    *center = zoomed(zoom, window.center() - delta / size * window.size()).center();
}

pub fn draw(
    ctx: &egui::Context,
    image: Option<&TextureHandle>,
    mut framing: Framing<'_>,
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
                    let mut moving = false;
                    let visible = if let Some(navigation) = &mut framing.navigation {
                        moving = navigation.mouse(ui, &[rect]);
                        if navigation.primary_pan && !moving {
                            pan_image(
                                ui,
                                rect.intersect(avail),
                                rect,
                                "zoom-plein-ecran",
                                *navigation.zoom,
                                navigation.center,
                            );
                        }
                        zoomed(*navigation.zoom, *navigation.center)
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
                    match &mut framing.mask {
                        Some(MaskOverlay::Edit(mask)) => mask.edit(ui, rect, visible),
                        Some(MaskOverlay::Show(area)) => paint_mask(&painter, rect, visible, *area),
                        None => {}
                    }
                    if moving {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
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
        .on_hover_text(tr("Glissez pour dévoiler la correction"));
    if let Some(pointer) = response
        .interact_pointer_pos()
        .filter(|_| response.dragged_by(egui::PointerButton::Primary))
    {
        *fraction = ((pointer.y - image.top()) / image.height()).clamp(0.0, 1.0);
    }
    let painter = ui.painter().with_clip_rect(visible);
    let cutoff = image.top() + image.height() * *fraction;
    if *fraction < 1.0 {
        let hidden = Rect::from_min_max(Pos2::new(image.left(), cutoff), image.max);
        painter.rect_filled(hidden, 0, Color32::WHITE);
    }
    let grip = Rect::from_center_size(handle.center(), egui::vec2(44.0, 5.0));
    painter.rect_filled(grip, 3, Color32::from_rgb(66, 207, 246));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CursorIcon, Event, Modifiers, PointerButton, RawInput};

    #[test]
    fn rectangular_mask_covers_the_image_in_white_and_all_four_edges_can_move() {
        let ctx = egui::Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(340.0));
        let image = Rect::from_min_max(Pos2::new(40.0, 40.0), Pos2::new(300.0, 250.0));
        let mut mask = FocusMask {
            active: true,
            ..FocusMask::default()
        };
        let mut pass = |events| {
            let result = ctx.run(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    ..RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        mask.edit(ui, image, UV);
                    });
                },
            );
            (mask.area, result.shapes)
        };
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut drag = |start, end| {
            pass(vec![]);
            pass(vec![Event::PointerMoved(start), press(start, true)]);
            pass(vec![Event::PointerMoved(end)]);
            pass(vec![press(end, false)])
        };
        let (area, shapes) = drag(Pos2::new(220.0, 180.0), Pos2::new(110.0, 100.0));
        let mut area = area.unwrap();
        let opening = sub_rect(image, area);
        let blanks = shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == Color32::WHITE => Some(rect.rect),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(blanks.len(), 4);
        assert!(blanks.iter().all(|blank| !blank.contains(opening.center())));
        assert!(
            (blanks.iter().map(Rect::area).sum::<f32>() + opening.area() - image.area()).abs()
                < 0.1
        );
        for (edge, delta) in [
            Vec2::new(-20.0, 0.0),
            Vec2::new(20.0, 0.0),
            Vec2::new(0.0, -20.0),
            Vec2::new(0.0, 20.0),
        ]
        .into_iter()
        .enumerate()
        {
            let start = mask_handles(sub_rect(image, area))[edge].0;
            let next = drag(start, start + delta).0.unwrap();
            match edge {
                0 => assert!(next.min.x < area.min.x),
                1 => assert!(next.max.x > area.max.x),
                2 => assert!(next.min.y < area.min.y),
                _ => assert!(next.max.y > area.max.y),
            }
            area = next;
        }
    }

    #[test]
    fn mouse_wheel_zooms_about_the_pointer_and_middle_drag_tracks_outside_the_image() {
        let ctx = egui::Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(360.0));
        let image = Rect::from_min_size(Pos2::new(50.0, 50.0), Vec2::new(200.0, 150.0));
        let mut center = CENTER;
        let mut zoom = 1.0;
        let mut pass = |events| {
            let mut moving = false;
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    ..RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        moving = Navigation {
                            zoom: &mut zoom,
                            center: &mut center,
                            primary_pan: false,
                        }
                        .mouse(ui, &[image]);
                    });
                },
            );
            (zoom, center, moving)
        };
        let wheel = |lines| Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, lines),
            modifiers: Modifiers::NONE,
        };
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Middle,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let outside = Pos2::new(25.0, 125.0);
        let anchor = Pos2::new(105.0, 115.0);
        pass(vec![]);
        assert_eq!(pass(vec![Event::PointerMoved(outside), wheel(3.0)]).0, 1.0);
        let (zoom, center, _) = pass(vec![Event::PointerMoved(anchor), wheel(3.0)]);
        assert!(zoom > 1.0);
        let visible = zoomed(zoom, center);
        let uv_at_pointer = (anchor - image.min) / image.size();
        assert!(
            (visible.min + uv_at_pointer * visible.size()).distance(uv_at_pointer.to_pos2())
                < 0.0001
        );

        assert!(!pass(vec![Event::PointerMoved(outside), press(outside, true)]).2);
        assert_eq!(pass(vec![Event::PointerMoved(anchor)]).1, center);
        pass(vec![press(anchor, false)]);
        assert!(pass(vec![press(anchor, true)]).2);
        let (zoom, moved, dragging) = pass(vec![Event::PointerMoved(outside)]);
        assert!(dragging);
        assert!(moved.x > center.x);
        assert!(UV.contains_rect(zoomed(zoom, moved)));
        pass(vec![press(outside, false)]);
        assert_eq!(
            pass(vec![Event::PointerMoved(anchor)]),
            (zoom, moved, false)
        );
        let (zoom, center, _) = pass(vec![wheel(-100.0)]);
        assert_eq!(zoom, 1.0);
        assert_eq!(center, CENTER);
    }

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
