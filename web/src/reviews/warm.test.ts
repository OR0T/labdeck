import { expect, it } from "vitest";
import { warmer } from "./warm";

it("outside, has each tool's tunnel started as soon as the tool is listed, once", () => {
  const asked: number[] = [];
  const warm = warmer("some-words.trycloudflare.com", (port) => asked.push(port));
  warm([8774, 8785]);
  // The list is asked for again every few seconds; a tunnel is asked for once.
  warm([8774, 8785, 8775]);
  expect(asked).toEqual([8774, 8785, 8775]);
});

it("on the machine itself there is nothing to start", () => {
  const asked: number[] = [];
  for (const host of ["localhost", "127.0.0.1", "labdeck.localhost"]) warmer(host, (port) => asked.push(port))([8774]);
  expect(asked).toEqual([]);
});
