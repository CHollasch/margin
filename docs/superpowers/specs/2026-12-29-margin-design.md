# Margin: design

**Status:** approved in conversation, 2026-12-29. Items marked *(call)* were settled by Claude, not the user. Built the same day.

**Later the same day** the user asked for macOS and Linux, and for editing. Both were non-goals before.

## Intent
A native markdown viewer for Windows, macOS and Linux that is the default app for `.md` files. The user reads markdown
that Claude writes, comments on it in place, and Claude reads those comments and acts on them.

## Goals
- Opens almost instantly from a double-click.
- **Beautiful.** The user made this the condition for accepting the stack.
- Comment on any selected text; comments are saved to `<file>.md.comments` beside the file.
- The comments file is trivially readable by Claude, with no tool needed.
- Easy to extend: new features should not require reworking the foundations.

## Non-goals (for now)
Accounts, sync, formatted (WYSIWYG) editing.

## Anti-goals
- Changing the `.md` file other than by what the user types: no reformatting, no changed line endings or encoding, and no overwriting of changes made elsewhere.
- Ever losing a comment: not when its passage is deleted, nor when the comments file is hand-edited or malformed.
- Running scripts or loading remote pages from a document.

## Approaches
1. **Rust + WebView2, resident background process (chosen).** Hidden warm window makes opening fast; HTML
   makes typography and later features cheap. Costs idle memory.
2. **Fully native drawing.** Fast without a resident process, but selection, tables and every later feature
   cost far more.

## Design
### Parts
- `margin-core`: no UI or OS dependencies. Markdown to HTML with source positions, the comments format, anchoring, storage.
- `margin` (app): windows, single instance, file watching, Windows registration.
- `ui/`: HTML/CSS/JS embedded in the binary. Talks to the app only through typed, named messages.

### Process model
The first launch owns a named pipe and stays resident. Later launches pass their path over the pipe and exit.
A hidden, already-loaded window is kept ready; opening a file fills and shows it, then a new spare is made.
Closing a window leaves the process running. It starts hidden at login.

### Comments file
Readable markdown-like text:

    ## c1 · open · lines 42-44 · "Rollout"
    > we'll migrate all users at once
    Too risky, do this in stages.

Each comment also stores surrounding text so it can be found again after edits. If the passage is gone, the
comment is kept and flagged. The file starts with a short note explaining the format to its reader *(call)*.
When there are no comments left, the file is removed *(call)*.

### Interface
Document in a centred reading column, comments in a side margin aligned with their passages. Create, edit,
resolve, delete. Live reload when either file changes. Light and dark, following Windows *(call)*.

### Default app
Registers per user, without admin rights. Windows 11 requires the user to confirm the default once.

### Editing
A button in the title bar swaps the document for its source, in the same column, at the same place, with the
comments still beside it. It saves by itself *(call)*. The app merges each save with the file on disk, since
Claude may be changing it too, and asks only if the same lines were changed. Comments follow the exact edit, so
a passage can be completely reworded without losing its comment.

### Systems
Everything that differs is behind `platform.rs`, `instance.rs` and `install.rs`, which have one file per system
with the same functions. The page is shared, and each system's own web engine draws it.
