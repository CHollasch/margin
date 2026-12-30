//! Everything Margin knows about markdown and comments, with no UI or OS dependencies.

pub mod anchor;
pub mod comments;
mod highlight;
pub mod render;
pub mod store;
pub mod text;

pub use anchor::{describe, locate, Anchor, Passage};
pub use comments::{Comment, CommentFile, Meta, Status};
pub use render::{render, RenderOptions, Rendered};
pub use store::Store;
pub use text::{decode, Utf16Map};
