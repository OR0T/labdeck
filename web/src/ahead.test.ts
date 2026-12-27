import { expect, it, vi } from "vitest";
import { fetchAhead } from "./ahead";

it("fetches the parts one after another, and stops quietly when the server is away", async () => {
  let open = 0;
  const asked: string[] = [];
  const get = vi.fn(async (path: string) => {
    asked.push(path);
    if (path === "/ahead.json") return { json: async () => ["/a.js", "/b.css", "/c.js"] };
    if (path === "/c.js") throw new TypeError("offline");
    expect(++open).toBe(1);
    return {
      arrayBuffer: async () => {
        await Promise.resolve();
        open--;
      },
    };
  });
  await fetchAhead(get as never);
  expect(asked).toEqual(["/ahead.json", "/a.js", "/b.css", "/c.js"]);
});
