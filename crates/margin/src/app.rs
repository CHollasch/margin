//! The running app: which documents are open, and what happens when the page, the disk or
//! another launch asks for something.

use crate::install;
use crate::instance::{Message, Server};
use crate::messages::{AppEvent, UiComment, UiRequest};
use crate::platform::{self, system_theme, tell};
use crate::protocol::{resolve, Folders, IMAGE_BASE};
use crate::settings::{Settings, ThemeChoice};
use crate::watch::Watcher;
use crate::window::{is_markdown, theme_name, View};
use margin_core::edit::{apply, merge, plain, Encoding};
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
    /// Ask for a file unless one has been opened by now.
    #[cfg(target_os = "macos")]
    PickIfIdle,
    #[cfg(target_os = "macos")]
    CloseFocused,
    #[cfg(feature = "drive")]
    Drive(crate::drive::Command),
    Quit,
    /// A file next to an open document changed.
    Changed(PathBuf),
    Ui(u32, UiRequest),
    MakeSpare,
    /// The process behind a page died.
    Crashed(u32),
    /// Time by which a window should have appeared.
    Overdue(u32),
    /// A page that was asked to save and close has had long enough.
    ForceClose(u32),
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
    editing: Option<Editing>,
    /// What the page was last told, to avoid repeating it.
    sent: Vec<UiComment>,
}

/// The text the page is editing. Both use plain line endings.
struct Editing {
    /// What the page's text was last known to be based on.
    base: String,
    /// A newer version sent to the page, which it may not have taken in yet.
    offered: Option<(u32, String)>,
    closing: bool,
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    context: WebContext,
    folders: Folders,
    settings: Settings,
    system_theme: Theme,
    watcher: Watcher,
    views: BTreeMap<u32, (View, Doc)>,
    /// A hidden, fully loaded window. This is what makes opening instant.
    spare: Option<(u32, View)>,
    next_id: u32,
    retried: bool,
    /// Offer to become the default once there is a window to ask from.
    offer: bool,
    /// Waiting for pages to save.
    quitting: bool,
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
    // The Finder starts the app first and says which file it is for a moment later.
    #[cfg(target_os = "macos")]
    if first == Message::Pick {
        let proxy = proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            let _ = proxy.send_event(UserEvent::PickIfIdle);
        });
    } else {
        post(first);
    }
    #[cfg(not(target_os = "macos"))]
    post(first);
    #[cfg(feature = "drive")]
    crate::drive::listen(proxy.clone());
    server.listen(post);
    std::thread::spawn(margin_core::render::warm);

    let changes = proxy.clone();
    let mut settings = Settings::load();
    let offer = install::first_run(&mut settings);
    let mut app = App {
        folders: Folders::default(),
        context: WebContext::new(platform::web_data_folder()),
        settings,
        system_theme: Theme::Light,
        watcher: Watcher::new(move |path| drop(changes.send_event(UserEvent::Changed(path)))),
        views: BTreeMap::new(),
        spare: None,
        next_id: 1,
        retried: false,
        offer,
        quitting: false,
        proxy,
    };
    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                app.system_theme = system_theme();
                platform::has_windows(target, false);
                #[cfg(target_os = "macos")]
                let _ = platform::add_menu(app.proxy.clone());
            }
            #[cfg(target_os = "macos")]
            Event::Opened { urls } => urls.iter().filter_map(|u| u.to_file_path().ok()).for_each(|p| app.open(p, target)),
            #[cfg(target_os = "macos")]
            Event::Reopen { has_visible_windows: false, .. } => app.pick(),
            Event::UserEvent(UserEvent::Quit) => {
                app.remember_window(None);
                app.quitting = true;
                app.views.keys().copied().collect::<Vec<_>>().into_iter().for_each(|id| app.ask_to_close(id, target));
            }
            Event::UserEvent(event) => app.handle(event, target),
            Event::WindowEvent { window_id, event, .. } => {
                let id = app.views.iter().find(|(_, (v, _))| v.window.id() == window_id).map(|(id, _)| *id);
                match (event, id) {
                    (WindowEvent::CloseRequested, Some(id)) => app.ask_to_close(id, target),
                    (WindowEvent::Resized(_), Some(id)) => {
                        let view = &app.views[&id].0;
                        view.send(&AppEvent::WindowState { maximized: view.window.is_maximized() });
                    }
                    (WindowEvent::ThemeChanged(theme), _) => {
                        // On Windows the event is about the window, not the setting for apps.
                        app.system_theme = if cfg!(windows) { system_theme() } else { theme };
                        app.apply_theme();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if app.quitting && app.views.is_empty() {
            app.spare = None;
            *flow = ControlFlow::Exit;
        }
    });
}

/// Whether two paths name the same file, even if one goes through a link. macOS reports changes
/// by a folder's real path, whatever path was used to open it.
fn same_path(a: &Path, b: &Path) -> bool {
    let text = |p: &Path| p.as_os_str().to_string_lossy().into_owned();
    let same = |a: &Path, b: &Path| if cfg!(target_os = "linux") { a == b } else { text(a).to_lowercase() == text(b).to_lowercase() };
    let (Some(name_a), Some(name_b)) = (a.file_name(), b.file_name()) else { return same(a, b) };
    if !same(Path::new(name_a), Path::new(name_b)) {
        return false;
    }
    same(a, b) || matches!((folder_of(a).canonicalize(), folder_of(b).canonicalize()), (Ok(a), Ok(b)) if a == b)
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
            #[cfg(target_os = "macos")]
            UserEvent::PickIfIdle => {
                if self.views.is_empty() {
                    self.pick();
                }
            }
            #[cfg(target_os = "macos")]
            UserEvent::CloseFocused => {
                if let Some(id) = self.views.iter().find(|(_, (v, _))| v.window.is_focused()).map(|(id, _)| *id) {
                    self.ask_to_close(id, target);
                }
            }
            #[cfg(feature = "drive")]
            UserEvent::Drive(command) => {
                let views = self.views.iter().map(|(id, (v, d))| (*id, file_name(&d.path), v));
                command.run(views.chain(self.spare.iter().map(|(id, v)| (*id, String::new(), v))).collect());
            }
            UserEvent::Changed(path) => self.changed(&path),
            UserEvent::Ui(id, request) => self.request(id, request, target),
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
            UserEvent::ForceClose(id) => {
                if self.views.get(&id).is_some_and(|(_, d)| d.editing.as_ref().is_some_and(|e| e.closing)) {
                    self.close(id, target);
                }
            }
            UserEvent::Quit => {}
        }
    }

    fn new_view(&mut self, target: &Target) -> Option<(u32, View)> {
        let id = self.next_id;
        self.next_id += 1;
        let theme = self.theme();
        match View::new(id, target, &self.proxy, &mut self.context, &self.folders, &self.settings, theme) {
            Ok(view) => Some((id, view)),
            Err(e) => {
                tell(&format!("Margin couldn't open a window.\n\n{e}"));
                None
            }
        }
    }

    fn pick(&self) {
        let proxy = self.proxy.clone();
        platform::pick_files(move |file| drop(proxy.send_event(UserEvent::Open(file))));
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
        let doc = Doc { store: Store::new(&path), path, source, rev: 1, draft: None, deleted: None, missing: false, editing: None, sent: Vec::new() };
        self.watcher.add(folder_of(&doc.path));
        self.retried = false;
        self.show_in_window(doc, target);
    }

    fn show_in_window(&mut self, doc: Doc, target: &Target) {
        let Some((id, view)) = self.spare.take().or_else(|| self.new_view(target)) else {
            self.watcher.remove(folder_of(&doc.path));
            return;
        };
        view.set_folder(folder_of(&doc.path));
        view.window.set_title(&format!("{} - Margin", file_name(&doc.path)));
        let taken: Vec<_> = self.views.values().filter_map(|(v, _)| v.window.outer_position().ok()).collect();
        view.place(&self.settings, &taken);
        let ready = view.ready;
        self.views.insert(id, (view, doc));
        if ready {
            self.send_document(id);
        }
        // The files may have changed between being read and being watched.
        let doc = &self.views[&id].1;
        for path in [doc.path.clone(), doc.store.path().to_path_buf()] {
            self.later(Duration::from_millis(600), UserEvent::Changed(path));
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

    /// Closes a window, first giving its page a chance to save what was just typed.
    fn ask_to_close(&mut self, id: u32, target: &Target) {
        let Some((view, doc)) = self.views.get_mut(&id) else { return };
        let Some(editing) = &mut doc.editing else { return self.close(id, target) };
        editing.closing = true;
        view.send(&AppEvent::Closing);
        self.later(Duration::from_secs(2), UserEvent::ForceClose(id));
    }

    fn close(&mut self, id: u32, target: &Target) {
        self.remember_window(Some(id));
        if let Some((_, doc)) = self.views.remove(&id) {
            self.watcher.remove(folder_of(&doc.path));
        }
        if self.views.is_empty() {
            platform::has_windows(target, false);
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
                        if let Some(editing) = &mut doc.editing {
                            let text = plain(&doc.source);
                            editing.offered = Some((doc.rev, text.clone()));
                            view.send(&AppEvent::EditText { rev: doc.rev, text, crlf: doc.source.contains('\r') });
                            self.send_comments(id);
                        } else if view.ready {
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

    fn request(&mut self, id: u32, request: UiRequest, target: &Target) {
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
                doc.editing = None;
                let theme = theme_name(self.theme());
                self.views[&id].0.send(&AppEvent::Theme { theme });
                self.send_document(id);
                return;
            }
            UiRequest::Painted => {
                if !view.shown {
                    platform::has_windows(target, true);
                    view.show();
                    if std::mem::take(&mut self.offer) {
                        self.settings.offered = true;
                        self.settings.save();
                        platform::ask("Open markdown files with Margin from now on?", || {
                            if let Err(e) = install::make_default() {
                                tell(&e.to_string());
                            }
                        });
                    }
                    self.later(Duration::from_millis(400), UserEvent::MakeSpare);
                }
                return;
            }
            UiRequest::Window { action } if action == "close" => return self.close(id, target),
            UiRequest::Window { action } => return view.act(&action),
            UiRequest::PickFile => return self.pick(),
            UiRequest::Zoom { factor } => return view.zoom(factor.clamp(0.3, 4.0)),
            UiRequest::Print => return view.print(),
            UiRequest::ToggleTheme => {
                let to = if self.theme() == Theme::Dark { Theme::Light } else { Theme::Dark };
                // Choosing what the system already uses means following the system again.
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
            UiRequest::StartEdit => match std::fs::read(&doc.path).map(|bytes| Encoding::read(&bytes)) {
                Ok(Some((source, _))) => {
                    if source != doc.source {
                        doc.source = source;
                        doc.rev += 1;
                    }
                    let text = plain(&doc.source);
                    doc.editing = Some(Editing { base: text.clone(), offered: None, closing: false });
                    view.send(&AppEvent::EditText { rev: doc.rev, text, crlf: doc.source.contains('\r') });
                    Ok(())
                }
                Ok(None) => Err(io::Error::other("This file isn't valid Unicode text, so editing it here could damage it.")),
                Err(e) => Err(e),
            },
            UiRequest::SaveEdit { text, rev, force } => match doc.save(text, rev, force) {
                Ok(Some(event)) => {
                    view.send(&event);
                    Ok(())
                }
                Ok(None) => Ok(()),
                Err(e) => {
                    view.send(&AppEvent::EditFailed);
                    Err(e)
                }
            },
            UiRequest::StopEdit => {
                doc.editing = None;
                return self.send_document(id);
            }
            UiRequest::StayOpen => {
                if let Some(editing) = &mut doc.editing {
                    editing.closing = false;
                }
                self.quitting = false;
                return;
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
        let mut comments = place_comments(&self.source, &self.store.load()?.comments);
        if self.editing.is_some() && self.source.contains("\r\n") {
            // The page is showing plain text, where each pair counts once.
            let pairs: Vec<u32> = {
                let map = Utf16Map::new(&self.source);
                self.source.match_indices("\r\n").map(|(i, _)| map.to_utf16(i)).collect()
            };
            for c in &mut comments {
                c.start -= pairs.partition_point(|p| *p < c.start) as u32;
                c.end -= pairs.partition_point(|p| *p < c.end) as u32;
            }
        }
        Ok(comments)
    }

    /// Writes an edit made in the page, merged with whatever else has happened to the file.
    fn save(&mut self, text: String, rev: u32, force: bool) -> io::Result<Option<AppEvent>> {
        let Some(editing) = &mut self.editing else { return Ok(None) };
        if let Some((_, offered)) = editing.offered.take_if(|(offered, _)| *offered == rev) {
            editing.base = offered;
        }
        let (disk, encoding) = match std::fs::read(&self.path) {
            Ok(bytes) => Encoding::read(&bytes).ok_or_else(|| io::Error::other("The file is no longer valid Unicode text, so it was left untouched."))?,
            // Deleted or moved while it was being edited. What the user wrote matters more.
            Err(e) if e.kind() == io::ErrorKind::NotFound => (self.source.clone(), Encoding::Utf8),
            Err(e) => return Err(e),
        };
        let wanted = if force { Some(text.clone()) } else { merge(&editing.base, &text, &plain(&disk)) };
        let Some(wanted) = wanted else { return Ok(Some(AppEvent::EditConflict)) };
        let new = apply(&disk, &wanted);
        if new != disk || !self.path.exists() {
            std::fs::write(&self.path, encoding.write(&new))?;
        }
        if new != self.source {
            self.rev += 1;
        }
        // Not when the file was also changed elsewhere: then the change is not one splice.
        let followed = if disk == self.source { self.store.follow(&disk, &new) } else { Ok(()) };
        self.source = new;
        let different = (wanted != text).then_some(wanted);
        editing.offered = different.clone().map(|t| (self.rev, t));
        editing.base = text;
        followed.map(|()| Some(AppEvent::EditSaved { rev: self.rev, text: different }))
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
/// its folder, because a document should not be able to start a program with one click.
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
    platform::reveal(&path)
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// The user's own folder is written as `~`, which leaves room for the part that matters.
fn short_folder(folder: &Path) -> String {
    match std::env::home_dir().and_then(|home| folder.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => folder.display().to_string(),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn now() -> String {
    time::OffsetDateTime::now_utc().replace_nanosecond(0).ok().and_then(|t| t.format(&Rfc3339).ok()).unwrap_or_default()
}
