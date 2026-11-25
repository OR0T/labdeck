import { describe, expect, it } from "vitest";
import { arrowSequence, bytes, ctrlByte, held } from "./keys";

describe("ctrlByte", () => {
  it("maps letters in either case", () => {
    expect(ctrlByte("c")).toBe(3);
    expect(ctrlByte("C")).toBe(3);
    expect(ctrlByte("a")).toBe(1);
    expect(ctrlByte("z")).toBe(26);
  });
  it("maps the punctuation that has a control code", () => {
    expect(ctrlByte("[")).toBe(27);
    expect(ctrlByte("\\")).toBe(28);
    expect(ctrlByte("]")).toBe(29);
    expect(ctrlByte("_")).toBe(31);
    expect(ctrlByte("@")).toBe(0);
    expect(ctrlByte(" ")).toBe(0);
    expect(ctrlByte("?")).toBe(127);
  });
  it("has nothing for digits, Hangul or longer text", () => {
    expect(ctrlByte("1")).toBeNull();
    expect(ctrlByte("한")).toBeNull();
    expect(ctrlByte("ab")).toBeNull();
    expect(ctrlByte("")).toBeNull();
  });
});

describe("arrowSequence", () => {
  it("uses the normal or the application form", () => {
    expect(arrowSequence("up", false)).toBe("\x1b[A");
    expect(arrowSequence("left", false)).toBe("\x1b[D");
    expect(arrowSequence("down", true)).toBe("\x1bOB");
  });
});

describe("bytes", () => {
  it("encodes Hangul as UTF-8", () => {
    expect(Array.from(bytes("가"))).toEqual([0xea, 0xb0, 0x80]);
  });
});

describe("held", () => {
  it("keeps a last Hangul character back and lets the rest go", () => {
    expect(held("ㅎ")).toEqual(["", "ㅎ"]);
    expect(held("한ㄱ")).toEqual(["한", "ㄱ"]);
    expect(held("하나")).toEqual(["하", "나"]);
    expect(held("글 ")).toEqual(["글 ", ""]);
    expect(held("ls")).toEqual(["ls", ""]);
    expect(held("")).toEqual(["", ""]);
  });
});
