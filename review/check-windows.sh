#!/bin/sh
# Independent MSVC-target check of the dependency-minimal helper.
set -eu
cd "$(dirname "$0")/.."
cargo clippy --locked --target x86_64-pc-windows-msvc -p seltrans-assist --all-targets -- -D warnings
cargo build --locked --target x86_64-pc-windows-msvc -p seltrans-assist --lib
