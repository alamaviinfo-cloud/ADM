//! The window: the film in a native view, and over it a web page whose ground is clear.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSModalResponseOK, NSOpenPanel, NSView, NSWindow,
    NSWindowButton, NSWindowOcclusionState,
};
use objc2_foundation::{NSActivityOptions, NSArray, NSProcessInfo, NSString};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoop;
use tao::platform::macos::{WindowBuilderExtMacOS, WindowExtMacOS};
use tao::window::{Fullscreen, Window, WindowBuilder};
use wry::http::{Response, header};
use wry::{Rect, WebView, WebViewBuilder, WebViewExtMacOS};

const PAGE: &str = "adm://page/player.html";
const WIDTH: f64 = 960.0;

pub struct Film {
    pub window: Window,
    /// VLC draws in here.
    pub view: Retained<NSView>,
    pub web: WebView,
    awake: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

pub fn open<E>(
    events: &EventLoop<E>,
    page: PathBuf,
    focused: bool,
    said: impl Fn(String) + 'static,
) -> Result<Film> {
    let window = WindowBuilder::new()
        .with_title("ADM")
        .with_focused(focused)
        .with_inner_size(LogicalSize::new(WIDTH, 540.0))
        .with_min_inner_size(LogicalSize::new(480.0, 270.0))
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true)
        .build(events)?;
    let main = MainThreadMarker::new().context("not on the main thread")?;
    // SAFETY: tao's content view, on the main thread, and the window lives with it in `Film`.
    let ground: &NSView = unsafe { &*window.ns_view().cast::<NSView>() };
    let view = NSView::initWithFrame(NSView::alloc(main), ground.bounds());
    view.setWantsLayer(true);
    let both =
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable;
    view.setAutoresizingMask(both);
    if let Some(layer) = view.layer() {
        layer.setBackgroundColor(Some(&NSColor::blackColor().CGColor()));
    }
    ground.addSubview(&view);
    // After the film's view, so above it.
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let web = WebViewBuilder::new()
        .with_bounds(Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(size.width, size.height).into(),
        })
        .with_transparent(true)
        .with_accept_first_mouse(true)
        // Keeps nothing on the disk.
        .with_incognito(true)
        .with_custom_protocol("adm".into(), move |_, asked| {
            file(&page, asked.uri().path())
        })
        .with_url(PAGE)
        .with_ipc_handler(move |r| said(r.into_body()))
        .with_navigation_handler(|url| url.starts_with("adm://page/"))
        .build_as_child(&window)?;
    // Both follow the window by themselves, without a step between them.
    let layer: &NSView = &web.webview();
    layer.setAutoresizingMask(both);
    let _ = web.focus();
    Ok(Film {
        window,
        view,
        web,
        awake: None,
    })
}

/// A file of the page, out of its own folder only.
fn file(folder: &Path, path: &str) -> Response<Cow<'static, [u8]>> {
    let sort = match path.rsplit('.').next() {
        Some("html") => "text/html",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        _ => "application/octet-stream",
    };
    let inside = !path.contains("..");
    let data = inside.then(|| std::fs::read(folder.join(path.trim_start_matches('/'))).ok());
    let found = data.flatten();
    Response::builder()
        .status(if found.is_some() { 200 } else { 404 })
        .header(header::CONTENT_TYPE, sort)
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'none'",
        )
        .body(Cow::Owned(found.unwrap_or_default()))
        .expect("a valid answer")
}

impl Film {
    fn mac(&self) -> &NSWindow {
        // SAFETY: tao's window, on the main thread, alive as long as `self`.
        unsafe { &*self.window.ns_window().cast::<NSWindow>() }
    }

    /// Hands something to the page.
    pub fn tell(&self, what: &serde_json::Value) {
        let _ = self.web.evaluate_script(&format!("window.adm?.({what})"));
    }

    pub fn is_full(&self) -> bool {
        self.window.fullscreen().is_some()
    }

    pub fn full(&self, on: bool) {
        if on != self.is_full() {
            self.window
                .set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
        }
    }

    pub fn to_front(&self, take_keyboard: bool) {
        self.window.set_minimized(false);
        if take_keyboard {
            self.window.set_focus();
        }
    }

    /// Whether anything of the window can be seen.
    pub fn is_seen(&self) -> bool {
        let state = self.mac().occlusionState();
        state.contains(NSWindowOcclusionState::Visible)
    }

    /// The window's three buttons come and go with the controls.
    pub fn buttons(&self, on: bool) {
        for b in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(b) = self.mac().standardWindowButton(b) {
                b.setHidden(!on && !self.is_full());
            }
        }
    }

    /// Gives the window the film's shape.
    pub fn fit(&self, (w, h): (u32, u32)) {
        if self.is_full() || self.window.is_maximized() {
            return;
        }
        let shape = f64::from(h) / f64::from(w);
        let (width, height) = if shape > 0.75 {
            (720.0 / shape, 720.0)
        } else {
            (WIDTH, WIDTH * shape)
        };
        let to = LogicalSize::new(width.max(480.0), height.max(270.0));
        self.window.set_inner_size(to);
    }

    /// The display doesn't sleep while this is on.
    pub fn stay_awake(&mut self, on: bool) {
        let process = NSProcessInfo::processInfo();
        match (on, self.awake.take()) {
            (true, None) => {
                let why = NSString::from_str("A film is playing");
                let options =
                    NSActivityOptions::UserInitiated | NSActivityOptions::IdleDisplaySleepDisabled;
                self.awake = Some(process.beginActivityWithOptions_reason(options, &why));
            }
            // SAFETY: what `beginActivity` gave, once.
            (false, Some(a)) => unsafe { process.endActivity(&a) },
            (_, same) => self.awake = same,
        }
    }

    /// Lets the person choose a subtitle file.
    pub fn pick_subtitle(&self) -> Option<PathBuf> {
        let panel = NSOpenPanel::openPanel(MainThreadMarker::new()?);
        let sorts = ["srt", "vtt", "ass", "ssa", "sub"].map(NSString::from_str);
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&sorts)));
        if panel.runModal() != NSModalResponseOK {
            return None;
        }
        let path = panel.URL()?.path()?;
        Some(PathBuf::from(path.to_string()))
    }
}
