// Writes THIRD_PARTY_NOTICES.txt: every crate and npm package whose code is in the released program,
// in the page it serves or in the Mac app, with the licence files each ships, every text once. A
// release carries it beside the program.
//
//   node scripts/notices.mjs           write the file
//   node scripts/notices.mjs --check   write nothing; exit 1 when the file is not what it would write
//
// Run it after a dependency is added, removed or updated, with web/node_modules installed. The
// notices of Rust's standard library come with the compiler, so it runs with the Rust version named
// here, which is the one the releases are built with.

import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const RUST = "1.91.1";
const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = join(ROOT, "THIRD_PARTY_NOTICES.txt");
const SERVER = { title: "Rust crates in the program", manifest: "Cargo.toml", name: "labdeck", targets: ["x86_64-unknown-linux-musl"] };
const MAC = {
  title: "Rust crates in the Mac app",
  manifest: "mac/src-tauri/Cargo.toml",
  name: "labdeck-mac",
  targets: ["aarch64-apple-darwin", "x86_64-apple-darwin"],
};
/** The C library the program is linked with; Rust brings it along without its notice. */
const MUSL = {
  name: "musl",
  version: "",
  licence: "MIT",
  url: "https://musl.libc.org",
  files: [{ file: "COPYRIGHT", text: MIT("Copyright © 2005-2020 Rich Felker, et al.") }],
};
/** Build tools that put a few lines of their own into the page's scripts. */
const BUNDLERS = ["vite", "rolldown"];
/** In the standard library too, by the compiler's own list of its parts, but not on its notice page. */
const STD_UNLISTED = ["addr2line", "object"].map((name) => ({
  name,
  version: "",
  licence: "Apache-2.0 OR MIT",
  url: `https://github.com/gimli-rs/${name}`,
  files: [],
}));
/** The MIT License under `copyright`. */
function MIT(copyright) {
  const [, terms] = readFileSync(join(ROOT, "NOTICE"), "utf8").split("Copyright (c) 2026 Junghyun Yoon\n\nPermission");
  return `MIT License\n\n${copyright}\n\nPermission${terms.split("\nSOFTWARE.")[0]}\nSOFTWARE.`;
}

/** Crates that ship no licence text, and the crate that ships the same one. */
const SAME_TEXT = { "alloc-stdlib": "alloc-no-stdlib", selectors: "cssparser" };
/** Crates that ship none and are under the MIT License, by whose they are. */
const MIT_OF = Object.fromEntries(["block2", "objc2", "objc2-encode", "objc2-foundation"].map((name) => [name, "Copyright (c) Mads Marquart and the contributors to objc2"]));

const NOTICE_FILE = /^(licen[sc]e|copying|copyright|notice|unlicense|third.?party)[^/]*$/i;
const NOT_NOTICE = /\.(rs|toml|html|json|js)$/i;

function run(cmd, args) {
  return execFileSync(cmd, args, { cwd: ROOT, encoding: "utf8", maxBuffer: 1 << 28 });
}

/** The licence and notice files under `dir`, by their path there. */
function noticeFiles(dir) {
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile() && NOTICE_FILE.test(e.name) && !NOT_NOTICE.test(e.name))
    .map((e) => relative(dir, join(e.parentPath, e.name)))
    .filter((f) => !f.split("/").includes("node_modules"))
    .sort()
    .map((file) => ({ file, text: readFileSync(join(dir, file), "utf8") }));
}

/** The crates of a build that are not labdeck's own. */
function crates({ manifest, name, targets }) {
  const at = ["--locked", "--manifest-path", manifest];
  const byId = new Map();
  for (const p of JSON.parse(run("cargo", ["metadata", ...at, "--format-version", "1"])).packages) {
    if (p.source) byId.set(`${p.name} ${p.version}`, p);
  }
  const used = new Map();
  for (const target of targets) {
    const tree = run("cargo", ["tree", ...at, "-p", name, "-e", "normal", "--target", target, "--prefix", "none", "-f", "{p}"]);
    for (const line of tree.split("\n")) {
      const [, crate, version] = /^(\S+) v(\S+)/.exec(line) ?? [];
      const p = byId.get(`${crate} ${version}`);
      if (p) used.set(p.id, p);
    }
  }
  return [...used.values()].map((p) => ({
    name: p.name,
    version: p.version,
    licence: p.license ?? "see its licence file",
    url: p.repository ?? `https://crates.io/crates/${p.name}`,
    authors: p.authors,
    files: noticeFiles(dirname(p.manifest_path)),
  }));
}

/** The npm packages the page's scripts hold: all that web/package.json depends on, and BUNDLERS.
 *  What pdf.js can use outside a browser is optional, and not in the page. */
function npmPackages() {
  const lock = JSON.parse(readFileSync(join(ROOT, "web", "package-lock.json"), "utf8")).packages;
  return Object.entries(lock)
    .filter(([path, p]) => path && !p.optional && (!p.dev || BUNDLERS.some((b) => path === `node_modules/${b}`)))
    .map(([path, p]) => {
      const dir = join(ROOT, "web", path);
      const installed = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
      if (installed.version !== p.version) {
        throw new Error(`${path} is ${installed.version}, package-lock.json names ${p.version}: run npm ci in web/`);
      }
      // Vite's own file goes on with the licences of what only the build tool holds.
      const files = noticeFiles(dir)
        .filter((f) => !/^third/i.test(f.file))
        .map((f) => ({ ...f, text: f.text.split("\n# Licenses of bundled dependencies")[0] }));
      return { name: installed.name, version: p.version, licence: p.license, url: `https://www.npmjs.com/package/${installed.name}`, authors: [], files };
    });
}

function plain(html) {
  return html
    .replace(/<[^>]+>/g, "")
    .replace(/&#(\d+);/g, (_, n) => String.fromCodePoint(Number(n)))
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&");
}

/** Rust's standard library: what its own notice page says of it, and the crates built into it. */
function standardLibrary() {
  const version = run("rustc", ["--version"]).split(" ")[1];
  if (version !== RUST) {
    throw new Error(`rustc is ${version}; the releases are built with ${RUST}. Run this with it, or change RUST here and the version in .github/workflows`);
  }
  const sysroot = run("rustc", ["--print", "sysroot"]).trim();
  // The page also names crates for other systems; these are the ones linked here.
  const linked = new Set(
    // The musl build's library is of the same crates, and is not installed everywhere.
    readdirSync(join(sysroot, "lib", "rustlib", "x86_64-unknown-linux-gnu", "lib"))
      .map((f) => /^lib(.+)-[0-9a-f]+\.rlib$/.exec(f)?.[1]),
  );
  const page = join(sysroot, "share", "doc", "rust", "COPYRIGHT-library.html");
  const [own, ...rest] = readFileSync(page, "utf8").split(/<h3>/);
  const about = plain(own.slice(own.indexOf('<h2 id="longer-version">'), own.indexOf('<h2 id="out-of-tree-dependencies">')))
    .split("\n")
    .map((l) => l.trim())
    .join("\n")
    .replace(/\n{2,}/g, "\n\n")
    .trim();
  const parts = rest.map((part) => {
    const [, name, version] = /📦 (.+?)-(\d+\.\d+\.\d+.*?)<\/h3>/.exec(part) ?? [];
    if (!name) throw new Error(`${page}: a part without a crate's name`);
    return {
      name,
      version,
      licence: plain(/<b>License:<\/b>(.*?)<\/p>/s.exec(part)[1]).trim(),
      url: `https://crates.io/crates/${name}`,
      authors: [plain(/<b>Authors:<\/b>(.*?)<\/p>/s.exec(part)?.[1] ?? "").trim()],
      files: [...part.matchAll(/<summary><code>(.*?)<\/code><\/summary>\s*?<pre>(.*?)<\/pre>/gs)].map((m) => ({ file: plain(m[1]), text: plain(m[2]) })),
    };
  });
  return { about, parts: [...parts.filter((p) => linked.has(p.name.replaceAll("-", "_"))), ...STD_UNLISTED] };
}

function owner(p) {
  return `${p.name} ${p.version}`.trim();
}

function byName(a, b) {
  const [x, y] = [owner(a), owner(b)];
  return x < y ? -1 : x > y ? 1 : 0;
}

function notices() {
  const std = standardLibrary();
  const groups = [
    [SERVER.title, [...crates(SERVER), MUSL]],
    [MAC.title, crates(MAC)],
    ["npm packages in the page's scripts", npmPackages()],
    [`Crates in Rust's standard library, release ${RUST}`, std.parts],
  ];
  // Each text by its words, so copies that differ only in line breaks are printed once.
  const texts = new Map();
  const add = (text, by) => {
    const key = text.replace(/\s+/g, " ").trim();
    if (!texts.has(key)) texts.set(key, { text: text.replace(/\r/g, "").replace(/^\s*\n|\s+$/g, ""), owners: new Set() });
    texts.get(key).owners.add(by);
  };
  const apache = groups[0][1].flatMap((p) => p.files).find((f) => /^\s*Apache License\s+Version 2\.0/.test(f.text) && f.text.includes("APPENDIX"));
  let list = "";
  for (const [title, packages] of groups) {
    list += `${title}:\n\n`;
    for (const p of packages.sort(byName)) {
      list += `${owner(p)}: ${p.licence}, ${p.url}\n`;
      if (p.files.length > 0) {
        for (const f of p.files) add(f.text, owner(p));
      } else if (/Apache-2\.0/.test(p.licence) && apache) {
        // No licence file came with it. Where it lets us choose, the Apache License is the choice.
        list += `    ${p.authors ? `by ${p.authors.join(", ")}; ` : ""}used under the Apache License, Version 2.0\n`;
        add(apache.text, owner(p));
      } else if (SAME_TEXT[p.name] && packages.some((o) => o.name === SAME_TEXT[p.name] && o.files.length > 0)) {
        for (const f of packages.find((o) => o.name === SAME_TEXT[p.name] && o.files.length > 0).files) add(f.text, owner(p));
      } else if (MIT_OF[p.name] && p.licence === "MIT") {
        add(MIT(MIT_OF[p.name]), owner(p));
      } else {
        throw new Error(`${owner(p)} (${p.licence}) ships no licence file: find its text and say here how it is met`);
      }
    }
    list += "\n";
  }
  let out = `The released labdeck program, with the page it serves, and the Mac app hold code of the projects below.
Each keeps its own licence. The licence texts follow the lists, each once, under the packages that ship it.
Made by scripts/notices.mjs; do not edit.

${list}Rust's standard library, release ${RUST} (https://github.com/rust-lang/rust), in its own words:

${std.about}
`;
  for (const { text, owners } of texts.values()) {
    out += `\n${"=".repeat(80)}\n${[...owners].join(", ")}\n${"=".repeat(80)}\n\n${text}\n`;
  }
  return out;
}

const made = notices();
if (process.argv.includes("--check")) {
  const kept = existsSync(OUT) ? readFileSync(OUT, "utf8") : "";
  if (kept !== made) {
    const lines = new Set(kept.split("\n"));
    const missing = made.split("\n").filter((l) => !lines.has(l)).slice(0, 10);
    console.error(`THIRD_PARTY_NOTICES.txt is not up to date: run node scripts/notices.mjs and commit it.\nLines it lacks, at most ten:\n${missing.join("\n")}`);
    process.exit(1);
  }
} else {
  writeFileSync(OUT, made);
  console.log(`${relative(ROOT, OUT)}: ${Buffer.byteLength(made)} bytes`);
}
