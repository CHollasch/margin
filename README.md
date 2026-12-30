# Margin

A fast markdown viewer and editor for Windows, macOS and Linux. Select text to comment on it. Comments are
saved beside the document, in `plan.md.comments`.

## Use

On a Mac, use `Cmd` in place of `Ctrl`.

| | |
|---|---|
| Comment | Select text, then click **Comment** or press `Ctrl+Alt+M` |
| Save, cancel a comment | `Ctrl+Enter`, `Esc` |
| Next open comment | Click the count in the title bar |
| Edit the markdown | Click **Edit** or press `Ctrl+E`. **Done** or `Esc` goes back |
| Open, close | `Ctrl+O` or drop a file on the window, `Ctrl+W` |
| Find, zoom, print | `Ctrl+F`, `Ctrl +/-`, `Ctrl+P` |

Documents and comments reload by themselves when the files change.

Edits save themselves shortly after you stop typing. If another program changes the file meanwhile, both sets
of changes are kept, and you are asked only if they are to the same lines. Comments stay on their passages as
you reword them. Line endings and encoding are left as they were.

Margin stays running in the background so that files open at once. `margin --quit` stops it.

## Install

Installers are made by every run of [Build and test](.github/workflows/ci.yml), under *Artifacts*.

| | |
|---|---|
| Windows 10, 11 | Run `margin.exe install`. In the page that opens, choose Margin for `.md` |
| macOS 12 or later | Open the `.dmg` and drag Margin to Applications |
| Ubuntu 22.04, Debian 12 or later | `sudo apt install ./margin_*.deb` |
| Fedora | `sudo dnf install ./margin-*.rpm` |

On macOS and Linux, Margin offers to become the default for markdown the first time it opens a file. It also
starts at login, on every system.

The Mac app isn't signed with an Apple certificate, so macOS blocks it the first time. Allow it in System
Settings, under Privacy & Security.

To build it yourself:

| | |
|---|---|
| Windows | `cargo build --release`, then `target\release\margin.exe install` |
| macOS | `packaging/macos/build.sh`, then open the `.dmg` in `target` |
| Linux | `packaging/linux/build.sh` makes packages. Or, for just you: `cargo build --release && target/release/margin install` |

Building on Linux needs `libwebkit2gtk-4.1-dev` and `libgtk-3-dev`.

`margin uninstall` undoes the per-user setup. On macOS and Linux, then remove the app or package.

## Claude Code

Installing also adds a skill, `~/.claude/skills/margin`, that every Claude Code session on the computer loads. It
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
| `crates/margin` | Windows, single instance, file watching, install. `platform`, `instance` and `install` have a file for each system |
| `ui` | The page: plain HTML, CSS and JavaScript, built into the program |
| `packaging` | Installers for macOS and Linux |

To add a feature that crosses the boundary, start in `crates/margin/src/messages.rs`, which lists every
message between the page and the app. `app.rs` handles requests; `on(...)` in `ui/main.js` handles events.

    cargo test --workspace      # core and app
    npm test                    # page logic
    npm run build:window && npm run test:window    # drives the real window; needs Node 21 or newer
    CI=1 tests/install/check.sh                    # installs, opens a file, uninstalls. Changes this computer

Set `MARGIN_INSTANCE` and `MARGIN_DATA` to run a development copy beside the installed one.

## Speed

Measured on Windows, from starting the process on the development machine, 2026-12-29:

| | Window visible | Text on screen |
|---|---|---|
| Margin already running | 33 ms (worst 36) | 100 ms (worst 105) |
| From nothing | 299 ms (worst 310) | 500 ms (worst 903) |

8 and 4 runs, medians. A 250 KB document took about 0.2 s and a 1.7 MB one about 1.1 s. Idle memory is
about 180 MB, nearly all of it the ready-to-use hidden window.
