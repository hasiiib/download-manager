// Assemble the browser extension for Chromium-based browsers and Firefox.
// Output: browser-extension/chromium and browser-extension/firefox (bundled
// into the app).
import { cpSync, mkdirSync, rmSync, copyFileSync, existsSync, readFileSync } from "node:fs";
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
}
// The signed Firefox add-on, when sign-extension.mjs has fetched it for this version.
const { version } = JSON.parse(readFileSync(join(base, "manifest.firefox.json"), "utf8"));
const signed = join(base, "signed", `namao-firefox-${version}.xpi`);
if (existsSync(signed)) copyFileSync(signed, join(base, "firefox", "namao-firefox.xpi"));
if (!existsSync(join(base, "chromium", "manifest.json"))) process.exit(1);
console.log("Browser extension prepared for Chromium and Firefox.");
