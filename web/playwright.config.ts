import { defineConfig, devices } from "@playwright/test";

// Chromium runs every spec. Playwright's WebKit runs datadeck.spec.ts and programs.spec.ts as an
// iPad, and the desktop's spaces, unseen windows, chat, keyboard and programs as a wide screen.
// Real Safari on the phone and iPad is checked by hand.
export default defineConfig({
  testDir: "e2e",
  timeout: 30_000,
  expect: { timeout: 5_000 },
  fullyParallel: true,
  workers: 4,
  reporter: [["list"]],
  use: { trace: "retain-on-failure", locale: "ko-KR", timezoneId: "Asia/Seoul" },
  projects: [
    { name: "phone", use: { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, deviceScaleFactor: 2 } },
    { name: "tablet", use: { viewport: { width: 1180, height: 820 }, hasTouch: true, deviceScaleFactor: 2 } },
    { name: "ipad", use: { ...devices["iPad Pro 11"] }, testMatch: /(datadeck|programs)\.spec\.ts/ },
    { name: "webkit", use: { browserName: "webkit", viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 }, testMatch: /(spaces|unseen|chat|keyboard|programs)\.spec\.ts/ },
  ],
});
