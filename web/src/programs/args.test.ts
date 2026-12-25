import { describe, expect, it } from "vitest";
import { buildXpraUrl, formatMemory } from "./args";

describe("program sizes and addresses", () => {
  it("formats memory sizes cleanly", () => {
    expect(formatMemory(0)).toBe("0 B");
    expect(formatMemory(512)).toBe("512 B");
    expect(formatMemory(1024 * 15)).toBe("15.0 KB");
    expect(formatMemory(1024 * 1024 * 128)).toBe("128 MB");
  });

  it("builds hardened xpra URLs with Retina DPR scaling", () => {
    const retina = new URL(
      buildXpraUrl("http://xpra-abc.labdeck.localhost:8770", {
        width: 1200,
        dpr: 2,
        swapKeys: true,
        layout: "kr",
        attempt: 3,
      }),
    );
    expect(retina.pathname).toBe("/index.html");
    expect(retina.searchParams.get("floating_menu")).toBe("false");
    expect(retina.searchParams.get("sound")).toBe("false");
    expect(retina.searchParams.get("printing")).toBe("false");
    expect(retina.searchParams.get("file_transfer")).toBe("false");
    expect(retina.searchParams.get("clipboard")).toBe("true");
    expect(retina.searchParams.get("encoding")).toBe("webp");
    expect(retina.searchParams.get("swap_keys")).toBe("true");
    expect(retina.searchParams.get("keyboard_layout")).toBe("kr");
    expect(retina.searchParams.get("override_width")).toBe("2400");
    expect(retina.searchParams.get("reconnect")).toBe("false");
    expect(retina.searchParams.get("labdeck_try")).toBe("3");

    // 1x display does not set override_width
    const nonRetina = new URL(
      buildXpraUrl("http://xpra-abc.labdeck.localhost:8770", {
        width: 1200,
        dpr: 1,
        swapKeys: false,
        layout: "us",
        attempt: 1,
      }),
    );
    expect(nonRetina.searchParams.get("override_width")).toBeNull();
    expect(nonRetina.searchParams.get("swap_keys")).toBe("false");
  });
});
