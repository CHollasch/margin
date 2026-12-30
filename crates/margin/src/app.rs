//! The running app: which documents are open, and what happens when the page, the disk or
//! another launch asks for something.

use crate::instance::{Message, Server};
use crate::messages::{AppEvent, UiComment, UiRequest};
use crate::protocol::{resolve, IMAGE_BASE};
use crate::settings::{Settings, ThemeChoice};
use crate::watch::Watcher;
use crate::window::{is_markdown, theme_name, web_data_folder, View};
use margin_core::{decode, locate, render, Anchor, Comment, RenderOptions, Store, Utf16Map};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::window::Theme;
use time::format_description::well_known::Rfc3339;
use wry::WebContext;

pub enum UserEvent {
    Open(PathBuf),
    Pick,
    Quit,
    /// A file next to an open document changed.
    Changed(PathBuf),
    Ui(u32, UiRequest),
    MakeSpare,
    /// The process behind a page died.
    Crashed(u32),
    /// Time by which a window should have appeared.
    Overdue(u32),
}

struct Doc {
    path: PathBuf,
    source: String,
    /// Counts versions of `source`, so the page's offsets can be matched to one.
    rev: u32,
    store: Store,
    /// A comment being written. Kept here so it can follow its passage through a reload.
    draft: Option<Comment>,
    deleted: Option<Comment>,
    missing: bool,
    /// What the page was last told, to avoid repeating it.
    sent: Vec<UiComment>,
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    context: WebContext,
    settings: Settings,
    system_theme: Theme,
    watcher: Watcher,
    views: BTreeMap<u32, (View, Doc)>,
    /// A hidden, fully loaded window. This is what makes opening instant.
    spare: Option<(u32, View)>,
    next_id: u32,
    retried: bool,
}

type Target = EventLoopWindowTarget<UserEvent>;

pub fn run(server: Server, first: Message) {
    let event_loop: EventLoop<UserEvent> = EventLoopBuilder::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let forward = proxy.clone();
    let post = move |message| {
        let _ = forward.send_event(match message {
            Message::Open(path) => UserEvent::Open(path),
            Message::Pick => UserEvent::Pick,
            Message::Wake => UserEvent::MakeSpare,
            Message::Quit => UserEvent::Quit,
        });
    };
    post(first);
    server.listen(post);
    std::thread::spawn(margin_core::render::warm);

    let changes = proxy.clone();
    let mut app = App {
        context: WebContext::new(web_data_folder()),
        settings: Settings::load(),
        system_theme: Theme::Light,
        watcher: Watcher::new(move |path| drop(changes.send_event(UserEvent::Changed(path)))),
        views: BTreeMap::new(),
        spare: None,
        next_id: 1,
        retried: false,
        proxy,
    };
    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => app.system_theme = read_system_theme(),
            Event::UserEvent(UserEvent::Quit) => {
                app.remember_window(None);
                app.views.clear();
                app.spare = None;
                *flow = ControlFlow::Exit;
            }
            Event::UserEvent(event) => app.handle(event, target),
            Event::WindowEvent { window_id, event, .. } => {
                let id = app.views.iter().find(|(_, (v, _))| v.window.id() == window_id).map(|(id, _)| *id);
                match (event, id) {
                    (WindowEvent::CloseRequested, Some(id)) => app.close(id),
                    (WindowEvent::Resized(_), Some(id)) => {
                        let view = &app.views[&id].0;
                        view.send(&AppEvent::WindowState { maximized: view.window.is_maximized() });
                    }
                    (WindowEvent::ThemeChanged(_), _) => {
                        app.system_theme = read_system_theme();
                        app.apply_theme();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    });
}

fn read_system_theme() -> Theme {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    match key.and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme")) {
        Ok(0) => Theme::Dark,
        _ => Theme::Light,
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

impl App {
    fn theme(&self) -> Theme {
        match self.settings.theme {
            ThemeChoice::System => self.system_theme,
            ThemeChoice::Light => Theme::Light,
            ThemeChoice::Dark => Theme::Dark,
        }
    }

    fn apply_theme(&self) {
        let theme = self.theme();
        self.views.values().map(|(v, _)| v).chain(self.spare.iter().map(|(_, v)| v)).for_each(|v| v.set_theme(theme));
    }

    fn later(&self, delay: Duration, event: UserEvent) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let _ = proxy.send_event(event);
        });
    }

    fn handle(&mut self, event: UserEvent, target: &Target) {
        match event {
            UserEvent::Open(path) => self.open(path, target),
            UserEvent::Pick => self.pick(),
            UserEvent::Changed(path) => self.changed(&path),
            UserEvent::Ui(id, request) => self.request(id, request),
            UserEvent::MakeSpare => {
                if self.spare.is_none() {
                    self.spare = self.new_view(target);
                }
            }
            UserEvent::Crashed(id) => match self.views.get_mut(&id) {
                Some((view, _)) => view.reload(),
                None if self.spare.as_ref().is_some_and(|(spare, _)| *spare == id) => {
                    self.spare = None;
                    // A pause, so that a machine where pages always crash is not kept busy.
                    self.later(Duration::from_millis(500), UserEvent::MakeSpare);
                }
                None => {}
            },
            UserEvent::Overdue(id) => self.overdue(id, target),
            UserEvent::Quit => {}
        }
    }

    fn new_view(&mut self, target: &Target) -> Option<(u32, View)> {
        let id = self.next_id;
        self.next_id += 1;
        let theme = self.theme();
        match View::new(id, target, &self.proxy, &mut self.context, &self.settings, theme) {
            Ok(view) => Some((id, view)),
            Err(e) => {
                tell(&format!("Margin couldn't open a window.\n\n{e}"));
                None
            }
        }
    }

    fn pick(&self) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new().add_filter("Markdown", &["md", "markdown", "mdown", "mkd"]).add_filter("All files", &["*"]).pick_files();
            for file in files.unwrap_or_default() {
                let _ = proxy.send_event(UserEvent::Open(file));
            }
        });
    }

    fn open(&mut self, path: PathBuf, target: &Target) {
        if let Some((view, _)) = self.views.values().find(|(_, d)| same_path(&d.path, &path)) {
            if view.shown {
                view.focus();
            }
            return;
        }
        let source = match std::fs::read(&path) {
            Ok(bytes) => decode(&bytes),
            Err(e) => {
                let message = format!("Margin couldn't open {}.\n\n{e}", path.display());
                std::thread::spawn(move || tell(&message));
                self.later(Duration::ZERO, UserEvent::MakeSpare);
                return;
            }
        };
        let doc = Doc { store: Store::new(&path), path, source, rev: 1, draft: None, deleted: None, missing: false, sent: Vec::new() };
        self.watcher.add(folder_of(&doc.path));
        self.retried = false;
        self.show_in_window(doc, target);
    }

    fn show_in_window(&mut self, doc: Doc, target: &Target) {
        let Some((id, view)) = self.spare.take().or_else(|| self.new_view(target)) else {
            self.watcher.remove(folder_of(&doc.path));
            return;
        };
        *view.folder.lock().unwrap() = Some(folder_of(&doc.path).to_path_buf());
        view.window.set_title(&format!("{} - Margin", file_name(&doc.path)));
        let taken: Vec<_> = self.views.values().filter_map(|(v, _)| v.window.outer_position().ok()).collect();
        view.place(&self.settings, &taken);
        let ready = view.ready;
        self.views.insert(id, (view, doc));
        if ready {
            self.send_document(id);
        }
        self.later(Duration::from_secs(4), UserEvent::Overdue(id));
    }

    /// A spare window can die while it waits, for example if its renderer was killed.
    fn overdue(&mut self, id: u32, target: &Target) {
        if self.views.get(&id).is_none_or(|(v, _)| v.shown) {
            return;
        }
        if self.retried {
            self.views.get_mut(&id).unwrap().0.show();
        } else if let Some((_, doc)) = self.views.remove(&id) {
            self.retried = true;
            self.spare = None;
            self.show_in_window(doc, target);
        }
    }

    fn close(&mut self, id: u32) {
        self.remember_window(Some(id));
        if let Some((_, doc)) = self.views.remove(&id) {
            self.watcher.remove(folder_of(&doc.path));
        }
    }

    fn remember_window(&mut self, id: Option<u32>) {
        let view = id.and_then(|id| self.views.get(&id)).or_else(|| self.views.values().last());
        let Some((View { window, shown: true, .. }, _)) = view else { return };
        if window.is_minimized() {
            return;
        }
        self.settings.maximized = window.is_maximized();
        if !self.settings.maximized {
            let size = window.inner_size().to_logical::<f64>(window.scale_factor());
            (self.settings.width, self.settings.height) = (size.width, size.height);
            self.settings.position = window.outer_position().ok().map(|p| (p.x, p.y));
        }
        self.settings.save();
    }

    fn send_document(&mut self, id: u32) {
        let Some((view, doc)) = self.views.get_mut(&id) else { return };
        let html = render(&doc.source, &RenderOptions { image_base: Some(IMAGE_BASE.into()) }).html;
        let (comments, error) = match doc.comments() {
            Ok(c) => (c, None),
            Err(e) => (Vec::new(), Some(e)),
        };
        doc.sent = comments.clone();
        view.send(&AppEvent::Document {
            rev: doc.rev,
            name: file_name(&doc.path),
            folder: short_folder(folder_of(&doc.path)),
            html,
            comments,
            draft: doc.draft.as_ref().map(|d| place_comments(&doc.source, std::slice::from_ref(d)).remove(0)),
        });
        view.send(&AppEvent::WindowState { maximized: view.window.is_maximized() });
        if let Some(e) = error {
            view.send(&AppEvent::Error { message: e.to_string() });
        }
    }

    fn send_comments(&mut self, id: u32) {
        let Some((view, doc)) = self.views.get_mut(&id) else { return };
        match doc.comments() {
            Ok(comments) if comments == doc.sent => {}
            Ok(comments) => {
                doc.sent = comments.clone();
                view.send(&AppEvent::Comments { comments });
            }
            Err(e) => view.send(&AppEvent::Error { message: e.to_string() }),
        }
    }

    fn changed(&mut self, path: &Path) {
        let ids: Vec<u32> = self.views.keys().copied().collect();
        for id in ids {
            let (view, doc) = self.views.get_mut(&id).unwrap();
            if same_path(path, doc.store.path()) {
                if view.ready {
                    self.send_comments(id);
                }
            } else if same_path(path, &doc.path) {
                let read = std::fs::read(&doc.path);
                let missing = read.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
                if missing != doc.missing {
                    doc.missing = missing;
                    view.send(&AppEvent::Missing { missing });
                }
                match read.map(|bytes| decode(&bytes)) {
                    Ok(source) if source != doc.source => {
                        doc.source = source;
                        doc.rev += 1;
                        if view.ready {
                            self.send_document(id);
                        }
                    }
                    Ok(_) => {}
                    // Still being written. Look again shortly.
                    Err(e) if e.kind() != io::ErrorKind::NotFound => {
                        self.later(Duration::from_millis(200), UserEvent::Changed(path.to_path_buf()));
                    }
                    Err(_) => {}
                }
            }
        }
    }

    fn request(&mut self, id: u32, request: UiRequest) {
        if let Some((spare, view)) = &mut self.spare {
            if *spare == id {
                if request == UiRequest::Ready {
                    view.ready = true;
                    let theme = theme_name(self.theme());
                    self.spare.as_ref().unwrap().1.send(&AppEvent::Theme { theme });
                }
                return;
            }
        }
        let Some((view, doc)) = self.views.get_mut(&id) else { return };
        let result = match request {
            UiRequest::Ready => {
                view.ready = true;
                let theme = theme_name(self.theme());
                self.views[&id].0.send(&AppEvent::Theme { theme });
                self.send_document(id);
                return;
            }
            UiRequest::Painted => {
                if !view.shown {
                    view.show();
                    self.later(Duration::from_millis(400), UserEvent::MakeSpare);
                }
                return;
            }
            UiRequest::Window { action } if action == "close" => return self.close(id),
            UiRequest::Window { action } => return view.act(&action),
            UiRequest::PickFile => return self.pick(),
            UiRequest::ToggleTheme => {
                let to = if self.theme() == Theme::Dark { Theme::Light } else { Theme::Dark };
                // Choosing what Windows already uses means following Windows again.
                self.settings.theme = match to {
                    t if t == self.system_theme => ThemeChoice::System,
                    Theme::Dark => ThemeChoice::Dark,
                    _ => ThemeChoice::Light,
                };
                self.settings.save();
                return self.apply_theme();
            }
            UiRequest::OpenLink { href } => open_link(&href, &doc.path, &self.proxy),
            UiRequest::StartDraft { start, end, rev } => {
                if rev != doc.rev {
                    view.send(&AppEvent::Error { message: "The file changed just then. Select the text again.".into() });
                    return self.send_document(id);
                }
                let map = Utf16Map::new(&doc.source);
                let (start, end) = (map.to_byte(start), map.to_byte(end));
                doc.draft = (start < end).then(|| Comment::on(&doc.source, start..end)).flatten();
                return;
            }
            UiRequest::CancelDraft => {
                doc.draft = None;
                return;
            }
            UiRequest::SaveDraft { body } => match doc.draft.clone() {
                Some(mut comment) => {
                    comment.body = body;
                    comment.meta.created = now();
                    doc.store.insert(&doc.source, comment).map(|new| {
                        doc.draft = None;
                        view.send(&AppEvent::Saved { id: new });
                    })
                }
                None => Err(io::Error::other("That selection can't be commented on.")),
            },
            UiRequest::EditComment { id: comment, body } => doc
                .store
                .edit(&doc.source, comment, &body)
                .map(|()| view.send(&AppEvent::Saved { id: comment })),
            UiRequest::SetStatus { id: comment, status } => doc.store.set_status(&doc.source, comment, status),
            UiRequest::DeleteComment { id: comment } => {
                doc.store.delete(&doc.source, comment).map(|removed| doc.deleted = Some(removed))
            }
            UiRequest::UndoDelete => match doc.deleted.take() {
                Some(comment) => doc.store.insert(&doc.source, comment.clone()).map(drop).inspect_err(|_| doc.deleted = Some(comment)),
                None => Ok(()),
            },
        };
        if let Err(e) = result {
            view.send(&AppEvent::Error { message: e.to_string() });
        }
        self.send_comments(id);
    }
}

impl Doc {
    fn comments(&self) -> io::Result<Vec<UiComment>> {
        Ok(place_comments(&self.source, &self.store.load()?.comments))
    }
}

fn place_comments(source: &str, comments: &[Comment]) -> Vec<UiComment> {
    let map = Utf16Map::new(source);
    comments
        .iter()
        .map(|c| match locate(source, c) {
            Anchor::Found(r) => UiComment::new(c, "found", map.to_utf16(r.start), map.to_utf16(r.end)),
            Anchor::Changed(r) => UiComment::new(c, "changed", map.to_utf16(r.start), map.to_utf16(r.end)),
            Anchor::Lost => UiComment::new(c, "lost", 0, 0),
        })
        .collect()
}

/// Web links go to the browser and markdown opens here. Anything else is only shown in
/// Explorer, because a document should not be able to start a program with one click.
fn open_link(href: &str, doc: &Path, proxy: &EventLoopProxy<UserEvent>) -> io::Result<()> {
    let lower = href.to_ascii_lowercase();
    if ["http://", "https://", "mailto:"].iter().any(|s| lower.starts_with(s)) {
        return open::that_detached(href);
    }
    let path = resolve(folder_of(doc), href).filter(|p| p.exists());
    let Some(path) = path else {
        return Err(io::Error::other(format!("Couldn't find {href}")));
    };
    if path.is_file() && is_markdown(&path) {
        let _ = proxy.send_event(UserEvent::Open(path));
        return Ok(());
    }
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn().map(drop)
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// The user's own folder is written as `~`, which leaves room for the part that matters.
fn short_folder(folder: &Path) -> String {
    match std::env::var_os("USERPROFILE").and_then(|home| folder.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!(r"~\{}", rest.display()),
        None => folder.display().to_string(),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn now() -> String {
    time::OffsetDateTime::now_utc().replace_nanosecond(0).ok().and_then(|t| t.format(&Rfc3339).ok()).unwrap_or_default()
}

pub fn tell(message: &str) {
    rfd::MessageDialog::new().set_title("Margin").set_description(message).show();
}
