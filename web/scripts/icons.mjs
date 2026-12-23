// Renders icon/icon.svg, and icon/icon-small.svg with its bolder strokes for 32 px and smaller, to
// every icon of the web app and the Mac app. Run with `node scripts/icons.mjs` after changing them.
import { chromium } from "@playwright/test";
import { readFileSync, writeFileSync } from "node:fs";

const root = new URL("../../", import.meta.url);
const uri = (name) => `data:image/svg+xml;base64,${readFileSync(new URL(`web/icon/${name}.svg`, root)).toString("base64")}`;
const full = uri("icon");
const small = uri("icon-small");
const browser = await chromium.launch();
const page = await browser.newPage();

/** The icon at one size: "bleed" fills the square, "round" has round corners, "mac" is a tile on Apple's grid with its shadow. */
async function render(size, shape, image = size <= 32 ? small : full) {
  await page.setViewportSize({ width: size, height: size });
  const u = size / 1024;
  const tile = {
    bleed: "inset:0",
    round: `inset:0;border-radius:${230 * u}px`,
    mac: `inset:${100 * u}px;border-radius:${185 * u}px;box-shadow:0 ${14 * u}px ${28 * u}px rgba(0,0,0,.28)`,
  }[shape];
  await page.setContent(`<style>html,body{margin:0;background:transparent}img{position:absolute;width:100%;height:100%}div{position:absolute;overflow:hidden;${tile}}</style><div><img src="${image}"></div>`);
  await page.waitForFunction(() => document.querySelector("img").complete);
  return page.screenshot({ omitBackground: shape !== "bleed" });
}

/** The old 16 and 32 px entries of an icns: the three colours one after another in runs of plain bytes, then the mask. */
async function planes(size) {
  const png = (await render(size, "mac")).toString("base64");
  const rgba = await page.evaluate(async ([src, n]) => {
    const image = new Image();
    image.src = src;
    await image.decode();
    const context = Object.assign(document.createElement("canvas"), { width: n, height: n }).getContext("2d");
    context.drawImage(image, 0, 0);
    return [...context.getImageData(0, 0, n, n).data];
  }, [`data:image/png;base64,${png}`, size]);
  const plane = (c) => rgba.filter((_, i) => i % 4 === c);
  const runs = [0, 1, 2].flatMap((c) => {
    const bytes = plane(c);
    return Array.from({ length: Math.ceil(bytes.length / 128) }, (_, i) => bytes.slice(i * 128, i * 128 + 128)).flatMap((run) => [run.length - 1, ...run]);
  });
  return [Buffer.from(runs), Buffer.from(plane(3))];
}

const save = (path, data) => writeFileSync(new URL(path, root), data);
save("web/public/icon-192.png", await render(192, "bleed"));
save("web/public/icon-512.png", await render(512, "bleed"));
save("web/public/apple-touch-icon.png", await render(180, "bleed"));
save("web/public/favicon.png", await render(64, "round", small)); // A tab shows it at 16 or 32 px.
save("mac/ui/icon.png", await render(128, "mac"));
save("mac/src-tauri/icons/32x32.png", await render(32, "mac"));
save("mac/src-tauri/icons/128x128.png", await render(128, "mac"));
save("mac/src-tauri/icons/128x128@2x.png", await render(256, "mac"));
save("mac/src-tauri/icons/icon.png", await render(512, "mac"));

const [is32, s8mk] = await planes(16);
const [il32, l8mk] = await planes(32);
const entries = [["is32", is32], ["s8mk", s8mk], ["il32", il32], ["l8mk", l8mk]];
for (const [type, size, image] of [["ic07", 128], ["ic08", 256], ["ic09", 512], ["ic10", 1024], ["ic11", 32], ["ic12", 64, small], ["ic13", 256], ["ic14", 512]]) entries.push([type, await render(size, "mac", image)]);
const chunk = ([type, data]) => {
  const head = Buffer.alloc(8);
  head.write(type, "latin1");
  head.writeUInt32BE(data.length + 8, 4);
  return Buffer.concat([head, data]);
};
save("mac/src-tauri/icons/icon.icns", chunk(["icns", Buffer.concat(entries.map(chunk))]));
await browser.close();
