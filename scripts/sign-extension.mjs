// Get the Firefox add-on signed by Mozilla, so Firefox installs it for good.
// Output: browser-extension/signed/namao-firefox-<version>.xpi
//
// Needs a free API key from https://addons.mozilla.org/developers/addon/api/key/
// in AMO_JWT_ISSUER and AMO_JWT_SECRET. Without one it does nothing. Each
// version can be signed only once, so a version that was signed before is
// downloaded again.
import { execFileSync } from "node:child_process";
import { createHmac, randomUUID } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const API = "https://addons.mozilla.org/api/v5";
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const base = join(root, "browser-extension");
const manifest = JSON.parse(readFileSync(join(base, "manifest.firefox.json"), "utf8"));
const output = join(base, "signed", `namao-firefox-${manifest.version}.xpi`);
const issuer = process.env.AMO_JWT_ISSUER?.trim();
const secret = process.env.AMO_JWT_SECRET?.trim();

function authorization() {
  const encode = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const now = Math.floor(Date.now() / 1000);
  const body = `${encode({ alg: "HS256", typ: "JWT" })}.${encode({ iss: issuer, jti: randomUUID(), iat: now, exp: now + 240 })}`;
  return { Authorization: `JWT ${body}.${createHmac("sha256", secret).update(body).digest("base64url")}` };
}

/** This version on Mozilla's side, or undefined when it was never uploaded. */
async function uploaded() {
  let page = `${API}/addons/addon/${encodeURIComponent(manifest.browser_specific_settings.gecko.id)}/versions/?filter=all_with_unlisted&page_size=50`;
  while (page) {
    const response = await fetch(page, { headers: authorization() });
    if (response.status === 404) return undefined;
    if (!response.ok) throw new Error(`Mozilla answered ${response.status}: ${(await response.text()).slice(0, 300)}`);
    const list = await response.json();
    const found = list.results.find((item) => item.version === manifest.version);
    if (found) return found;
    page = list.next;
  }
  return undefined;
}

async function main() {
  if (existsSync(output)) return console.log("The Firefox add-on is already signed.");
  if (!issuer || !secret) {
    return console.log("::warning::No Mozilla API key, so Firefox users can only load the extension until the browser closes.");
  }
  mkdirSync(dirname(output), { recursive: true });
  let version = await uploaded();
  if (!version) {
    execFileSync(process.execPath, [join(root, "scripts", "package-extension.mjs")], { stdio: "inherit" });
    const artifacts = mkdtempSync(join(tmpdir(), "namao-sign-"));
    try {
      execFileSync("npx", ["--yes", "web-ext@10", "sign", "--channel=unlisted", "--source-dir", join(base, "firefox"), "--artifacts-dir", artifacts], {
        stdio: "inherit", shell: process.platform === "win32",
        env: { ...process.env, WEB_EXT_API_KEY: issuer, WEB_EXT_API_SECRET: secret },
      });
      const file = readdirSync(artifacts).find((name) => name.endsWith(".xpi"));
      if (!file) throw new Error("Mozilla returned no signed file");
      copyFileSync(join(artifacts, file), output);
    } finally { rmSync(artifacts, { recursive: true, force: true }); }
  } else {
    // Uploaded by an earlier run; the review normally takes a few minutes.
    for (let attempt = 0; version?.file.status !== "public"; attempt += 1) {
      if (attempt === 30) throw new Error(`Mozilla has not approved version ${manifest.version} yet (${version?.file.status}). Run this again later.`);
      await new Promise((done) => setTimeout(done, 20_000));
      version = await uploaded();
    }
    const response = await fetch(version.file.url, { headers: authorization() });
    if (!response.ok) throw new Error(`Could not download the signed add-on: ${response.status}`);
    writeFileSync(output, Buffer.from(await response.arrayBuffer()));
  }
  console.log(`Signed Firefox add-on ${manifest.version} is ready.`);
}

main().catch((error) => { console.error(`::error::${error.message}`); process.exit(1); });
