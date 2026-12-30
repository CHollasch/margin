use super::own_folder;
use crate::window::Area;
use gtk::gio::prelude::*;
use gtk::glib::MainContext;
use gtk::prelude::*;
use gtk::{gio, ButtonsType, FileChooserAction, FileChooserNative, FileFilter, MessageDialog, MessageType, ResponseType};
use std::cell::Cell;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use tao::event_loop::EventLoopWindowTarget;
use tao::monitor::MonitorHandle;
use tao::platform::unix::{MonitorHandleExtUnix, WindowExtUnix};
use tao::window::{Theme, Window, WindowBuilder};
use webkit2gtk::WebViewExt;
use wry::{WebView, WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix};

fn base(variable: &str, fallback: &str) -> Option<PathBuf> {
    let set = std::env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    set.or_else(|| Some(std::env::home_dir()?.join(fallback)))
}

pub fn settings_folder() -> Option<PathBuf> {
    own_folder().or_else(|| Some(base("XDG_CONFIG_HOME", ".config")?.join("margin")))
}

pub fn web_data_folder() -> Option<PathBuf> {
    own_folder().or_else(|| Some(base("XDG_CACHE_HOME", ".cache")?.join("margin"))).map(|p| p.join("webkit"))
}

/// The same place whether or not the caller's environment says where it is.
pub fn socket_folder() -> Option<PathBuf> {
    let user = std::fs::metadata("/proc/self").ok()?.uid();
    let shared = PathBuf::from(format!("/run/user/{user}"));
    own_folder().or_else(|| shared.is_dir().then_some(shared)).or_else(settings_folder)
}

pub fn system_theme() -> Theme {
    const INTERFACE: &str = "org.gnome.desktop.interface";
    let known = gio::SettingsSchemaSource::default().and_then(|s| s.lookup(INTERFACE, true)).is_some_and(|s| s.has_key("color-scheme"));
    let chosen = if known { gio::Settings::new(INTERFACE).string("color-scheme").to_string() } else { String::new() };
    let gtk_dark = || {
        gtk::Settings::default().is_some_and(|s| {
            s.is_gtk_application_prefer_dark_theme() || s.gtk_theme_name().is_some_and(|n| n.to_lowercase().ends_with("dark"))
        })
    };
    match chosen.as_str() {
        "prefer-dark" => Theme::Dark,
        "prefer-light" => Theme::Light,
        _ if gtk_dark() => Theme::Dark,
        _ => Theme::Light,
    }
}

/// The page draws the title bar.
pub fn frame(window: WindowBuilder) -> WindowBuilder {
    gtk::Window::set_default_icon_name("margin");
    window.with_decorations(false)
}

/// The monitor without panels and docks.
pub fn work_area(monitor: &MonitorHandle) -> Area {
    let (r, scale) = (monitor.gdk_monitor().workarea(), monitor.gdk_monitor().scale_factor());
    // Some desktops don't say.
    if r.width() <= 0 || r.height() <= 0 {
        return super::whole(monitor);
    }
    Area { x: r.x() * scale, y: r.y() * scale, width: r.width() * scale, height: r.height() * scale }
}

pub fn attach(webview: WebViewBuilder, window: &Window, crashed: impl Fn() + 'static) -> wry::Result<WebView> {
    // Inside the window's own box, which works on Wayland as well as X11.
    let webview = webview.build_gtk(window.default_vbox().expect("tao windows have a box"))?;
    webview.webview().connect_web_process_terminated(move |_, _| crashed());
    Ok(webview)
}

pub fn show(window: &Window) {
    window.set_visible(true);
}

pub fn has_windows<T>(_: &EventLoopWindowTarget<T>, _: bool) {}

/// Selects a file in the file manager, or opens its folder if the file manager can't do that.
pub fn reveal(path: &Path) -> io::Result<()> {
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let files = vec![gio::File::for_path(&path).uri().to_string()];
        let shown = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).and_then(|bus| {
            bus.call_sync(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1",
                "ShowItems",
                Some(&(files, "").to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                5000,
                gio::Cancellable::NONE,
            )
        });
        if shown.is_err() {
            let _ = open::that_detached(path.parent().unwrap_or(&path));
        }
    });
    Ok(())
}

fn dialog(message: String, buttons: ButtonsType, answered: impl FnOnce(bool) + Send + 'static) {
    // GTK only works on the main thread.
    MainContext::default().invoke(move || {
        let dialog = MessageDialog::builder().title("Margin").text(message).message_type(MessageType::Other).buttons(buttons).build();
        let answered = Cell::new(Some(answered));
        dialog.connect_response(move |dialog, response| {
            dialog.close();
            if let Some(answered) = answered.take() {
                answered(response == ResponseType::Yes);
            }
        });
        dialog.present();
    });
}

pub fn tell(message: &str) {
    dialog(message.into(), ButtonsType::Ok, |_| {});
}

/// Asks without holding anything up, and calls `yes` if that is the answer.
pub fn ask(question: &str, yes: impl FnOnce() + Send + 'static) {
    dialog(question.into(), ButtonsType::YesNo, |answer| {
        if answer {
            std::thread::spawn(yes);
        }
    });
}

pub fn pick_files(each: impl Fn(PathBuf) + Send + 'static) {
    MainContext::default().invoke(move || {
        let chooser = FileChooserNative::new(Some("Open"), gtk::Window::NONE, FileChooserAction::Open, None, None);
        chooser.set_select_multiple(true);
        let filter = |name: &str, patterns: &[String]| {
            let filter = FileFilter::new();
            filter.set_name(Some(name));
            patterns.iter().for_each(|p| filter.add_pattern(p));
            filter
        };
        chooser.add_filter(filter("Markdown", &crate::window::MARKDOWN.map(|m| format!("*.{m}"))));
        chooser.add_filter(filter("All files", &["*".into()]));
        if chooser.run() == ResponseType::Accept {
            chooser.filenames().into_iter().for_each(each);
        }
    });
}
