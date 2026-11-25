import { describe, expect, it } from "vitest";
import { ago } from "./time";

describe("ago", () => {
  const now = Date.UTC(2026, 10, 25, 12, 0, 0) / 1000;
  it("uses words for recent times and a date after a day", () => {
    expect(ago(now - 5, now)).toBe("방금");
    expect(ago(now - 59, now)).toBe("방금");
    expect(ago(now - 60, now)).toBe("1분 전");
    expect(ago(now - 3599, now)).toBe("59분 전");
    expect(ago(now - 3600, now)).toBe("1시간 전");
    expect(ago(now - 86399, now)).toBe("23시간 전");
    expect(ago(now - 3 * 86400, now)).toMatch(/^11월 2[12]일$/);
  });
  it("treats a time slightly in the future as now", () => {
    expect(ago(now + 30, now)).toBe("방금");
  });
});
