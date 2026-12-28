import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const script = readFileSync(join(process.cwd(), "public/xpra-bridge.js"), "utf8");

// A frame with just the packet interface of the installed HTML client.
for (const modern of [false, true]) {
  test(`clipboard packets for ${modern ? "Xpra 7" : "older Xpra"} preserve Korean text and stop on failure`, async ({ page }) => {
    await page.setContent("<iframe></iframe>");
    const iframe = page.locator("iframe");
    await iframe.evaluate((node, { modern, script }) => {
      window.addEventListener("message", ({ data }) => {
        if (data.type === "labdeck-xpra-paste-failed") node.dataset.failed = "true";
      });
      (node as HTMLIFrameElement).srcdoc = `<body><output></output><script>
        ${modern ? 'const PACKET_TYPES = {keyboard_event: "keyboard-event", clipboard_data: "clipboard-data"};' : ""}
        const out = document.querySelector("output");
        class XpraClient {
          connected = true;
          focused_wid = 5;
          id_to_window = {5: {wid: 5, metadata: {title: "xterm"}}};
          _process_clipboard_token(packet) { out.dataset.received = packet[1]; }
          send(packet) {
            if (out.dataset.reject && packet[1] === "PRIMARY") throw new Error("fixture");
            if (typeof packet[1] === "string") {
              const bytes = packet[2].data?.UTF8_STRING[3] ?? packet[7];
              out.textContent += packet[0] + " " + packet[1] + " " + new TextDecoder().decode(bytes) + ";";
            } else if (packet[3]) {
              out.textContent += packet[0] + " " + packet[2] + " " + (packet[4].modifiers ?? packet[4]).join(" ") + ";";
            }
          }
        }
        window.client = new XpraClient();
      </script><script>${script}</script>
      <script>document.addEventListener("DOMContentLoaded", () => {
        client._process_clipboard_token(["copy", "CLIPBOARD"]);
        client._process_clipboard_token(["copy", "PRIMARY"]);
      });</script>`;
    }, { modern, script });
    const log = iframe.contentFrame().locator("output");
    await expect(log).toHaveAttribute("data-received", "CLIPBOARD");
    const paste = () => iframe.evaluate(node => (node as HTMLIFrameElement).contentWindow!.postMessage({
      type: "labdeck-xpra-paste", text: "한글", paste: true,
    }, "*"));
    await paste();
    const name = modern ? "clipboard-data" : "clipboard-token";
    const key = modern ? "keyboard-event" : "key-action";
    const sent = `${name} CLIPBOARD 한글;${name} PRIMARY 한글;${key} Insert shift;`;
    await expect(log).toHaveText(sent);
    await log.evaluate(out => { out.dataset.reject = "true"; });
    await paste();
    await expect(iframe).toHaveAttribute("data-failed", "true");
    // Longer than the delay before Shift+Insert.
    await page.waitForTimeout(250);
    await expect(log).toHaveText(sent + `${name} CLIPBOARD 한글;`);
  });
}
