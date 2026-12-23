// Assemble the browser extension for Chromium-based browsers and Firefox.
// Output: browser-extension/chromium and browser-extension/firefox (bundled
// into the app), plus zip files in release/ when run with --zip.
import { cpSync, mkdirSync, rmSync, copyFileSync, existsSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const base = join(root, "browser-extension");

for (const target of ["chromium", "firefox"]) {
  const out = join(base, target);
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  cpSync(join(base, "src"), out, { recursive: true });
  copyFileSync(join(base, `manifest.${target}.json`), join(out, "manifest.json"));
  if (process.argv.includes("--zip")) {
    const release = join(root, "release");
    mkdirSync(release, { recursive: true });
    const zip = join(release, `namao-extension-${target}.zip`);
    rmSync(zip, { force: true });
    try {
      execFileSync("zip", ["-qr", zip, "."], { cwd: out });
    } catch {
      execFileSync("tar", ["-a", "-cf", zip, "."], { cwd: out });
    }
    console.log("Created", zip);
  }
}
if (!existsSync(join(base, "chromium", "manifest.json"))) process.exit(1);
console.log("Browser extension prepared for Chromium and Firefox.");
