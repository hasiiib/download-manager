// Set one version everywhere it appears: node scripts/bump-version.mjs 1.2.0
import { readFileSync, writeFileSync } from "node:fs";

const version = process.argv[2];
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) {
  console.error("Usage: npm run bump -- <major.minor.patch>");
  process.exit(1);
}

const jsonFiles = ["package.json", "src-tauri/tauri.conf.json", "browser-extension/manifest.chromium.json", "browser-extension/manifest.firefox.json"];
for (const file of jsonFiles) {
  const text = readFileSync(file, "utf8");
  writeFileSync(file, text.replace(/("version"\s*:\s*")[^"]+(")/, `$1${version}$2`));
}

const cargo = "src-tauri/Cargo.toml";
writeFileSync(cargo, readFileSync(cargo, "utf8").replace(/^version = "[^"]+"/m, `version = "${version}"`));

const lock = "package-lock.json";
try {
  const data = JSON.parse(readFileSync(lock, "utf8"));
  data.version = version;
  if (data.packages?.[""]) data.packages[""].version = version;
  writeFileSync(lock, `${JSON.stringify(data, null, 2)}\n`);
} catch { /* no lock file */ }

console.log(`Version set to ${version}. Cargo.lock updates on the next build.`);
