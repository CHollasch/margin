#!/bin/bash
# Installs Margin the way a user would, opens a file the way a user would, and uninstalls it.
# Meant for CI: it changes the computer it runs on.
set -euo pipefail
cd "$(dirname "$0")/../.."
[ -n "${CI:-}" ] || { echo "Set CI=1 if you really want this to install Margin here."; exit 1; }
shots=${SHOTS:-target/shots}
mkdir -p "$shots" "$HOME/.claude" "$HOME/margin check"
file="$HOME/margin check/héllo plan.md"
printf '# Hello\n\nOpened by the system.\n' > "$file"

fail() { echo "FAILED: $1"; exit 1; }
wait_for() { # what, command...
  local what=$1; shift
  for _ in $(seq 60); do "$@" >/dev/null 2>&1 && { echo "ok: $what"; return; }; sleep 0.5; done
  fail "$what"
}

linux() {
  command -v xdotool >/dev/null || sudo apt-get install -y -qq xdotool libglib2.0-bin shared-mime-info >/dev/null
  desktop-file-validate packaging/linux/*.desktop
  sudo apt-get install -y -qq ./target/packages/*.deb >/dev/null
  export DISPLAY=:98
  Xvfb :98 -screen 0 1400x1000x24 >/dev/null 2>&1 & sleep 1
  openbox >/dev/null 2>&1 &
  window() { xdotool search --onlyvisible --name 'héllo plan.md - Margin'; }
  margin install
  [ "$(xdg-mime query default text/markdown)" = margin.desktop ] || fail "being the default"
  grep -q '"/usr/bin/margin" show' ~/.claude/skills/margin/SKILL.md || fail "the skill"
  # What a file manager does: look up the default for the file's type, and run it.
  gio info -a standard::content-type "$file" | grep -q text/markdown || fail "the file's type"
  timeout 20 gio open "$file"
  wait_for "a window, from the default app" window
  import -window root "$shots/installed.png"
  ! xdotool search --onlyvisible --name "^Margin$" || fail "not asking what is already settled"
  [ "$(pgrep -xc margin)" = 1 ] || fail "one process"
  margin --quit; sleep 1; ! pgrep -x margin || fail "quitting"
  timeout 10 margin show "$file"
  wait_for "a window, when not running" window
  margin uninstall
  [ ! -e ~/.claude/skills/margin ] || fail "removing the skill"
  sudo apt-get remove -y -qq margin >/dev/null
  [ ! -e /usr/bin/margin ] || fail "removal"
}

macos() {
  hdiutil attach -quiet -nobrowse -mountpoint /tmp/margin-image target/Margin-*.dmg
  cp -R /tmp/margin-image/Margin.app /Applications/
  hdiutil detach -quiet /tmp/margin-image
  codesign --verify --deep /Applications/Margin.app
  lipo -archs /Applications/Margin.app/Contents/MacOS/margin
  swiftc -o /tmp/windows tests/install/windows.swift
  windows() { [ "$(/tmp/windows | wc -l | tr -d ' ')" = "$1" ]; }
  margin=/Applications/Margin.app/Contents/MacOS/margin
  "$margin" install
  wait_for "it running in the background" pgrep -x margin
  grep -q '/Applications/Margin.app/Contents/MacOS/margin" show' ~/.claude/skills/margin/SKILL.md || fail "the skill"
  plutil -lint ~/Library/LaunchAgents/io.github.chollasch.margin.plist
  sleep 2; windows 0 || fail "staying hidden"
  open "$file"
  wait_for "a window, from the default app" windows 1
  sleep 2; screencapture -x "$shots/installed.png"
  [ "$(pgrep -x margin | wc -l | tr -d ' ')" = 1 ] || fail "one process"
  "$margin" --quit; sleep 1; ! pgrep -x margin || fail "quitting"
  open "$file"
  wait_for "a window, when not running" windows 1
  sleep 2; windows 1 || fail "only one window"
  "$margin" --quit; sleep 1
  "$margin" show "$file"
  wait_for "a window, from the command" windows 1
  "$margin" uninstall
  [ ! -e ~/.claude/skills/margin ] || fail "removing the skill"
  rm -rf /Applications/Margin.app
}

windows() {
  exe="$LOCALAPPDATA/Programs/Margin/margin.exe"
  target/release/margin.exe install --quiet
  grep -q 'margin.exe" show' ~/.claude/skills/margin/SKILL.md || fail "the skill"
  "$exe" show "$(cygpath -w "$file")"
  window() { powershell -NoProfile -Command "if (-not (Get-Process margin | Where-Object MainWindowTitle -like '*plan.md - Margin')) { exit 1 }"; }
  wait_for "a window" window
  "$exe" --quit; sleep 1
  target/release/margin.exe uninstall
  [ ! -e "$exe" ] || fail "removal"
}

case $(uname) in Linux) linux ;; Darwin) macos ;; *) windows ;; esac
echo "All good."
