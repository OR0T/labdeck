import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const app = fileURLToPath(new URL("../../mac/", import.meta.url));
const cli = join(app, "node_modules/@tauri-apps/cli/tauri.js");

export function prepareUpdate(dir, tag, version, signingKey) {
  if (!/^v\d+\.\d+\.\d+$/.test(tag) || tag !== `v${version}`) {
    throw new Error("Expected a stable release tag matching the app version");
  }
  const name = `labdeck_${version}_x64-setup.exe`;
  const installer = join(dir, name);
  const bytes = readFileSync(installer);
  if (!bytes.length) throw new Error("Empty NSIS installer");
  if (!signingKey) throw new Error("Missing release signing key");

  // Windows clients require the announced version to be covered by the signature.
  const env = { ...process.env, TAURI_SIGNING_PRIVATE_KEY: signingKey, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" };
  delete env.TAURI_SIGNING_PRIVATE_KEY_PATH;
  execFileSync(process.execPath, [cli, "signer", "sign", "--app-version", version, installer], { env });
  const signature = readFileSync(`${installer}.sig`, "utf8").trim();
  const comment = Buffer.from(signature, "base64").toString("utf8").split(/\r?\n/)[2];
  if (!comment?.split("\t").includes(`version:${version}`)) {
    throw new Error("The updater signature is missing the release version");
  }

  const url = `https://github.com/OR0T/labdeck/releases/download/${tag}/${name}`;
  const manifest = { version, platforms: { "windows-x86_64": { signature, url } } };
  const digest = createHash("sha256").update(bytes).digest("hex");
  writeFileSync(`${installer}.sha256`, `${digest}  ${name}\n`);
  writeFileSync(join(dir, "latest-windows.json"), JSON.stringify(manifest, null, 2) + "\n");
}

if (resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const config = JSON.parse(readFileSync(join(app, "src-tauri/tauri.conf.json"), "utf8"));
  prepareUpdate(join(app, "src-tauri/target/release/bundle/nsis"),
    process.env.TAG, config.version, process.env.TAURI_SIGNING_PRIVATE_KEY);
}
