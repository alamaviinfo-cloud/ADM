//! The wheel: while files are dragged, a ring of things to do with them (MP3, smaller, to the
//! phone) opens under the pointer, and dropping them on one does it. The idea comes from Nashi
//! (https://github.com/orkunisitmak/nashi-app, MIT).
//!
//! It opens over the drop zone on every system. On macOS it also opens anywhere on the screen
//! while Shift is held; Windows and Linux don't tell a program about somebody else's drag.

use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

const LABEL: &str = "wheel";
/// Mirrored by `WINDOW_SIZES` in WindowFrame.tsx.
const SIZE: f64 = 340.0;

/// Opens the wheel around `at` (the pointer when `None`).
pub fn open(app: &AppHandle, at: Option<PhysicalPosition<f64>>) -> tauri::Result<()> {
    let at = match at {
        Some(p) => p,
        None => app.cursor_position()?,
    };
    if let Some(w) = app.get_webview_window(LABEL) {
        place(&w, at);
        w.emit("wheel", "open")?;
        return w.show();
    }
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .initialization_script("if (!location.hash) history.replaceState(null, '', '#/wheel');")
        .title("ADM")
        .inner_size(SIZE, SIZE)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .accept_first_mouse(true)
        .focused(false)
        .visible(false)
        .build()?;
    place(&w, at);
    w.show()
}

/// Centered on `at`, but whole on its screen.
fn place(w: &WebviewWindow, at: PhysicalPosition<f64>) {
    let Ok(size) = w.outer_size() else { return };
    let (width, height) = (size.width as f64, size.height as f64);
    let (mut x, mut y) = (at.x - width / 2.0, at.y - height / 2.0);
    if let Ok(Some(m)) = w.app_handle().monitor_from_point(at.x, at.y) {
        let a = m.work_area();
        let (left, top) = (a.position.x as f64, a.position.y as f64);
        x = x.min(left + a.size.width as f64 - width).max(left);
        y = y.min(top + a.size.height as f64 - height).max(top);
    }
    let _ = w.set_position(PhysicalPosition::new(x, y));
}

pub fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.hide();
    }
}

/// Watches for files dragged with Shift held, in any app.
#[cfg(target_os = "macos")]
pub fn watch(app: AppHandle) {
    std::thread::spawn(move || {
        let mut drag = Drag::default();
        let mut open_now = false;
        loop {
            let down = mac::button_down();
            let new = drag.is_new(down, mac::drag_count());
            if !down && open_now {
                open_now = false;
                // The drop reaches the wheel first; without one there it closes.
                std::thread::sleep(std::time::Duration::from_millis(250));
                let _ = app.emit_to(LABEL, "wheel", "end");
            }
            if new
                && !open_now
                && mac::shift_down()
                && app
                    .state::<prism_core::manager::Core>()
                    .settings()
                    .general
                    .drag_wheel
                && mac::drag_has_files()
            {
                open_now = true;
                let a = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Err(e) = open(&a, None) {
                        tracing::warn!("could not open the wheel: {e}");
                    }
                });
            }
            let pause = if down { 30 } else { 110 };
            std::thread::sleep(std::time::Duration::from_millis(pause));
        }
    });
}

/// Whether a mouse button is held anywhere on the screen. Linux doesn't tell.
pub fn button_down() -> bool {
    #[cfg(target_os = "macos")]
    return mac::button_down();
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON,
        };
        // Either one: with the buttons swapped, the main one is the right one.
        [VK_LBUTTON, VK_RBUTTON]
            .iter()
            // SAFETY: a plain state query without pointers.
            .any(|k| unsafe { GetAsyncKeyState(i32::from(*k)) } < 0)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    false
}

/// Tells a drag from a plain click: only a drag writes to the drag pasteboard, whose counter
/// goes up. One written just before the button was seen down belongs to this press, too.
#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
struct Drag {
    before: Option<isize>,
    /// The counter one look earlier, with the button up.
    earlier: Option<isize>,
}

#[cfg(any(target_os = "macos", test))]
impl Drag {
    fn is_new(&mut self, down: bool, count: isize) -> bool {
        if !down {
            self.before = self.earlier.or(Some(count));
            self.earlier = Some(count);
            return false;
        }
        self.earlier = None;
        self.before.is_some_and(|b| b != count)
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{NSPasteboard, NSPasteboardNameDrag, NSPasteboardTypeFileURL};

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
        fn CGEventSourceFlagsState(state: i32) -> u64;
    }
    /// `kCGEventSourceStateCombinedSessionState`
    const SESSION: i32 = 0;
    /// `kCGEventFlagMaskShift`
    const SHIFT: u64 = 0x0002_0000;

    pub fn button_down() -> bool {
        // SAFETY: plain state queries without pointers.
        unsafe { CGEventSourceButtonState(SESSION, 0) }
    }

    pub fn shift_down() -> bool {
        // SAFETY: as above.
        unsafe { CGEventSourceFlagsState(SESSION) & SHIFT != 0 }
    }

    pub fn drag_count() -> isize {
        // SAFETY: the name is a constant of AppKit.
        autoreleasepool(|_| unsafe {
            NSPasteboard::pasteboardWithName(NSPasteboardNameDrag).changeCount()
        })
    }

    /// Only whether there are files: what they are, the wheel learns from the drag itself.
    pub fn drag_has_files() -> bool {
        // SAFETY: the names are constants of AppKit.
        autoreleasepool(|_| unsafe {
            NSPasteboard::pasteboardWithName(NSPasteboardNameDrag)
                .types()
                .is_some_and(|t| t.containsObject(NSPasteboardTypeFileURL))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Drag;

    #[test]
    fn a_click_is_not_a_drag() {
        let mut d = Drag::default();
        assert!(!d.is_new(false, 5));
        assert!(!d.is_new(false, 5));
        assert!(!d.is_new(true, 5));
        assert!(d.is_new(true, 6));
        // Let go: the next press starts from here.
        assert!(!d.is_new(false, 6));
        assert!(!d.is_new(false, 6));
        assert!(!d.is_new(true, 6));
        // Written just before the press was seen.
        assert!(!d.is_new(false, 6));
        assert!(!d.is_new(false, 6));
        assert!(!d.is_new(false, 7));
        assert!(d.is_new(true, 7));
    }
}
