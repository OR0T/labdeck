import { defineConfig } from "@playwright/test";

// Chromium only: it is what installs on this server (Ubuntu 20.04, no root).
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
  ],
});
