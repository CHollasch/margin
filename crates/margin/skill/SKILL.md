---
name: margin
description: Use when the user mentions comments, notes or feedback they left on a markdown file, when a .md.comments file is present, before acting on a plan, spec or other markdown document the user has read or reviewed, and after writing or rewriting a markdown document for the user to read or review.
---

# Margin

The user reads markdown in Margin, a desktop viewer on this PC. They select text to comment on it. Comments on `plan.md` are saved beside it in `plan.md.comments`; `plan.md` itself is not changed.

## After writing a document for the user

When a plan, spec, report or similar document is ready for the user to read, open it in Margin:

```bash
"$LOCALAPPDATA/Programs/Margin/margin.exe" show "docs/plan.md"          # Git Bash
```
```powershell
& "$env:LOCALAPPDATA\Programs\Margin\margin.exe" show "docs\plan.md"    # PowerShell
```

Then say in your reply that it is open in Margin and they can comment there. If the program is missing or the command is refused, give the file's path instead.

- Open each document once. The window reloads itself when the file changes.
- Markdown you touch as part of other work, such as a README or changelog, stays unopened.
- If you are a subagent, report the path to the agent that called you, which decides whether to open it.

## Before acting on a document the user has read

Check for `<file>.md.comments` next to it, even if the user didn't mention comments. Open comments there are instructions from the user, and they override the document.

## Handling comments

```
## c2 · open · line 9 · "Rollout"
> we'll migrate all users at once
Too risky, do this in stages.
<!-- margin {"before":"…","after":"…","start":137,"created":"…"} -->
```

The `>` lines quote the passage exactly as it is in the document, so search for the quote; line numbers may be out of date. The user's comment follows.

For each `open` comment:

1. Do what it asks, or work out the answer to its question.
2. Add a line starting with `Claude:` directly above the `<!-- margin` line, saying what you did or giving the answer.
3. Change `open` to `resolved` in its heading. Leave it `open` only if you need a decision from the user before you can finish, and ask for it in the `Claude:` line.

The comment above, once handled:

```
## c2 · resolved · line 9 · "Rollout"
> we'll migrate all users at once
Too risky, do this in stages.
Claude: Now three stages: 5%, 50%, everyone. The percentages are my suggestion.
<!-- margin {"before":"…","after":"…","start":137,"created":"…"} -->
```

Make small edits to the `.comments` file rather than rewriting it, because the user may be adding comments at the same time. Leave the quote, the user's words, the `<!-- margin -->` line and resolved comments as they are. The user sees your replies in Margin straight away.
