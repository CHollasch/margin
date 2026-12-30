use super::own_folder;
use crate::window::Area;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use tao::event_loop::EventLoopWindowTarget;
use tao::monitor::MonitorHandle;
use tao::platform::windows::{IconExtWindows, MonitorHandleExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Theme, Window, WindowBuilder};
use webview2_com::ProcessFailedEventHandler;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

pub fn settings_folder() -> Option<PathBuf> {
    own_folder().or_else(|| Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Margin")))
}

pub fn web_data_folder() -> Option<PathBuf> {
    let base = own_folder().or_else(|| Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Margin")));
    Some(base?.join("WebView2"))
}

pub fn system_theme() -> Theme {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    match key.and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme")) {
        Ok(0) => Theme::Dark,
        _ => Theme::Light,
    }
}

/// The page draws the title bar.
pub fn frame(window: WindowBuilder) -> WindowBuilder {
    window.with_decorations(false).with_undecorated_shadow(true).with_window_icon(Icon::from_resource(1, None).ok())
}

/// The monitor without the taskbar.
pub fn work_area(monitor: &MonitorHandle) -> Area {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if unsafe { GetMonitorInfoW(HMONITOR(monitor.hmonitor() as *mut _), &mut info) }.as_bool() {
        let r = info.rcWork;
        return Area { x: r.left, y: r.top, width: r.right - r.left, height: r.bottom - r.top };
    }
    super::whole(monitor)
}

pub fn attach(webview: WebViewBuilder, window: &Window, crashed: impl Fn() + 'static) -> wry::Result<WebView> {
    let webview = webview.with_https_scheme(true).build(window)?;
    let handler = ProcessFailedEventHandler::create(Box::new(move |_, _| {
        crashed();
        Ok(())
    }));
    let mut token = 0;
    // If this cannot be attached, the overdue check in app.rs still catches a dead page.
    let _ = unsafe { webview.webview().add_ProcessFailed(&handler, &mut token) };
    Ok(webview)
}

pub fn show(window: &Window) {
    // Windows would spend a quarter of a second fading the window in.
    animate(window, false);
    window.set_visible(true);
    animate(window, true);
}

fn animate(window: &Window, on: bool) {
    let off = windows::core::BOOL::from(!on);
    unsafe {
        let hwnd = HWND(window.hwnd() as *mut _);
        let size = std::mem::size_of_val(&off) as u32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const off).cast(), size);
    }
}

pub fn has_windows<T>(_: &EventLoopWindowTarget<T>, _: bool) {}

/// Selects a file in Explorer.
pub fn reveal(path: &Path) -> io::Result<()> {
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn().map(drop)
}
