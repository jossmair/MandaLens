use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use image::{Rgba, RgbaImage};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tool {
    #[default]
    Stylo,
    Surligneur,
    Ligne,
    Rectangle,
    Ellipse,
    Fleche,
    Gomme,
    Laser,
}

#[derive(Clone)]
struct Mark {
    tool: Tool,
    color: Color32,
    width: f32,
    points: Vec<Pos2>,
}

#[derive(Default)]
pub struct Annotations {
    marks: Vec<Mark>,
    undo: Vec<Vec<Mark>>,
    redo: Vec<Vec<Mark>>,
    draft: Option<Mark>,
    pub enabled: bool,
    pub tool: Tool,
    pub color: Color32,
    pub thickness: f32,
}

impl Annotations {
    pub fn new() -> Self {
        Self {
            color: Color32::from_rgb(255, 77, 65),
            thickness: 3.0,
            ..Self::default()
        }
    }

    pub fn toolbar(&mut self, ui: &mut egui::Ui) -> egui::Response {
        egui::Frame::new()
            .fill(ui.visuals().panel_fill.gamma_multiply(0.88))
            .corner_radius(16)
            .inner_margin(egui::Margin::symmetric(6, 6))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                ui.set_width(64.0);
                ui.vertical_centered(|ui| {
                    let tools = [
                        (Tool::Stylo, "Stylo"),
                        (Tool::Surligneur, "Surligneur"),
                        (Tool::Ligne, "Ligne"),
                        (Tool::Rectangle, "Rectangle"),
                        (Tool::Ellipse, "Ellipse"),
                        (Tool::Fleche, "Flèche"),
                        (Tool::Gomme, "Gomme"),
                        (Tool::Laser, "Pointeur laser"),
                    ];
                    for row in tools.chunks(2) {
                        ui.horizontal(|ui| {
                            for &(tool, label) in row {
                                if glyph_button(
                                    ui,
                                    Glyph::Tool(tool),
                                    label,
                                    true,
                                    self.tool == tool,
                                )
                                .clicked()
                                {
                                    self.tool = tool;
                                }
                            }
                        });
                    }
                    ui.separator();
                    for row in PALETTE.chunks(3) {
                        ui.horizontal(|ui| {
                            for &(name, color) in row {
                                palette_swatch(ui, &mut self.color, color, name);
                            }
                        });
                    }
                    ui.scope(|ui| {
                        ui.spacing_mut().interact_size = egui::vec2(27.0, 21.0);
                        ui.color_edit_button_srgba(&mut self.color)
                            .on_hover_text("Couleur personnalisée");
                    });
                    ui.separator();
                    ui.scope(|ui| {
                        ui.spacing_mut().slider_width = 51.0;
                        ui.spacing_mut().interact_size.y = 20.0;
                        let value = ui.label(
                            egui::RichText::new(format!("{:.1} px", self.thickness)).small(),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.thickness, 1.0..=14.0)
                                .show_value(false)
                                .trailing_fill(true),
                        )
                        .labelled_by(value.id)
                        .on_hover_text("Épaisseur du trait");
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if glyph_button(
                            ui,
                            Glyph::Undo,
                            "Annuler · Ctrl+Z",
                            !self.undo.is_empty(),
                            false,
                        )
                        .clicked()
                        {
                            self.undo();
                        }
                        if glyph_button(
                            ui,
                            Glyph::Redo,
                            "Rétablir · Ctrl+Y",
                            !self.redo.is_empty(),
                            false,
                        )
                        .clicked()
                        {
                            self.redo();
                        }
                    });
                    if glyph_button(
                        ui,
                        Glyph::Clear,
                        "Effacer les annotations",
                        !self.marks.is_empty(),
                        false,
                    )
                    .clicked()
                    {
                        self.clear();
                    }
                });
            })
            .response
    }

    fn checkpoint(&mut self) {
        if self.undo.len() >= 25 {
            self.undo.remove(0);
        }
        self.undo.push(self.marks.clone());
        self.redo.clear();
    }

    pub fn undo(&mut self) {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.marks, previous));
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.marks, next));
        }
    }

    pub fn clear(&mut self) {
        if !self.marks.is_empty() {
            self.checkpoint();
            self.marks.clear();
        }
    }

    pub fn interact(&mut self, response: &egui::Response, rect: Rect) {
        if !self.enabled {
            self.draft = None;
            return;
        }
        let pointer = response.interact_pointer_pos();
        if (response.drag_started() || response.clicked())
            && pointer.is_some_and(|p| rect.contains(p))
        {
            if let Some(p) = pointer {
                self.draft = Some(Mark {
                    tool: self.tool,
                    color: self.color,
                    width: self.thickness / rect.width(),
                    points: vec![relative(rect, p)],
                });
            }
        }
        if let (Some(mark), Some(p)) = (&mut self.draft, pointer) {
            let p = relative(rect, p);
            if mark
                .points
                .last()
                .is_none_or(|last| last.distance(p) > 0.0008)
            {
                if matches!(
                    mark.tool,
                    Tool::Ligne | Tool::Rectangle | Tool::Ellipse | Tool::Fleche | Tool::Laser
                ) {
                    mark.points.truncate(1);
                }
                mark.points.push(p);
            }
        }
        if (response.drag_stopped() || response.clicked()) && self.draft.is_some() {
            if let Some(mark) = self.draft.take() {
                match mark.tool {
                    Tool::Laser => {}
                    Tool::Gomme => {
                        let mut kept = self.marks.clone();
                        kept.retain(|item| {
                            let mut hit = false;
                            segments(item, |a, b| {
                                hit |= mark.points.iter().any(|p| {
                                    let segment = b - a;
                                    let t = ((*p - a).dot(segment)
                                        / segment.length_sq().max(0.000001))
                                    .clamp(0.0, 1.0);
                                    p.distance(a + t * segment) < 0.022
                                });
                            });
                            !hit
                        });
                        if kept.len() != self.marks.len() {
                            self.checkpoint();
                            self.marks = kept;
                        }
                    }
                    _ => {
                        self.checkpoint();
                        self.marks.push(mark);
                    }
                }
            }
        }
    }

    pub fn paint(&self, painter: &egui::Painter, rect: Rect) {
        let painter = painter.with_clip_rect(rect);
        for mark in self.marks.iter().chain(&self.draft) {
            let color = color(mark);
            let width = width(mark, rect.width());
            if mark.tool == Tool::Laser {
                if let Some(point) = mark.points.last() {
                    painter.circle_filled(absolute(rect, *point), width.max(5.0), Color32::RED);
                }
            } else if mark.tool != Tool::Gomme {
                segments(mark, |a, b| {
                    let a = absolute(rect, a);
                    let b = absolute(rect, b);
                    if a == b {
                        painter.circle_filled(a, width * 0.5, color);
                    } else {
                        painter.line_segment([a, b], Stroke::new(width, color));
                    }
                });
            }
        }
    }

    pub fn composite(&self, original: &RgbaImage) -> RgbaImage {
        let mut result = original.clone();
        let rect = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(result.width() as f32, result.height() as f32),
        );
        let mut coverage = vec![false; result.width() as usize * result.height() as usize];
        for mark in &self.marks {
            coverage.fill(false);
            let radius = (width(mark, rect.width()) * 0.5).max(0.5);
            segments(mark, |a, b| {
                let (a, b) = (absolute(rect, a), absolute(rect, b));
                let segment = b - a;
                let steps = segment.length().ceil().max(1.0) as u32;
                for i in 0..=steps {
                    let p = a + segment * (i as f32 / steps as f32);
                    for y in ((p.y - radius).floor().max(0.0) as u32)
                        ..=((p.y + radius).ceil() as u32).min(result.height() - 1)
                    {
                        for x in ((p.x - radius).floor().max(0.0) as u32)
                            ..=((p.x + radius).ceil() as u32).min(result.width() - 1)
                        {
                            if p.distance(Pos2::new(x as f32 + 0.5, y as f32 + 0.5)) <= radius {
                                coverage[(y * result.width() + x) as usize] = true;
                            }
                        }
                    }
                }
            });
            let rgba = color(mark).to_srgba_unmultiplied();
            let alpha = f32::from(rgba[3]) / 255.0;
            for (px, covered) in result.pixels_mut().zip(&coverage) {
                if *covered {
                    *px = Rgba(std::array::from_fn(|i| {
                        if i == 3 {
                            255
                        } else {
                            (f32::from(px[i]) * (1.0 - alpha) + f32::from(rgba[i]) * alpha).round()
                                as u8
                        }
                    }));
                }
            }
        }
        result
    }
}

const PALETTE: [(&str, Color32); 8] = [
    ("Noir", Color32::from_rgb(14, 18, 24)),
    ("Blanc", Color32::from_rgb(248, 251, 252)),
    ("Rouge", Color32::from_rgb(255, 77, 65)),
    ("Jaune", Color32::from_rgb(255, 216, 68)),
    ("Vert", Color32::from_rgb(81, 217, 128)),
    ("Cyan", Color32::from_rgb(43, 211, 238)),
    ("Bleu", Color32::from_rgb(83, 139, 255)),
    ("Violet", Color32::from_rgb(195, 121, 255)),
];

fn palette_swatch(
    ui: &mut egui::Ui,
    current: &mut Color32,
    color: Color32,
    label: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(19.0, 28.0), egui::Sense::click());
    if response.clicked() {
        *current = color;
    }
    let selected = *current == color;
    let centre = rect.center();
    ui.painter().circle_filled(centre, 6.5, color);
    ui.painter().circle_stroke(
        centre,
        6.5,
        Stroke::new(1.0_f32, ui.visuals().widgets.inactive.bg_stroke.color),
    );
    if selected || response.hovered() || response.has_focus() {
        let stroke = ui.visuals().selection.stroke;
        ui.painter().circle_stroke(centre, 9.0, stroke);
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, label)
    });
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

#[derive(Clone, Copy)]
enum Glyph {
    Tool(Tool),
    Undo,
    Redo,
    Clear,
}

fn glyph_button(
    ui: &mut egui::Ui,
    glyph: Glyph,
    label: &str,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    let button = egui::Button::new("")
        .min_size(egui::Vec2::splat(29.0))
        .corner_radius(8)
        .selected(selected)
        .stroke(Stroke::NONE);
    let response = ui.add_enabled(enabled, button);
    let color = if !enabled {
        ui.visuals().weak_text_color().gamma_multiply(0.55)
    } else if selected {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().text_color()
    };
    paint_glyph(ui.painter(), glyph, response.rect.center(), color);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, selected, label)
    });
    response.on_hover_text(label)
}

fn paint_glyph(painter: &egui::Painter, glyph: Glyph, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    let point = |x: f32, y: f32| center + egui::vec2(x, y);
    let line = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([point(a.0, a.1), point(b.0, b.1)], stroke);
    };
    let path = |points: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            points.iter().map(|&(x, y)| point(x, y)).collect(),
            stroke,
        ));
    };
    match glyph {
        Glyph::Tool(Tool::Stylo) => {
            path(&[
                (-7., 7.),
                (-5., 2.),
                (4., -7.),
                (7., -4.),
                (-2., 5.),
                (-7., 7.),
            ]);
            line((2., -5.), (5., -2.));
        }
        Glyph::Tool(Tool::Surligneur) => {
            path(&[(-6., 3.), (2., -6.), (7., -2.), (-2., 6.), (-6., 3.)]);
            line((-6., 3.), (-7., 6.));
            line((-7., 6.), (-4., 7.));
            line((-7., 9.), (5., 9.));
        }
        Glyph::Tool(Tool::Ligne) => {
            line((-6., 6.), (6., -6.));
            painter.circle_filled(point(-6., 6.), 1.5, color);
            painter.circle_filled(point(6., -6.), 1.5, color);
        }
        Glyph::Tool(Tool::Rectangle) => {
            painter.rect_stroke(
                Rect::from_min_max(point(-7., -5.), point(7., 5.)),
                2,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Glyph::Tool(Tool::Ellipse) => {
            painter.add(egui::epaint::EllipseShape {
                center,
                radius: egui::vec2(7., 5.5),
                fill: Color32::TRANSPARENT,
                stroke,
            });
        }
        Glyph::Tool(Tool::Fleche) => {
            line((-6., 6.), (6., -6.));
            path(&[(-1., -6.), (6., -6.), (6., 1.)]);
        }
        Glyph::Tool(Tool::Gomme) => {
            path(&[
                (-7., 2.),
                (1., -6.),
                (7., -1.),
                (0., 6.),
                (-3., 6.),
                (-7., 2.),
            ]);
            line((-3., -2.), (3., 4.));
        }
        Glyph::Tool(Tool::Laser) => {
            painter.circle_stroke(center, 6., stroke);
            painter.circle_filled(center, 2., color);
            for (a, b) in [
                ((-8., 0.), (-5., 0.)),
                ((5., 0.), (8., 0.)),
                ((0., -8.), (0., -5.)),
                ((0., 5.), (0., 8.)),
            ] {
                line(a, b);
            }
        }
        Glyph::Undo | Glyph::Redo => {
            let sign = if matches!(glyph, Glyph::Undo) {
                1.0
            } else {
                -1.0
            };
            let reflect = |points: &[(f32, f32)]| {
                path(
                    &points
                        .iter()
                        .map(|&(x, y)| (x * sign, y))
                        .collect::<Vec<_>>(),
                );
            };
            reflect(&[(-2., -7.), (-7., -2.), (-2., 2.)]);
            reflect(&[
                (-7., -2.),
                (2., -2.),
                (5., -1.),
                (7., 2.),
                (7., 4.),
                (5., 6.),
                (2., 7.),
            ]);
        }
        Glyph::Clear => {
            line((-7., -5.), (7., -5.));
            path(&[(-6., -4.), (-5., 7.), (5., 7.), (6., -4.)]);
            path(&[(-3., -5.), (-2., -8.), (2., -8.), (3., -5.)]);
            line((-2., -2.), (-2., 4.));
            line((2., -2.), (2., 4.));
        }
    }
}

fn relative(rect: Rect, p: Pos2) -> Pos2 {
    Pos2::new(
        ((p.x - rect.min.x) / rect.width()).clamp(0.0, 1.0),
        ((p.y - rect.min.y) / rect.height()).clamp(0.0, 1.0),
    )
}

fn absolute(rect: Rect, p: Pos2) -> Pos2 {
    rect.min + Vec2::new(p.x * rect.width(), p.y * rect.height())
}

fn color(mark: &Mark) -> Color32 {
    if mark.tool == Tool::Surligneur {
        mark.color.gamma_multiply(0.38)
    } else {
        mark.color
    }
}

fn width(mark: &Mark, canvas: f32) -> f32 {
    mark.width
        * canvas
        * if mark.tool == Tool::Surligneur {
            3.0
        } else {
            1.0
        }
}

fn segments(mark: &Mark, mut draw: impl FnMut(Pos2, Pos2)) {
    let (Some(&a), Some(&b)) = (mark.points.first(), mark.points.last()) else {
        return;
    };
    match mark.tool {
        Tool::Rectangle => {
            let c = Pos2::new(a.x, b.y);
            let d = Pos2::new(b.x, a.y);
            for (p, q) in [(a, c), (c, b), (b, d), (d, a)] {
                draw(p, q);
            }
        }
        Tool::Ellipse => {
            let center = a.lerp(b, 0.5);
            let radius = (b - a) * 0.5;
            let pos = |i| {
                let t = i as f32 * std::f32::consts::TAU / 48.0;
                center + Vec2::new(radius.x * t.cos(), radius.y * t.sin())
            };
            for i in 0..48 {
                draw(pos(i), pos(i + 1));
            }
        }
        Tool::Fleche => {
            draw(a, b);
            let v = (a - b).normalized() * a.distance(b).min(0.045);
            let tip = Vec2::new(-v.y, v.x) * 0.6;
            draw(b, b + v + tip);
            draw(b, b + v - tip);
        }
        _ if mark.points.len() == 1 => draw(a, a),
        _ => {
            for pair in mark.points.windows(2) {
                draw(pair[0], pair[1]);
            }
        }
    }
}

#[cfg(test)]
mod toolbar_tests {
    use super::*;

    #[test]
    fn palette_applies_color_with_one_click() {
        let ctx = egui::Context::default();
        let mut current = Color32::RED;
        let target = PALETTE[5];
        let mut position = Pos2::ZERO;
        let mut frame = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let response = palette_swatch(ui, &mut current, target.1, target.0);
                        position = response.rect.center();
                        ctx.data_mut(|data| {
                            data.insert_temp(egui::Id::new("test-color-position"), position)
                        });
                    });
                },
            );
        };
        frame(vec![]);
        let position: Pos2 =
            ctx.data(|data| data.get_temp(egui::Id::new("test-color-position")).unwrap());
        let click = |pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(position), click(true)]);
        frame(vec![click(false)]);
        assert_eq!(current, target.1);
    }

    #[test]
    fn vertical_toolbar_stays_compact() {
        let ctx = egui::Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(760.0, 480.0));
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(viewport),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let toolbar = Annotations::new().toolbar(ui);
                    assert!(viewport.contains_rect(toolbar.rect));
                    assert!(toolbar.rect.width() <= 78.0);
                    assert!(toolbar.rect.height() > toolbar.rect.width() * 3.0);
                });
            },
        );
    }
}
