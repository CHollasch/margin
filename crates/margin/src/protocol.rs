//! Serves the embedded page, and images that sit beside the open document. Nothing else.

use include_dir::{include_dir, Dir};
use percent_encoding::percent_decode_str;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use wry::http::{Request, Response};

static UI: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../ui");

pub const HOME: &str = "https://margin.localhost/";
pub const IMAGE_BASE: &str = "https://margin.localhost/image?p=";

const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
    img-src 'self' https: http: data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// The open document's folder, shared with the page's request handler.
pub type Folder = Arc<Mutex<Option<PathBuf>>>;

pub fn respond(request: &Request<Vec<u8>>, folder: &Folder) -> Response<Cow<'static, [u8]>> {
    let found = match request.uri().path() {
        "/image" => {
            let query = request.uri().query().and_then(|q| q.strip_prefix("p=")).unwrap_or("");
            let folder = folder.lock().unwrap().clone();
            folder.and_then(|f| image_path(&f, query)).and_then(|(path, mime)| Some((mime, Cow::Owned(std::fs::read(path).ok()?))))
        }
        // The theme is part of the first bytes of the page, so the wrong one never shows.
        "/" => {
            let theme = if request.uri().query() == Some("dark") { "dark" } else { "light" };
            let page = UI.get_file("index.html").and_then(|f| f.contents_utf8());
            page.map(|p| ("text/html; charset=utf-8", Cow::Owned(p.replacen("<html", &format!("<html data-theme=\"{theme}\""), 1).into_bytes())))
        }
        path => {
            let name = &path[1..];
            UI.get_file(name).and_then(|f| Some((ui_mime(name)?, Cow::Borrowed(f.contents()))))
        }
    };
    let builder = Response::builder().header("X-Content-Type-Options", "nosniff");
    match found {
        Some((mime, body)) => builder.header("Content-Type", mime).header("Content-Security-Policy", POLICY).body(body),
        None => builder.status(404).body(Cow::Borrowed(&b""[..])),
    }
    .expect("valid response")
}

fn ui_mime(name: &str) -> Option<&'static str> {
    Some(match name.rsplit('.').next()? {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

/// Turns a relative link in a document into a path. Absolute and network paths are refused:
/// merely viewing a document must not make Windows contact another machine.
pub fn resolve(folder: &Path, link: &str) -> Option<PathBuf> {
    let link = link.split(['?', '#']).next()?;
    let link = percent_decode_str(link).decode_utf8().ok()?.replace('/', "\\");
    if link.is_empty() || link.starts_with('\\') || link.contains(':') {
        return None;
    }
    std::path::absolute(folder.join(link)).ok()
}

fn image_path(folder: &Path, link: &str) -> Option<(PathBuf, &'static str)> {
    let path = resolve(folder, link)?;
    let mime = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        _ => return None,
    };
    Some((path, mime))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_nearby_images_are_served() {
        let folder = Path::new(r"C:\docs\a");
        assert_eq!(image_path(folder, "../img/a%20b.PNG?raw=true"), Some((r"C:\docs\img\a b.PNG".into(), "image/png")));
        for bad in ["secret.txt", "//host/share/x.png", "%5C%5Chost%5Cshare%5Cx.png", "C:/x.png", "", "x"] {
            assert_eq!(image_path(folder, bad), None, "{bad}");
        }
    }

    #[test]
    fn every_page_file_has_a_type() {
        for file in UI.files() {
            assert!(ui_mime(file.path().to_str().unwrap()).is_some(), "{:?}", file.path());
        }
    }
}
