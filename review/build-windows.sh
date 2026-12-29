#!/bin/sh
# macOS cross-build with LLVM-MinGW. All toolchain files live outside the product.
set -eu
cd "$(dirname "$0")/.."
LLVM_MINGW=${LLVM_MINGW:-$PWD/target/review/llvm}
export PATH="$LLVM_MINGW/bin:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-gcc
export CC_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-clang
export CXX_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-clang++
export AR_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-ar
triple=x86_64-pc-windows-gnullvm
out=target/$triple/release
mkdir -p target/review/unwind review/windows-x64
cp "$LLVM_MINGW/x86_64-w64-mingw32/lib/libunwind.a" target/review/unwind/
pnpm build
cargo check --locked --workspace --target "$triple" --all-targets
cargo clippy --locked --workspace --target "$triple" --all-targets -- -D warnings
# Prefer the static archive to the import library for both final links.
cargo rustc --locked --release --target "$triple" -p seltrans-assist --bin seltrans-assist -- -L native="$PWD/target/review/unwind"
cargo rustc --locked --release --target "$triple" -p seltrans-assist --bin seltrans-login -- -L native="$PWD/target/review/unwind"
cargo rustc --locked --release --target "$triple" -p seltrans --bin seltrans --features tauri/custom-protocol -- -L native="$PWD/target/review/unwind"
for f in seltrans.exe seltrans-assist.exe seltrans-login.exe; do
  llvm-objdump -p "$out/$f" > "target/review/$f.imports"
  if grep -qi 'DLL Name: libunwind.dll' "target/review/$f.imports"; then exit 2; fi
  file "$out/$f"
done
if grep -Ei 'SendInput|Clipboard|ShellExecute|WS2_32|winhttp|wininet|WebView2' target/review/seltrans-assist.exe.imports; then exit 3; fi
node review/package-windows.mjs "$triple"
(cd review/windows-x64 && shasum -a 256 -c SHA256SUMS)
