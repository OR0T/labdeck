import { beforeEach, describe, expect, it } from "vitest";
import { ended, unwatch, watch, watched } from "./jobs";

const job = (id: string) => ({ id, command: `run ${id}`, pane: null });

describe("watched jobs", () => {
  beforeEach(() => localStorage.clear());
  it("remembers a job once and forgets it again", () => {
    watch(job("5:1"));
    watch(job("5:1"));
    watch(job("6:2"));
    expect(watched().map((j) => j.id)).toEqual(["5:1", "6:2"]);
    unwatch("5:1");
    expect(watched().map((j) => j.id)).toEqual(["6:2"]);
  });
  it("picks the jobs that are no longer running", () => {
    const list = [job("1:1"), job("2:2"), job("3:3")];
    expect(ended(list, [true, false, false]).map((j) => j.id)).toEqual(["2:2", "3:3"]);
    // An answer of another length says nothing about these jobs.
    expect(ended(list, [false])).toEqual([]);
  });
});

describe("ended jobs", () => {
  beforeEach(() => localStorage.clear());
  it("keeps an ended job until it is dismissed, and stops watching it", async () => {
    const { dismiss, endedJobs, markEnded } = await import("./jobs");
    watch(job("5:1"));
    markEnded(job("5:1"));
    markEnded(job("5:1"));
    expect(watched()).toEqual([]);
    expect(endedJobs().map((j) => j.id)).toEqual(["5:1"]);
    dismiss("5:1");
    expect(endedJobs()).toEqual([]);
  });
});
