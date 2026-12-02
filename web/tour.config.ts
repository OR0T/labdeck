import { defineConfig } from "@playwright/test";

// Takes the pictures of the README (docs/images) from a server with made-up sessions and papers:
//   cargo build -p labdeck && npm run build && npx playwright test -c tour.config.ts && python3 tour/gif.py
export default defineConfig({
  testDir: "tour",
  timeout: 60_000,
  workers: 1,
  reporter: [["list"]],
  use: { locale: "ko-KR", timezoneId: "Asia/Seoul" },
  projects: [
    { name: "desktop", testMatch: /desktop|paper/, use: { viewport: { width: 1200, height: 750 }, deviceScaleFactor: 1 } },
    { name: "phone", testMatch: /phone/, use: { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, deviceScaleFactor: 2 } },
  ],
});
