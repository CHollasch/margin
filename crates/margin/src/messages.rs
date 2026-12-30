//! Everything the page and the app can say to each other. New features start here.

use margin_core::{Comment, Status};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiRequest {
    /// The page has loaded and can receive events.
    Ready,
    /// A document has been laid out, so the window can be shown.
    Painted,
    OpenLink { href: String },
    PickFile,
    Window { action: String },
    ToggleTheme,
    /// WebView2 zooms and prints by itself. On other systems the page has to ask.
    Zoom { factor: f64 },
    Print,
    /// The user began a comment. `rev` says which version of the document the offsets refer to.
    StartDraft { start: u32, end: u32, rev: u32 },
    CancelDraft,
    SaveDraft { body: String },
    EditComment { id: u32, body: String },
    SetStatus { id: u32, status: Status },
    DeleteComment { id: u32 },
    UndoDelete,
    StartEdit,
    /// The whole text, with `\n` line endings. `rev` is the last version the page took in, so that
    /// changes made elsewhere since then can be merged. `force` replaces them instead.
    SaveEdit { text: String, rev: u32, force: bool },
    StopEdit,
    /// The answer to `Closing` when something isn't saved.
    StayOpen,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AppEvent {
    Document { rev: u32, name: String, folder: String, html: String, comments: Vec<UiComment>, draft: Option<UiComment> },
    Comments { comments: Vec<UiComment> },
    Theme { theme: &'static str },
    WindowState { maximized: bool },
    /// The draft or edit was written to disk, so its text box can close.
    Saved { id: u32 },
    Missing { missing: bool },
    /// The text to edit, at the start and whenever the file changes. `crlf` tells the page that its
    /// offsets are not the document's.
    EditText { rev: u32, text: String, crlf: bool },
    /// Answers every `SaveEdit` that worked. `text` is there if it is not what the page sent.
    EditSaved { rev: u32, text: Option<String> },
    /// The file couldn't be written. `Error` says why.
    EditFailed,
    /// The same lines were changed elsewhere, so nothing was saved.
    EditConflict,
    /// Save what is left and close, or say `StayOpen`.
    Closing,
    Error { message: String },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UiComment {
    pub id: u32,
    pub status: Status,
    pub quote: String,
    pub body: String,
    pub created: String,
    /// `found`, `changed` or `lost`.
    pub state: &'static str,
    /// UTF-16 offsets into the source. Zero when lost.
    pub start: u32,
    pub end: u32,
}

impl UiComment {
    pub fn new(c: &Comment, state: &'static str, start: u32, end: u32) -> Self {
        Self {
            id: c.id,
            status: c.status,
            quote: c.quote.clone(),
            body: c.body.clone(),
            created: c.meta.created.clone(),
            state,
            start,
            end,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_match_what_the_page_sends() {
        for (json, expected) in [
            (r#"{"type":"ready"}"#, UiRequest::Ready),
            (r#"{"type":"startDraft","start":1,"end":4,"rev":2}"#, UiRequest::StartDraft { start: 1, end: 4, rev: 2 }),
            (r#"{"type":"setStatus","id":3,"status":"resolved"}"#, UiRequest::SetStatus { id: 3, status: Status::Resolved }),
            (r#"{"type":"openLink","href":"a.md"}"#, UiRequest::OpenLink { href: "a.md".into() }),
        ] {
            assert_eq!(serde_json::from_str::<UiRequest>(json).unwrap(), expected);
        }
    }
}
