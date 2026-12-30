//! One window with its page.

use crate::app::UserEvent;
use crate::messages::{AppEvent, UiRequest};
use crate::protocol::{self, Folder};
use crate::settings::Settings;
use std::path::PathBuf;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, ResizeDirection, Theme, Window, WindowBuilder};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use webview2_com::ProcessFailedEventHandler;
use wry::{
    DragDropEvent, NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows,
};

pub struct View {
    // Dropped before the window it lives in.
    webview: WebView,
    pub window: Window,
    pub folder: Folder,
    /// The page has loaded.
    pub ready: bool,
    pub shown: bool,
}

/// Matches `--paper` in style.css, so the window never flashes another colour.
fn paper(theme: Theme) -> (u8, u8, u8, u8) {
    if theme == Theme::Dark { (0x15, 0x17, 0x1b, 255) } else { (0xfd, 0xfd, 0xfc, 255) }
}

pub fn theme_name(theme: Theme) -> &'static str {
    if theme == Theme::Dark { "dark" } else { "light" }
}

impl View {
    pub fn new(
        id: u32,
        target: &EventLoopWindowTarget<UserEvent>,
        proxy: &EventLoopProxy<UserEvent>,
        context: &mut WebContext,
        settings: &Settings,
        theme: Theme,
    ) -> Result<Self, String> {
        let window = WindowBuilder::new()
            .with_title("Margin")
            .with_visible(false)
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_inner_size(LogicalSize::new(settings.width, settings.height))
            .with_min_inner_size(LogicalSize::new(420.0, 300.0))
            .with_background_color(paper(theme))
            .with_window_icon(Icon::from_resource(1, None).ok())
            .build(target)
            .map_err(|e| e.to_string())?;

        let folder = Folder::default();
        let served = folder.clone();
        let (messages, drops) = (proxy.clone(), proxy.clone());
        let webview = WebViewBuilder::new_with_web_context(context)
            .with_https_scheme(true)
            .with_custom_protocol("margin".into(), move |_, request| protocol::respond(&request, &served))
            .with_url(format!("{}?{}", protocol::HOME, theme_name(theme)))
            .with_background_color(paper(theme))
            .with_hotkeys_zoom(true)
            .with_devtools(cfg!(debug_assertions))
            .with_navigation_handler(|url| url.split(['?', '#']).next() == Some(protocol::HOME))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_ipc_handler(move |request| {
                if let Ok(request) = serde_json::from_str::<UiRequest>(request.body()) {
                    let _ = messages.send_event(UserEvent::Ui(id, request));
                }
            })
            .with_drag_drop_handler(move |event| {
                if let DragDropEvent::Drop { paths, .. } = event {
                    paths.into_iter().filter(|p| is_markdown(p)).for_each(|p| drop(drops.send_event(UserEvent::Open(p))));
                }
                true
            })
            .build(&window)
            .map_err(|e| e.to_string())?;
        let crashes = proxy.clone();
        let handler = ProcessFailedEventHandler::create(Box::new(move |_, _| {
            let _ = crashes.send_event(UserEvent::Crashed(id));
            Ok(())
        }));
        let mut token = 0;
        // If this cannot be attached, the overdue check in app.rs still catches a dead page.
        let _ = unsafe { webview.webview().add_ProcessFailed(&handler, &mut token) };
        Ok(Self { webview, window, folder, ready: false, shown: false })
    }

    pub fn send(&self, event: &AppEvent) {
        if let Ok(json) = serde_json::to_string(event) {
            let _ = self.webview.evaluate_script(&format!("margin.receive({json})"));
        }
    }

    /// Starts the page again. It asks for its document when ready.
    pub fn reload(&mut self) {
        self.ready = false;
        let _ = self.webview.reload();
    }

    pub fn set_theme(&self, theme: Theme) {
        self.window.set_background_color(Some(paper(theme)));
        let _ = self.webview.set_background_color(paper(theme));
        self.send(&AppEvent::Theme { theme: theme_name(theme) });
    }

    /// Puts a hidden window where the last one was, nudged aside if a window is already there.
    pub fn place(&self, settings: &Settings, taken: &[PhysicalPosition<i32>]) {
        self.window.set_inner_size(LogicalSize::new(settings.width, settings.height));
        let Some((mut x, mut y)) = settings.position else {
            if let Some(monitor) = self.window.primary_monitor() {
                let (screen, size) = (monitor.size(), self.window.outer_size());
                let step = 32 * taken.len() as i32;
                let centre = |a: u32, b: u32| (a as i32 - b as i32).max(0) / 2 + step;
                let origin = monitor.position();
                self.window.set_outer_position(PhysicalPosition::new(
                    origin.x + centre(screen.width, size.width),
                    origin.y + centre(screen.height, size.height),
                ));
            }
            return;
        };
        while taken.iter().any(|p| (p.x - x).abs() < 16 && (p.y - y).abs() < 16) {
            x += 32;
            y += 32;
        }
        // The monitor it was on may be gone.
        let visible = self.window.available_monitors().any(|m| {
            let (o, s) = (m.position(), m.size());
            x + 100 >= o.x && x + 100 < o.x + s.width as i32 && y >= o.y && y + 60 < o.y + s.height as i32
        });
        if visible {
            self.window.set_outer_position(PhysicalPosition::new(x, y));
        }
        if settings.maximized {
            self.window.set_maximized(true);
        }
    }

    pub fn show(&mut self) {
        self.shown = true;
        // Windows would spend a quarter of a second fading the window in.
        self.animate(false);
        self.window.set_visible(true);
        self.focus();
        self.animate(true);
    }

    fn animate(&self, on: bool) {
        let off = windows::core::BOOL::from(!on);
        unsafe {
            let hwnd = HWND(self.window.hwnd() as *mut _);
            let size = std::mem::size_of_val(&off) as u32;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const off).cast(), size);
        }
    }

    pub fn focus(&self) {
        if self.window.is_minimized() {
            self.window.set_minimized(false);
        }
        self.window.set_focus();
        let _ = self.webview.focus();
    }

    /// Handles everything except closing.
    pub fn act(&self, action: &str) {
        let direction = match action {
            "minimize" => return self.window.set_minimized(true),
            "maximize" => return self.window.set_maximized(!self.window.is_maximized()),
            "resize-n" => ResizeDirection::North,
            "resize-s" => ResizeDirection::South,
            "resize-e" => ResizeDirection::East,
            "resize-w" => ResizeDirection::West,
            "resize-ne" => ResizeDirection::NorthEast,
            "resize-nw" => ResizeDirection::NorthWest,
            "resize-se" => ResizeDirection::SouthEast,
            "resize-sw" => ResizeDirection::SouthWest,
            _ => return,
        };
        let _ = self.window.drag_resize_window(direction);
    }
}

pub fn is_markdown(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| ["md", "markdown", "mdown", "mkd"].iter().any(|m| e.eq_ignore_ascii_case(m)))
}

pub fn web_data_folder() -> Option<PathBuf> {
    let base = std::env::var_os("MARGIN_DATA").or_else(|| std::env::var_os("LOCALAPPDATA"))?;
    Some(PathBuf::from(base).join("Margin").join("WebView2"))
}
