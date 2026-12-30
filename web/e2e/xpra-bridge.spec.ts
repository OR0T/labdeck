import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const script = readFileSync(join(process.cwd(), "public/xpra-bridge.js"), "utf8");

// A frame with just the packet interface of the installed HTML client.
for (const modern of [false, true]) {
  test(`clipboard packets for ${modern ? "Xpra 7" : "older Xpra"} stay between the keys typed before and after a composition`, async ({ page }) => {
    await page.setContent("<iframe></iframe>");
    const iframe = page.locator("iframe");
    await iframe.evaluate((node, { modern, script }) => {
      (node as HTMLIFrameElement).srcdoc = `<body><output></output><script>
        ${modern ? 'const PACKET_TYPES = {keyboard_event: "keyboard-event", clipboard_data: "clipboard-data"};' : ""}
        const out = document.querySelector("output");
        class XpraClient {
          connected = true;
          focused_wid = 5;
          id_to_window = {5: {metadata: {title: "xterm"}}};
          key_packets = [];
          ${modern ? "send_key_packets() { drain(); }" : ""}
          send(packet) {
            if (packet[1] === 5 && packet[3]) {
              out.textContent += packet[2] === "Insert" ? this.clipboard_buffer : packet[2];
            }
          }
        }
        window.client = new XpraClient();
        function drain() {
          while (client.key_packets.length) client.send(client.key_packets.shift());
        }
      </script><script>${script}</script>
      <script>document.addEventListener("DOMContentLoaded", () => {
        const ime = document.getElementById("labdeck-ime");
        function type(text) {
          for (const ch of text) {
            for (const down of [true, false]) client.key_packets.push(["${modern ? "keyboard-event" : "key-action"}", 5, ch, down]);
          }
        }
        function compose(text) {
          ime.dispatchEvent(new CompositionEvent("compositionstart"));
          ime.value = text;
          ime.dispatchEvent(new CompositionEvent("compositionend"));
          ime.dispatchEvent(new KeyboardEvent("keydown", {key: " "}));
        }
        // Xpra's timer has not sent the first two keys yet. The next keys also
        // arrive before the timer runs. No wall clock timing decides this order.
        type("a ");
        compose("한글");
        type(" c");
        drain();
      });</script>`;
    }, { modern, script });
    await expect(iframe.contentFrame().locator("output")).toHaveJSProperty("textContent", "a 한글 c");
  });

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
          get id_to_window() { return {5: {wid: 5, metadata: {title: out.dataset.title || "xterm"}}}; }
          _process_clipboard_token(packet) { out.dataset.received = packet[1]; }
          _process_clipboard_request(packet) { out.dataset["reply" + packet[1]] = "native"; }
          send_clipboard_string(id, selection, text) { out.dataset["reply" + id] = selection + " " + text; }
          send(packet) {
            if (out.dataset.reject && packet[1] === "PRIMARY") throw new Error("fixture");
            if (out.dataset.move && packet[1] === "PRIMARY") this.focused_wid = 6;
            if (typeof packet[1] === "string") {
              const bytes = packet[2].data?.UTF8_STRING[3] ?? packet[7];
              out.textContent += packet[0] + " " + packet[1] + " " + new TextDecoder().decode(bytes) + ";";
            } else if (packet[3]) {
              out.textContent += packet[0] + " " + packet[2] + " " + (packet[4].modifiers ?? packet[4]).join(" ") + ";";
              // Switching X11 owners may make the server ask again after the paste key.
              const selection = packet[2] === "Insert" ? "PRIMARY" : "CLIPBOARD";
              const ask = (id) => this._process_clipboard_request(["clipboard-request", id, selection,
                selection === "PRIMARY" ? "UTF8_STRING" : "text/plain"]);
              ask(1);
              this._process_clipboard_request(["clipboard-request", 2, selection, "image/png"]);
              this.focused_wid = 6;
              ask(3);
              this.focused_wid = 5;
              if (selection === "PRIMARY") this._process_clipboard_token(["copy", selection]);
              else this.connected = false;
              ask(4);
              this.connected = true;
              setTimeout(() => ask(5), 250);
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
    await expect(log).toHaveAttribute("data-reply1", "PRIMARY 한글");
    for (const id of [2, 3, 4, 5]) await expect(log).toHaveAttribute("data-reply" + id, "native");
    await log.evaluate(out => {
      out.dataset.title = "editor";
      for (let id = 1; id <= 5; id++) delete out.dataset["reply" + id];
    });
    await paste();
    const editor = sent.replace("Insert shift", "v control");
    await expect(log).toHaveText(sent + editor);
    await expect(log).toHaveAttribute("data-reply1", "CLIPBOARD 한글");
    for (const id of [2, 3, 4, 5]) await expect(log).toHaveAttribute("data-reply" + id, "native");
    await log.evaluate(out => { out.dataset.reject = "true"; });
    await paste();
    await expect(iframe).toHaveAttribute("data-failed", "true");
    // Longer than the delay before sending the paste key.
    await page.waitForTimeout(250);
    const rejected = sent + editor + `${name} CLIPBOARD 한글;`;
    await expect(log).toHaveText(rejected);

    // Losing focus between sending the text and Ctrl+V must cancel the key.
    await iframe.evaluate(node => node.removeAttribute("data-failed"));
    await log.evaluate(out => { delete out.dataset.reject; out.dataset.move = "true"; });
    await paste();
    await expect(iframe).toHaveAttribute("data-failed", "true");
    await expect(log).toHaveText(rejected + `${name} CLIPBOARD 한글;${name} PRIMARY 한글;`);
  });
}

test("a window without an icon shows no broken picture, and one that gets its icon later shows it", async ({ page }) => {
  await page.setContent("<iframe></iframe>");
  await page.locator("iframe").evaluate((node, script) => {
    (node as HTMLIFrameElement).srcdoc = `<body><script>${script}</script><img class="windowicon" src="data:image/png;base64,AAAA"></body>`;
  }, script);
  const icon = page.locator("iframe").contentFrame().locator("img.windowicon");
  await expect(icon).toBeHidden();
  await icon.evaluate((image) => ((image as HTMLImageElement).src = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7"));
  await expect(icon).toBeVisible();
});
