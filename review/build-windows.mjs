// Run from a normal x64 Windows account. Nothing here installs or starts the app.
import { execFileSync } from "node:child_process";

if (process.platform !== "win32" || process.arch !== "x64") {
  throw new Error("Use Windows x64 and Node.js x64. For macOS see review/build-windows.sh.");
}
const target = "x86_64-pc-windows-msvc";
function build(...args) {
  execFileSync("cargo", [
    "build", "--locked", "--release", "--target", target, "--target-dir", "target", ...args,
  ], {
    env: { ...process.env, AWS_LC_SYS_PREBUILT_NASM: "1" },
    stdio: "inherit",
  });
}

// Keep the helper link independent of the GUI's crate features.
build("-p", "seltrans-assist", "--bins");
build("-p", "seltrans", "--bin", "seltrans", "--features", "tauri/custom-protocol");
execFileSync(process.execPath, ["review/package-windows.mjs", target], { stdio: "inherit" });
