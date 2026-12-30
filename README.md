# Margin

A fast markdown viewer for Windows. Select text to comment on it. Comments are saved beside the
document, in `plan.md.comments`, and the `.md` file is never changed.

## Use

| | |
|---|---|
| Comment | Select text, then click **Comment** or press `Ctrl+Alt+M` |
| Save, cancel | `Ctrl+Enter`, `Esc` |
| Next open comment | Click the count in the title bar |
| Open, close | `Ctrl+O` or drop a file on the window, `Ctrl+W` |
| Find, zoom, print | `Ctrl+F`, `Ctrl +/-`, `Ctrl+P` |

Documents and comments reload by themselves when the files change.

Margin stays running in the background so that files open at once. `margin --quit` stops it.

## Install

    cargo build --release
    target\release\margin.exe install

This copies the program to `%LOCALAPPDATA%\Programs\Margin`, starts it at login, and opens the
Windows page where you make it the default for `.md`. `margin uninstall` undoes it, apart from
settings and cached data in `%APPDATA%\Margin` and `%LOCALAPPDATA%\Margin`.

## Claude Code

Installing also adds a skill, `~/.claude/skills/margin`, that every Claude Code session on this PC loads. It
tells Claude to open documents you should read in Margin, and to check for your comments, act on them, reply
and mark them resolved. Edit it in `crates/margin/skill/SKILL.md`, then build and install again.

`margin show <file>` opens a file and returns at once, for use from scripts.

## The comments file

    ## c1 · open · lines 42-44 · "Rollout"
    > we'll migrate all users at once
    Too risky, do this in stages.
    Claude: Done, it's now three stages.
    <!-- margin {"before":"…","after":"…","start":1203,"created":"2026-12-29T09:14:00Z"} -->

- The quote is the exact markdown source, so it can be searched for.
- Set `open` to `resolved` when a comment is dealt with. Lines starting with `Claude:` show as replies.
- The last line helps Margin find the passage again after edits. It is optional.
- If a passage is reworded, its comment stays with it. If it is gone, the comment is kept and listed at
  the end of the document.
- Text Margin doesn't recognise is kept.

## Code

| | |
|---|---|
| `crates/margin-core` | Markdown to HTML with source positions, the comments format, finding passages again. No UI or Windows code. |
| `crates/margin` | Windows, single instance, file watching, install |
| `ui` | The page: plain HTML, CSS and JavaScript, built into the exe |

To add a feature that crosses the boundary, start in `crates/margin/src/messages.rs`, which lists every
message between the page and the app. `app.rs` handles requests; `on(...)` in `ui/main.js` handles events.

    cargo test --workspace      # core and app
    npm test                    # page logic
    cargo build --profile quick -p margin
    npm run test:window         # drives the real window; needs Node 21 or newer

Set `MARGIN_INSTANCE` and `MARGIN_DATA` to run a development copy beside the installed one.

## Speed

Measured from starting the process on the development machine, 2026-12-29:

| | Window visible | Text on screen |
|---|---|---|
| Margin already running | 33 ms (worst 36) | 100 ms (worst 105) |
| From nothing | 299 ms (worst 310) | 500 ms (worst 903) |

8 and 4 runs, medians. A 250 KB document took about 0.2 s and a 1.7 MB one about 1.1 s. Idle memory is
about 180 MB, nearly all of it the ready-to-use hidden window.
