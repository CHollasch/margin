#!/bin/bash
# Makes a .deb and an .rpm in target/packages.   packaging/linux/build.sh
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --release -p margin
command -v cargo-deb >/dev/null || cargo install --locked cargo-deb
command -v cargo-generate-rpm >/dev/null || cargo install --locked cargo-generate-rpm
mkdir -p target/packages
cargo deb --no-build --no-strip -p margin -o target/packages/
cargo generate-rpm -p crates/margin -o target/packages/
ls -l target/packages
