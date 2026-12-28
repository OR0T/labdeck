import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { prepareUpdate } from "./windows-release.mjs";

test("rejects a different app version or a non-release tag before signing", () => {
  for (const tag of ["v1.0.1", "v1.0.0-beta", "main", undefined]) {
    assert.throws(() => prepareUpdate(".", tag, "1.0.0"), /stable release tag/);
  }
});

test("signs the version and writes only the Windows feed", t => {
  const dir = mkdtempSync(join(tmpdir(), "labdeck-update-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const name = "labdeck_1.0.0_x64-setup.exe";
  const installer = join(dir, name);
  writeFileSync(installer, "");
  assert.throws(() => prepareUpdate(dir, "v1.0.0", "1.0.0"), /Empty NSIS/);
  writeFileSync(installer, "abc");
  assert.throws(() => prepareUpdate(dir, "v1.0.0", "1.0.0"), /Missing release signing key/);
  assert.ok(!existsSync(join(dir, "latest-windows.json")));

  // Use a disposable key. A pull request must never need release credentials.
  const cli = fileURLToPath(new URL("../../mac/node_modules/@tauri-apps/cli/tauri.js", import.meta.url));
  const key = join(dir, "test.key");
  execFileSync(process.execPath, [cli, "signer", "generate", "--ci", "-w", key]);
  prepareUpdate(dir, "v1.0.0", "1.0.0", readFileSync(key, "utf8").trim());
  const feed = JSON.parse(readFileSync(join(dir, "latest-windows.json"), "utf8"));
  assert.deepEqual(feed, {
    version: "1.0.0",
    platforms: {
      "windows-x86_64": {
        url: `https://github.com/OR0T/labdeck/releases/download/v1.0.0/${name}`,
        signature: readFileSync(`${installer}.sig`, "utf8").trim(),
      },
    },
  });
  assert.equal(readFileSync(`${installer}.sha256`, "utf8"),
    `ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  ${name}\n`);
  assert.ok(!existsSync(join(dir, "latest.json")));
});
