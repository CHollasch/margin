use super::own_folder;
use crate::app::UserEvent;
use muda::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem as Standard, Submenu};
use objc2_foundation::{ns_string, NSUserDefaults};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tao::dpi::LogicalPosition;
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::platform::macos::{ActivationPolicy, EventLoopWindowTargetExtMacOS, WindowBuilderExtMacOS};
use tao::window::{Theme, Window, WindowBuilder};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtDarwin};

pub fn settings_folder() -> Option<PathBuf> {
    own_folder().or_else(|| Some(std::env::home_dir()?.join("Library/Application Support/Margin")))
}

/// WebKit chooses its own place.
pub fn web_data_folder() -> Option<PathBuf> {
    None
}

/// Not the temporary folder, which can differ between a terminal and the Finder.
pub fn socket_folder() -> Option<PathBuf> {
    settings_folder()
}

pub fn system_theme() -> Theme {
    let style = NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleInterfaceStyle"));
    if style.is_some_and(|s| s.to_string() == "Dark") { Theme::Dark } else { Theme::Light }
}

/// Centres the window's own buttons in the page's title bar. Set on both the window, which restores it
/// after a change of title, and the page, which covers the window.
const BUTTONS: LogicalPosition<f64> = LogicalPosition::new(14.0, 22.0);

/// macOS keeps windows clear of the menu bar and Dock itself.
pub use super::whole as work_area;

/// The page draws the title bar, but the window keeps its own buttons.
pub fn frame(window: WindowBuilder) -> WindowBuilder {
    window
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true)
        .with_traffic_light_inset(BUTTONS)
        .with_automatic_window_tabbing(false)
}

pub fn attach(webview: WebViewBuilder, window: &Window, crashed: impl Fn() + 'static) -> wry::Result<WebView> {
    let webview = WebViewBuilderExtDarwin::with_traffic_light_inset(webview, BUTTONS);
    webview.with_on_web_content_process_terminate_handler(crashed).with_allow_link_preview(false).build(window)
}

pub fn show(window: &Window) {
    window.set_visible(true);
}

/// In the Dock only while there is something to see.
pub fn has_windows<T>(target: &EventLoopWindowTarget<T>, any: bool) {
    target.set_activation_policy_at_runtime(if any { ActivationPolicy::Regular } else { ActivationPolicy::Accessory });
}

pub fn reveal(path: &Path) -> io::Result<()> {
    std::process::Command::new("/usr/bin/open").arg("-R").arg(path).spawn().map(drop)
}

/// Without a menu, even copy and paste have no shortcuts.
pub fn add_menu(proxy: EventLoopProxy<UserEvent>) -> muda::Result<()> {
    let item = |id: &str, text: &str, keys: &str| MenuItem::with_id(id, text, true, keys.parse().ok());
    let line = Standard::separator;
    let about = AboutMetadata { version: Some(env!("CARGO_PKG_VERSION").into()), ..Default::default() };
    let app = Submenu::with_items(
        "Margin",
        true,
        &[
            &Standard::about(None, Some(about)),
            &line(),
            &Standard::hide(None),
            &Standard::hide_others(None),
            &Standard::show_all(None),
            &line(),
            &item("quit", "Quit Margin", "Cmd+Q"),
        ],
    )?;
    let file = Submenu::with_items("File", true, &[&item("open", "Open…", "Cmd+O"), &line(), &item("close", "Close Window", "Cmd+W")])?;
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[&Standard::undo(None), &Standard::redo(None), &line(), &Standard::cut(None), &Standard::copy(None), &Standard::paste(None), &Standard::select_all(None)],
    )?;
    let window = Submenu::with_items("Window", true, &[&Standard::minimize(None), &Standard::maximize(None), &Standard::fullscreen(None)])?;
    let menu = Menu::with_items(&[&app, &file, &edit, &window])?;
    menu.init_for_nsapp();
    // The menu lasts as long as the app.
    std::mem::forget(menu);
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let _ = proxy.send_event(match event.id().as_ref() {
            "quit" => UserEvent::Quit,
            "open" => UserEvent::Pick,
            "close" => UserEvent::CloseFocused,
            _ => return,
        });
    })));
    Ok(())
}
