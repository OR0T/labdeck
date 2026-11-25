import { expect, it } from "vitest";
import { ATTACH_LIMIT, fitsAttachment } from "./attach";

it("accepts attachments up to 100 MiB and no larger", () => {
  expect(ATTACH_LIMIT).toBe(100 * 1024 * 1024);
  expect(fitsAttachment(ATTACH_LIMIT)).toBe(true);
  expect(fitsAttachment(ATTACH_LIMIT + 1)).toBe(false);
});
