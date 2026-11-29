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

pub fn draw(
    ctx: &egui::Context,
    image: Option<&TextureHandle>,
    annotation: &crate::annotations::Annotations,
    curtain: Curtain,
    zoom: f32,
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
                    let fitted = fit(avail, image.size_vec2());
                    let rect = Rect::from_center_size(fitted.center(), fitted.size() * zoom);
                    let painter = ui.painter().with_clip_rect(avail);
                    painter.image(image.id(), rect, UV, Color32::WHITE);
                    annotation.paint(&painter, rect);
                }
            }
        });
}

pub fn fit(rect: Rect, size: Vec2) -> Rect {
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    Rect::from_center_size(rect.center(), size * scale)
}
