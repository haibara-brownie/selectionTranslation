import { copyFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";

const target = process.argv[2];
if (!["x86_64-pc-windows-msvc", "x86_64-pc-windows-gnullvm"].includes(target)) {
  throw new Error("Specify the Windows x64 build target.");
}
const out = `target/${target}/release/`;
const pkg = "review/windows-x64/";
const binaries = ["seltrans.exe", "seltrans-assist.exe", "seltrans-login.exe"];
if (target.endsWith("gnullvm")) binaries.push("WebView2Loader.dll");
const files = [...binaries, "LICENSE"];
const manifest = [...files, "Deploy.ps1", "WINDOWS.md"];
mkdirSync(pkg, { recursive: true });
for (const entry of readdirSync(pkg, { withFileTypes: true })) {
  if (!entry.isFile() || ![...manifest, "SHA256SUMS"].includes(entry.name)) {
    throw new Error(`Unexpected file in ${pkg}: ${entry.name}. Use an empty output directory.`);
  }
}
for (const name of binaries) {
  const data = readFileSync(out + name);
  const pe = data.readUInt32LE(0x3c);
  if (data.readUInt16LE(0) !== 0x5a4d || data.readUInt32LE(pe) !== 0x4550 ||
      data.readUInt16LE(pe + 4) !== 0x8664) {
    throw new Error(`Expected an x64 PE file: ${name}`);
  }
  copyFileSync(out + name, pkg + name);
}
copyFileSync("LICENSE", pkg + "LICENSE");
const hash = name => createHash("sha256").update(readFileSync(pkg + name)).digest("hex");
const source = readFileSync("review/deploy-template.ps1", "utf8").replaceAll("\r\n", "\n");
const lines = files.map(f => `    '${f}' = '${hash(f)}'`).join("\n");
if (source.split("# FILE_HASHES").length !== 2) throw new Error("Invalid deployment template.");
writeFileSync(pkg + "Deploy.ps1", source.replace("# FILE_HASHES", lines).replaceAll("\n", "\r\n"));
copyFileSync("review/WINDOWS.md", pkg + "WINDOWS.md");
writeFileSync(pkg + "SHA256SUMS", manifest.map(f => hash(f) + "  " + f + "\n").join(""));
console.log(`Windows x64 review package: ${pkg}`);
