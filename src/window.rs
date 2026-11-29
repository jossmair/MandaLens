use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::{
        Dwm::{
            DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
        },
        Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn, HGDIOBJ},
    },
    UI::WindowsAndMessaging::GetWindowRect,
};

pub fn round_corners(ctx: &egui::Context, frame: &eframe::Frame, fullscreen: bool) {
    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(raw.hwnd.get() as *mut std::ffi::c_void);
    let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
    let square = fullscreen || maximized;
    let native_id = egui::Id::new("dwm-corner-preference");
    let previous = ctx.data(|data| data.get_temp::<(isize, bool, bool)>(native_id));
    let native =
        if let Some((_, old_square, supported)) = previous.filter(|p| p.0 == raw.hwnd.get()) {
            if !supported || old_square == square {
                supported
            } else {
                set_corner_preference(hwnd, square)
            }
        } else {
            set_corner_preference(hwnd, square)
        };
    let current = (raw.hwnd.get(), square, native);
    if previous != Some(current) {
        ctx.data_mut(|data| data.insert_temp(native_id, current));
    }
    if native {
        return;
    }
    let radius = if square {
        0
    } else {
        (26.0 * ctx.pixels_per_point()).round() as i32
    };
    let id = egui::Id::new("rounded-native-window");
    let mut rect = RECT::default();
    // SAFETY: the handle is borrowed from this live eframe window and rect is writable.
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return;
    }
    let key = (
        raw.hwnd.get(),
        rect.right - rect.left,
        rect.bottom - rect.top,
        radius,
    );
    if key.1 <= 0
        || key.2 <= 0
        || ctx.data(|data| data.get_temp::<(isize, i32, i32, i32)>(id)) == Some(key)
    {
        return;
    }
    if radius == 0
        && ctx
            .data(|data| data.get_temp::<(isize, i32, i32, i32)>(id))
            .is_none()
    {
        return;
    }
    // SAFETY: hwnd is valid for this frame. A successful SetWindowRgn transfers the
    // region to the OS, so only release regions rejected by the call.
    let applied = unsafe {
        if radius == 0 {
            SetWindowRgn(hwnd, None, true) != 0
        } else {
            let region = CreateRoundRectRgn(0, 0, key.1 + 1, key.2 + 1, radius, radius);
            if region.0.is_null() {
                return;
            }
            if SetWindowRgn(hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(HGDIOBJ(region.0));
                false
            } else {
                true
            }
        }
    };
    if applied {
        ctx.data_mut(|data| data.insert_temp(id, key));
    }
}

fn set_corner_preference(hwnd: HWND, square: bool) -> bool {
    let preference = if square {
        DWMWCP_DONOTROUND
    } else {
        DWMWCP_ROUND
    };
    // SAFETY: hwnd is the live viewport and preference is a correctly sized DWM value.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&preference).cast(),
            std::mem::size_of_val(&preference) as u32,
        )
    }
    .is_ok()
}
