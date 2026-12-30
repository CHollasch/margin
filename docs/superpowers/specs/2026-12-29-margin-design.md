# Margin: design

**Status:** approved in conversation, 2026-12-29. Items marked *(call)* were settled by Claude, not the user. Built the same day.

## Intent
A native Windows markdown viewer that is the default app for `.md` files. The user reads markdown
that Claude writes, comments on it in place, and Claude reads those comments and acts on them.

## Goals
- Opens almost instantly from a double-click.
- **Beautiful.** The user made this the condition for accepting the stack.
- Comment on any selected text; comments are saved to `<file>.md.comments` beside the file.
- The comments file is trivially readable by Claude, with no tool needed.
- Easy to extend: new features should not require reworking the foundations.

## Non-goals (for now)
Editing markdown, accounts, sync, macOS/Linux builds.

## Anti-goals
- Ever modifying the `.md` file.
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
