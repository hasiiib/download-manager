#!/usr/bin/env node
// Prepares the aria2 download engine that ships inside the macOS and Windows builds.
//
//   macOS:   builds aria2 from the official source release as a universal (arm64 + x86_64)
//            binary that uses only system libraries (AppleTLS, libxml2, zlib).
//   Windows: downloads the official 64-bit release.
//   Linux:   nothing to do; the packages depend on the distribution's aria2.
//
// Every download is verified against a pinned SHA-256. Pass --force to rebuild.

import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { cpus, platform } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const VERSION = "1.37.0";
const SOURCE = {
  url: `https://github.com/aria2/aria2/releases/download/release-${VERSION}/aria2-${VERSION}.tar.xz`,
  sha256: "60a420ad7085eb616cb6e2bdf0a7206d68ff3d37fb5a956dc44242eb2f79b66b",
};
const WINDOWS = {
  url: `https://github.com/aria2/aria2/releases/download/release-${VERSION}/aria2-${VERSION}-win-64bit-build1.zip`,
  sha256: "67d015301eef0b612191212d564c5bb0a14b5b9c4796b76454276a4d28d9b288",
};

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const cache = join(root, ".engine-cache");
const binaries = join(root, "src-tauri", "binaries");
const force = process.argv.includes("--force");
const target = process.argv.find((arg) => arg.startsWith("--target="))?.slice(9) ?? platform();

function run(command, args, options = {}) {
  execFileSync(command, args, { stdio: "inherit", ...options });
}

async function fetchVerified({ url, sha256 }, file) {
  if (existsSync(file) && hash(file) === sha256) return file;
  console.log(`Downloading ${url}`);
  const response = await fetch(url, { redirect: "follow" });
  if (!response.ok) throw new Error(`Download failed: ${response.status} ${response.statusText}`);
  const data = Buffer.from(await response.arrayBuffer());
  const actual = createHash("sha256").update(data).digest("hex");
  if (actual !== sha256) throw new Error(`Checksum mismatch for ${url}\n expected ${sha256}\n got      ${actual}`);
  writeFileSync(file, data);
  return file;
}

function hash(file) {
  return createHash("sha256").update(readFileSync(file)).digest("hex");
}

async function prepareMac() {
  const outputs = ["aria2c-aarch64-apple-darwin", "aria2c-x86_64-apple-darwin", "aria2c-universal-apple-darwin"].map((name) => join(binaries, name));
  if (!force && outputs.every(existsSync)) { console.log("aria2 for macOS is already prepared."); return; }
  const archive = await fetchVerified(SOURCE, join(cache, `aria2-${VERSION}.tar.xz`));
  const source = join(cache, `aria2-${VERSION}`);
  rmSync(source, { recursive: true, force: true });
  run("tar", ["-xf", archive, "-C", cache]);

  const sdk = execFileSync("xcrun", ["--show-sdk-path"], { encoding: "utf8" }).trim();
  const arch = "-arch arm64 -arch x86_64 -mmacosx-version-min=10.15";
  const env = {
    PATH: "/usr/bin:/bin:/usr/sbin:/sbin",
    HOME: process.env.HOME ?? "",
    CFLAGS: `${arch} -O2`,
    CXXFLAGS: `${arch} -O2`,
    LDFLAGS: arch,
    LIBXML2_CFLAGS: `-I${sdk}/usr/include/libxml2`,
    LIBXML2_LIBS: "-lxml2",
    ZLIB_CFLAGS: "",
    ZLIB_LIBS: "-lz",
  };
  console.log("Configuring aria2 (this takes a minute)…");
  run("./configure", [
    "--with-appletls", "--without-openssl", "--without-gnutls", "--without-libssh2", "--without-sqlite3",
    "--without-libcares", "--without-libgcrypt", "--without-libnettle", "--without-libgmp", "--with-libxml2",
    "--without-libuv", "--disable-nls", "--disable-dependency-tracking",
  ], { cwd: source, env });
  console.log("Building aria2…");
  run("make", [`-j${Math.max(2, cpus().length)}`], { cwd: source, env });
  const built = join(source, "src", "aria2c");
  run("strip", [built]);
  mkdirSync(binaries, { recursive: true });
  for (const output of outputs) { copyFileSync(built, output); chmodSync(output, 0o755); }
  console.log("aria2 for macOS is ready (universal binary).");
}

async function prepareWindows() {
  const output = join(binaries, "aria2c-x86_64-pc-windows-msvc.exe");
  if (!force && existsSync(output)) { console.log("aria2 for Windows is already prepared."); return; }
  const archive = await fetchVerified(WINDOWS, join(cache, `aria2-${VERSION}-win-64bit.zip`));
  const folder = join(cache, "aria2-win");
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(folder, { recursive: true });
  // bsdtar (bundled with Windows 10+ and macOS) can read zip files.
  run("tar", ["-xf", archive, "-C", folder]);
  const inner = readdirSync(folder).map((name) => join(folder, name, "aria2c.exe")).find(existsSync);
  if (!inner) throw new Error("aria2c.exe was not found in the release archive");
  mkdirSync(binaries, { recursive: true });
  copyFileSync(inner, output);
  console.log("aria2 for Windows is ready.");
}

mkdirSync(cache, { recursive: true });
try {
  if (target === "darwin" || target === "macos") await prepareMac();
  else if (target === "win32" || target === "windows") await prepareWindows();
  else if (target === "all") { await prepareMac(); await prepareWindows(); }
  else console.log("Linux builds use the system aria2 package. Nothing to prepare.");
} catch (error) {
  console.error(error instanceof Error ? error.message : error);
  process.exit(1);
}
