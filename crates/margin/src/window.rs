//! One window with its page.

use crate::app::UserEvent;
use crate::messages::{AppEvent, UiRequest};
use crate::platform;
use crate::protocol::{self, Folders};
use crate::settings::Settings;
use std::path::Path;
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::monitor::MonitorHandle;
use tao::window::{ResizeDirection, Theme, Window, WindowBuilder};
use wry::{DragDropEvent, NewWindowResponse, WebContext, WebView, WebViewBuilder};

pub const MARKDOWN: [&str; 4] = ["md", "markdown", "mdown", "mkd"];

/// Part of the desktop, in physical pixels.
#[derive(Debug, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    /// Moved, and shrunk if it must be, to lie inside another.
    fn within(&self, other: &Area) -> Area {
        let (width, height) = (self.width.min(other.width), self.height.min(other.height));
        Area {
            x: self.x.clamp(other.x, other.x + other.width - width),
            y: self.y.clamp(other.y, other.y + other.height - height),
            width,
            height,
        }
    }
}

pub struct View {
    // Dropped before the window it lives in.
    webview: WebView,
    pub window: Window,
    page: String,
    folders: Folders,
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
        folders: &Folders,
        settings: &Settings,
        theme: Theme,
    ) -> Result<Self, String> {
        let window = platform::frame(WindowBuilder::new())
            .with_title("Margin")
            .with_visible(false)
            .with_inner_size(LogicalSize::new(settings.width, settings.height))
            .with_min_inner_size(LogicalSize::new(420.0, 300.0))
            .with_background_color(paper(theme))
            .build(target)
            .map_err(|e| e.to_string())?;

        let page = id.to_string();
        let (messages, drops) = (proxy.clone(), proxy.clone());
        let mut builder = WebViewBuilder::new_with_web_context(context).with_id(&page);
        // On Linux the first window's handler serves them all, and a second is an error.
        if id == 1 || !cfg!(target_os = "linux") {
            let served = folders.clone();
            builder = builder.with_custom_protocol("margin".into(), move |page, request| protocol::respond(page, &request, &served));
        }
        let builder = builder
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
            });
        let crashes = proxy.clone();
        let webview = platform::attach(builder, &window, move || drop(crashes.send_event(UserEvent::Crashed(id)))).map_err(|e| e.to_string())?;
        Ok(Self { webview, window, page, folders: folders.clone(), ready: false, shown: false })
    }

    /// Where the document's pictures are.
    pub fn set_folder(&self, folder: &Path) {
        self.folders.lock().unwrap().insert(self.page.clone(), folder.to_path_buf());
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

    /// Puts a hidden window where the last one was, nudged aside if a window is already there, and
    /// always wholly on a screen: the title bar has the only close button.
    pub fn place(&self, settings: &Settings, taken: &[PhysicalPosition<i32>]) {
        let wanted = LogicalSize::new(settings.width, settings.height);
        let monitors: Vec<_> = self.window.available_monitors().collect();
        // The monitor it was on may be gone.
        let remembered = settings.position.and_then(|(x, y)| {
            let holds = |m: &&MonitorHandle| {
                let (o, s) = (m.position(), m.size());
                x + 100 >= o.x && x + 100 < o.x + s.width as i32 && y >= o.y && y + 60 < o.y + s.height as i32
            };
            Some(((x, y), monitors.iter().find(holds)?.clone()))
        });
        let (position, monitor) = match remembered {
            Some((position, monitor)) => (Some(position), monitor),
            None => match self.window.primary_monitor().or_else(|| monitors.first().cloned()) {
                Some(monitor) => (None, monitor),
                None => return self.window.set_inner_size(wanted),
            },
        };
        let scale = monitor.scale_factor();
        let size = wanted.to_physical::<i32>(scale);
        let area = platform::work_area(&monitor);
        let (mut x, mut y) = position.unwrap_or((area.x + (area.width - size.width) / 2, area.y + (area.height - size.height) / 2));
        while taken.iter().any(|p| (p.x - x).abs() < 16 && (p.y - y).abs() < 16) {
            x += 32;
            y += 32;
        }
        let place = Area { x, y, width: size.width, height: size.height }.within(&area);
        self.window.set_inner_size(PhysicalSize::new(place.width, place.height).to_logical::<f64>(scale));
        self.window.set_outer_position(PhysicalPosition::new(place.x, place.y));
        if settings.maximized {
            self.window.set_maximized(true);
        }
    }

    pub fn show(&mut self) {
        self.shown = true;
        platform::show(&self.window);
        self.focus();
    }

    pub fn focus(&self) {
        if self.window.is_minimized() {
            self.window.set_minimized(false);
        }
        self.window.set_focus();
        let _ = self.webview.focus();
    }

    pub fn zoom(&self, factor: f64) {
        let _ = self.webview.zoom(factor);
    }

    pub fn print(&self) {
        let _ = self.webview.print();
    }

    /// Runs code in the page and passes on its result, for tests.
    #[cfg(feature = "drive")]
    pub fn eval(&self, code: &str, done: impl Fn(String) + Send + 'static) {
        let _ = self.webview.evaluate_script_with_callback(code, done);
    }

    /// Handles everything except closing.
    pub fn act(&self, action: &str) {
        let direction = match action {
            "drag" => return drop(self.window.drag_window()),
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

impl Drop for View {
    fn drop(&mut self) {
        self.folders.lock().unwrap().remove(&self.page);
    }
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|e| MARKDOWN.iter().any(|m| e.eq_ignore_ascii_case(m)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_kept_on_the_screen() {
        let area = |x, y, width, height| Area { x, y, width, height };
        let laptop = area(0, 0, 1366, 720);
        assert_eq!(area(63, -90, 1240, 900).within(&laptop), area(63, 0, 1240, 720), "too tall");
        assert_eq!(area(900, 400, 800, 600).within(&laptop), area(566, 120, 800, 600), "over the edge");
        assert_eq!(area(100, 50, 800, 600).within(&laptop), area(100, 50, 800, 600), "fits");
        let left = area(-1920, 40, 1920, 1040);
        assert_eq!(area(-2000, 0, 2500, 2000).within(&left), left, "bigger than a screen on the left");
    }
}
