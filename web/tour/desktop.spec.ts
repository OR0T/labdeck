import { expect, test } from "../e2e/fixtures";
import { Film, busy, disguise, machine, shell } from "./made-up";

test("the desktop: a terminal and the server side by side", async ({ lab, page }) => {
  machine(lab);
  const rest = busy(lab);
  shell(lab);
  lab.tmux("new-session", "-d", "-s", "paper", "-n", "write", "/bin/sh");
  await lab.signIn(page);
  await disguise(page, lab);
  await page.goto(`${lab.url}/s/main`);
  const dock = page.getByRole("navigation", { name: "Dock" });
  await expect(dock).toBeAttached();
  await expect(page.getByTestId("terminal")).toHaveAttribute("data-cols", /\d+/);
  await expect(page.locator(".xterm-rows")).toContainText("lab:~/proj$");
  const film = new Film("desktop");
  await film.still(page, 900);

  for (const key of "sh train.sh") {
    lab.tmux("send-keys", "-t", "main:0.0", "-l", key);
    await film.still(page, 70);
  }
  lab.tmux("send-keys", "-t", "main:0.0", "Enter");
  await film.roll(page, 3200);
  await film.still(page, 700);

  // The terminal fills the space, so the Dock waits below it: the pointer at the bottom calls it out.
  await page.mouse.move(600, 749, { steps: 6 });
  await film.roll(page, 500);
  await dock.getByRole("button", { name: "서버" }).click();
  await expect(page.getByRole("dialog", { name: "서버" }).getByTestId("meter-memory")).toBeVisible();
  await film.roll(page, 900);
  await film.still(page, 1200);
  await page.keyboard.press("Control+Alt+ArrowRight");
  await film.roll(page, 700);
  // The terminal is brought forward by its title bar: the Dock would open another window.
  await page.getByRole("dialog", { name: "main" }).locator(".win-bar").click({ position: { x: 200, y: 10 } });
  await page.keyboard.press("Control+Alt+ArrowLeft");
  await film.roll(page, 700);
  await film.still(page, 2500);
  rest();
});
