//! Reading and writing the comments file beside a markdown file.
//!
//! Every change re-reads the file first, so edits made elsewhere (by Claude, by hand) are kept.

use crate::anchor::{describe, locate, Anchor};
use crate::comments::{parse, trim_blank_lines, Comment, CommentFile, Status};
use crate::edit::{follow, splice};
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Store {
    path: PathBuf,
    name: String,
}

fn no_such_comment() -> io::Error {
    io::Error::new(ErrorKind::NotFound, "That comment is no longer in the comments file.")
}

impl Store {
    pub fn new(md: &Path) -> Self {
        let mut path: OsString = md.as_os_str().to_owned();
        path.push(".comments");
        let name = md.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Self { path: path.into(), name }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> io::Result<CommentFile> {
        match std::fs::read(&self.path) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(|text| parse(&text))
                .map_err(|_| io::Error::new(ErrorKind::InvalidData, "The comments file isn't valid UTF-8 text, so it was left untouched.")),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(CommentFile::default()),
            Err(e) => Err(e),
        }
    }

    /// Adds a comment, or puts back a deleted one. Id 0, or one already taken, gets a new id.
    pub fn insert(&self, source: &str, mut comment: Comment) -> io::Result<u32> {
        if comment.body.trim().is_empty() {
            return Err(io::Error::new(ErrorKind::InvalidInput, "A comment needs some text."));
        }
        comment.body = clean(&comment.body);
        self.change(source, |file| {
            if comment.id == 0 || file.comments.iter().any(|c| c.id == comment.id) {
                comment.id = file.next_id();
            }
            let i = file.comments.partition_point(|c| c.id < comment.id);
            file.comments.insert(i, comment);
            Ok(file.comments[i].id)
        })
    }

    pub fn edit(&self, source: &str, id: u32, body: &str) -> io::Result<()> {
        if body.trim().is_empty() {
            return Err(io::Error::new(ErrorKind::InvalidInput, "A comment needs some text."));
        }
        self.with(source, id, |c| c.body = clean(body))
    }

    pub fn set_status(&self, source: &str, id: u32, status: Status) -> io::Result<()> {
        self.with(source, id, |c| c.status = status)
    }

    /// Returns the removed comment so that it can be restored.
    pub fn delete(&self, source: &str, id: u32) -> io::Result<Comment> {
        self.change(source, |file| {
            let i = file.comments.iter().position(|c| c.id == id).ok_or_else(no_such_comment)?;
            Ok(file.comments.remove(i))
        })
    }

    /// Keeps comments on their passages through an edit made here. Because the exact change is
    /// known, a passage can be reworded completely, a letter at a time, without losing its comment.
    pub fn follow(&self, old: &str, new: &str) -> io::Result<()> {
        let change = splice(old, new);
        let mut file = self.load()?;
        let mut changed = false;
        for c in &mut file.comments {
            let (Anchor::Found(range) | Anchor::Changed(range)) = locate(old, c) else { continue };
            let Some(now) = follow(range.clone(), &change) else { continue };
            // Written only when it would otherwise be harder to find next time.
            if new[now.clone()] == old[range] && locate(new, c) == Anchor::Found(now.clone()) {
                continue;
            }
            if let Some(moved) = Comment::on(new, now) {
                (c.quote, c.lines, c.section) = (moved.quote, moved.lines, moved.section);
                c.meta.before = moved.meta.before;
                c.meta.after = moved.meta.after;
                c.meta.start = moved.meta.start;
                changed = true;
            }
        }
        if changed { self.write(&file.to_text(&self.name)) } else { Ok(()) }
    }

    fn with(&self, source: &str, id: u32, f: impl FnOnce(&mut Comment)) -> io::Result<()> {
        self.change(source, |file| {
            f(file.comments.iter_mut().find(|c| c.id == id).ok_or_else(no_such_comment)?);
            Ok(())
        })
    }

    fn change<T>(&self, source: &str, f: impl FnOnce(&mut CommentFile) -> io::Result<T>) -> io::Result<T> {
        let mut file = self.load()?;
        let result = f(&mut file)?;
        for c in &mut file.comments {
            if let Anchor::Found(range) = locate(source, c) {
                let p = describe(source, range);
                c.lines = p.lines;
                c.section = p.section;
                c.meta.before = p.before;
                c.meta.after = p.after;
                c.meta.start = p.range.start;
            }
        }
        if file.is_empty() {
            match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        } else {
            self.write(&file.to_text(&self.name))?;
        }
        Ok(result)
    }

    /// Writes beside the target and renames, so a crash cannot leave half a file.
    fn write(&self, text: &str) -> io::Result<()> {
        let mut temp = self.path.as_os_str().to_owned();
        temp.push(format!(".{}.tmp", std::process::id()));
        let temp = PathBuf::from(temp);
        std::fs::write(&temp, text)?;
        let mut tries = 0;
        loop {
            match std::fs::rename(&temp, &self.path) {
                Ok(()) => return Ok(()),
                // Another program may have the file open for a moment.
                Err(_) if tries < 10 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&temp);
                    return Err(e);
                }
            }
        }
    }
}

fn clean(body: &str) -> String {
    trim_blank_lines(&body.replace("\r\n", "\n")).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "# Plan\n\nWe do the first thing.\n\nThen we do the second thing.\n";

    fn setup() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(&dir.path().join("plan.md"));
        (dir, store)
    }

    fn add(store: &Store, text: &str) -> u32 {
        let i = DOC.find(text).unwrap();
        let mut c = Comment::on(DOC, i..i + text.len()).unwrap();
        c.body = "why?".into();
        store.insert(DOC, c).unwrap()
    }

    #[test]
    fn rereads_before_writing() {
        let (dir, store) = setup();
        add(&store, "first thing");
        assert!(dir.path().join("plan.md.comments").exists());
        let text = std::fs::read_to_string(store.path()).unwrap().replace("c1 · open", "c1 · resolved") + "Claude: done.\n";
        std::fs::write(store.path(), text).unwrap();
        assert_eq!(add(&store, "second thing"), 2);
        let file = store.load().unwrap();
        assert_eq!(file.comments[0].status, Status::Resolved);
        assert_eq!(file.comments[0].body, "why?\nClaude: done.");
        assert_eq!(file.comments[1].lines, (5, 5));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary files left");
    }

    #[test]
    fn line_numbers_follow_the_document() {
        let (_dir, store) = setup();
        add(&store, "second thing");
        store.edit(&format!("New intro.\n\n{DOC}"), 1, "still why?").unwrap();
        assert_eq!(store.load().unwrap().comments[0].lines, (7, 7));
    }

    #[test]
    fn comments_stay_through_a_complete_rewording() {
        let (_dir, store) = setup();
        add(&store, "first thing");
        add(&store, "second thing");
        let mut text = DOC.to_string();
        // Typed a letter at a time, then the old words deleted the same way.
        let at = DOC.find("irst thing").unwrap();
        for (i, letter) in "oundations".char_indices() {
            let mut next = text.clone();
            next.insert(at + i, letter);
            store.follow(&text, &next).unwrap();
            text = next;
        }
        for _ in 0.."irst thing".len() {
            let mut next = text.clone();
            next.remove(at + "oundations".len());
            store.follow(&text, &next).unwrap();
            text = next;
        }
        assert!(text.contains("We do the foundations."), "{text}");
        let file = store.load().unwrap();
        assert_eq!(file.comments[0].quote, "foundations");
        assert_eq!((file.comments[0].body.as_str(), file.comments[1].quote.as_str()), ("why?", "second thing"));
        assert!(matches!(locate(&text, &file.comments[0]), Anchor::Found(_)));

        store.follow(&text, &text.replace("foundations", "")).unwrap();
        assert_eq!(store.load().unwrap().comments[0].quote, "foundations", "kept when its passage is deleted");
    }

    #[test]
    fn delete_and_restore() {
        let (_dir, store) = setup();
        add(&store, "first thing");
        add(&store, "second thing");
        let before = store.load().unwrap();
        let removed = store.delete(DOC, 1).unwrap();
        store.insert(DOC, removed).unwrap();
        assert_eq!(store.load().unwrap(), before);
        assert_eq!(store.delete(DOC, 9).unwrap_err().kind(), ErrorKind::NotFound);
    }

    #[test]
    fn last_delete_removes_file_unless_it_holds_other_text() {
        let (_dir, store) = setup();
        add(&store, "first thing");
        store.delete(DOC, 1).unwrap();
        assert!(!store.path().exists());
        add(&store, "first thing");
        let text = std::fs::read_to_string(store.path()).unwrap().replace("## c1", "My own note.\n\n## c1");
        std::fs::write(store.path(), text).unwrap();
        store.delete(DOC, 1).unwrap();
        assert!(std::fs::read_to_string(store.path()).unwrap().contains("My own note."));
    }

    #[test]
    fn unreadable_file_is_not_overwritten() {
        let (_dir, store) = setup();
        std::fs::write(store.path(), b"\xFF\xFE\x00bad").unwrap();
        let mut c = Comment::on(DOC, 0..6).unwrap();
        c.body = "x".into();
        assert!(store.insert(DOC, c).is_err());
        assert_eq!(std::fs::read(store.path()).unwrap(), b"\xFF\xFE\x00bad");
    }
}
