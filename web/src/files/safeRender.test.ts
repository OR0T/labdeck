// @vitest-environment jsdom
import { expect, test } from "vitest";
import { sandboxHtml } from "./safeRender";

const drawn = (raw: string) => new DOMParser().parseFromString(sandboxHtml(raw), "text/html");

test.each([
  ["a whole page", "<!doctype html><html lang=\"ko\"><head><title>a</title></head><body>b</body></html>", "CSS1Compat"],
  ["a head in a comment", "<!doctype html><!-- <head> --><html><head></head><body><img src=x></body></html>", "CSS1Compat"],
  ["a comment before the doctype", "<!-- made <!doctype html> by hand -->\n<!DOCTYPE html><head></head>", "CSS1Compat"],
  ["a comment that ends at once", "<!--><img src=x> --><!doctype html>", "BackCompat"],
  ["no head", "<html><body>b</body></html>", "BackCompat"],
  ["a piece", "<p>b</p>", "BackCompat"],
])("the policy comes first in %s", (_, raw, mode) => {
  const page = drawn(raw);
  expect(page.head.firstElementChild?.getAttribute("http-equiv")).toBe("Content-Security-Policy");
  expect(page.compatMode).toBe(mode);
});

test("a page keeps its own title and language", () => {
  const page = drawn("<!doctype html><html lang=\"ko\"><head><title>a</title></head><body>b</body></html>");
  expect([page.title, page.documentElement.lang, page.body.textContent]).toEqual(["a", "ko", "b"]);
});
