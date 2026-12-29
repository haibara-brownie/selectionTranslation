// tauri build 只编主程序。打安装包前由 beforeBundleCommand 调用，把可选的取词助手
// 单独编出来，放到 hooks.nsh 固定读取的 target/assistant。
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../", import.meta.url));
const target = process.env.TAURI_ENV_TARGET_TRIPLE || "x86_64-pc-windows-msvc";
execFileSync("cargo", [
  "build", "--locked", "--release", "-p", "seltrans-assist", "--bins",
  "--target", target, "--target-dir", "target",
], { cwd: root, stdio: "inherit" });

mkdirSync(`${root}target/assistant`, { recursive: true });
for (const name of ["seltrans-assist.exe", "seltrans-login.exe"]) {
  copyFileSync(`${root}target/${target}/release/${name}`, `${root}target/assistant/${name}`);
}
