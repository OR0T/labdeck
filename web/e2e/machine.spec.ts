import type { Page } from "@playwright/test";
import { expect, test, type Lab } from "./fixtures";

const KB_PER_GIB = 1024 * 1024;

function machine(lab: Lab, swap = "") {
  lab.cpu(100, 100, 800);
  lab.proc("meminfo", `MemTotal: ${8 * KB_PER_GIB} kB\nMemAvailable: ${2 * KB_PER_GIB} kB\n${swap}`);
  lab.proc("loadavg", "1.50 2.25 3.00 1/200 4242\n");
}

/** A job running in the pane main:0.0, with a worker. */
function job(lab: Lab, ticks = 0) {
  const shell = Number(lab.tmux("display-message", "-p", "-t", "main:0.0", "#{pane_pid}"));
  lab.process({ pid: shell, comm: "sh", foreground: 500 });
  lab.process({ pid: 500, comm: "python", group: 500, session: shell, foreground: 500, ticks, start: 200, pages: 100, command: ["python", "train.py", "--lr", "0.1"] });
  lab.process({ pid: 501, comm: "python", group: 500, session: shell, foreground: 500, ticks, start: 210, pages: 50 });
}

const section = (page: Page, name: string) => page.getByRole("region", { name });

test("shows how much swap is used, and nothing on a machine without swap", async ({ lab, signedIn: page }) => {
  machine(lab, `SwapTotal: ${4 * KB_PER_GIB} kB\nSwapFree: ${3 * KB_PER_GIB} kB\n`);
  await page.goto(`${lab.url}/machine`);
  const use = section(page, "사용량");
  await expect(use.getByTestId("meter-swap")).toContainText("25%");
  await expect(use.getByTestId("meter-swap")).toContainText("1.0 GB / 4.0 GB");
  await expect(use.getByRole("progressbar", { name: "스왑" })).toHaveAttribute("aria-valuenow", "25");
  await expect(use.getByTestId("meter-swap").getByTestId("history")).toBeVisible();

  machine(lab);
  await expect(use.getByTestId("meter-swap")).toHaveCount(0);
  await expect(use.getByTestId("meter-memory")).toBeVisible();
});

test("shows how much of the AI subscriptions is used", async ({ lab, signedIn: page }) => {
  machine(lab);
  await page.goto(`${lab.url}/machine`);
  await expect(section(page, "사용량")).toBeVisible();
  // Nothing was left by any tool: no such part of the screen.
  await expect(section(page, "AI 사용량")).toHaveCount(0);

  const now = Math.floor(Date.now() / 1000);
  const claude = (pct: number, at: number) => ({
    current: "a",
    accounts: { a: { email: "me@example.com", plan: "Max 20x", five_hour: { pct, resets_at: now + 2 * 3600 + 90, t: at }, seven_day: { pct: 81, resets_at: now + 3 * 86400 + 3700, t: at } } },
    sessions: {},
  });
  lab.inHome(".cache/xu/claude-usage.json", JSON.stringify(claude(42.4, now - 5)));
  await page.reload();
  const use = section(page, "AI 사용량");
  await expect(use).toContainText("Claude Code");
  await expect(use).toContainText("Max 20x");
  await expect(use).not.toContainText("example.com");
  const five = use.getByTestId("meter-usage").first();
  await expect(five).toContainText("5시간");
  await expect(five).toContainText("42%");
  await expect(five).toContainText("2시간 1분 뒤 초기화");
  const week = use.getByTestId("meter-usage").nth(1);
  await expect(week).toContainText("주간");
  await expect(week).toContainText("81%");
  await expect(week).toContainText("3일 1시간 뒤 초기화");
  // Nearly used up is marked like a full disk.
  await expect(week.getByRole("progressbar")).toHaveClass(/high/);
  await expect(use).not.toContainText("전 값");

  // Numbers that have not been told again for a while say how old they are.
  lab.inHome(".cache/xu/claude-usage.json", JSON.stringify(claude(42.4, now - 2 * 3600)));
  await page.reload();
  await expect(use).toContainText("2시간 0분 전 값");
});

test("shows CPU, memory, disks and GPUs", async ({ lab, signedIn: page }) => {
  machine(lab);
  lab.gpus("0, GPU-aaa, NVIDIA GeForce RTX 2080 Ti, 37, 1024, 11264, 61\n", "GPU-aaa, 300, 1024\n");
  lab.process({ pid: 300, uid: 4242 });
  await page.goto(lab.url);
  await page.getByRole("link", { name: "서버", exact: true }).click();
  await expect(page).toHaveURL(/\/machine$/);

  const use = section(page, "사용량");
  await expect(use.getByTestId("meter-cpu")).toContainText("2코어");
  await expect(use.getByTestId("meter-cpu")).toContainText("부하 1.50");
  await expect(use.getByTestId("meter-memory")).toContainText("75%");
  await expect(use.getByTestId("meter-memory")).toContainText("6.0 GB / 8.0 GB");
  // The root comes first; `/home` and `~/workspace` follow where they are disks of their own.
  await expect(use.getByTestId("meter-disk").first()).toContainText(/^\/\d+%/);
  await expect(use.getByTestId("meter-disk").first()).toContainText("남음");

  const gpu = section(page, "GPU");
  await expect(gpu).toContainText("RTX 2080 Ti");
  await expect(gpu).toContainText("37%");
  await expect(gpu).toContainText("1.0 GB / 11 GB");
  await expect(gpu).toContainText("61°C");
  await expect(gpu).toContainText("4242");
  await expect(section(page, "사용자")).toContainText("4242");

  // The next reading shows how busy the CPU was in between.
  lab.cpu(400, 200, 1000);
  await expect(use.getByTestId("meter-cpu")).toContainText("67%", { timeout: 9000 });
  await expect(use.getByRole("progressbar", { name: "CPU" })).toHaveAttribute("aria-valuenow", "67");
});

test("a machine without GPUs has no GPU section", async ({ lab, signedIn: page }) => {
  machine(lab);
  await page.goto(`${lab.url}/machine`);
  await expect(section(page, "사용량").getByTestId("meter-memory")).toContainText("75%");
  await expect(section(page, "GPU")).toHaveCount(0);
  await expect(section(page, "내 작업")).toContainText("돌고 있는 작업이 없습니다");
});

test("lists my jobs and opens the pane of one", async ({ lab, signedIn: page }) => {
  machine(lab);
  job(lab);
  await page.goto(`${lab.url}/machine`);
  const row = section(page, "내 작업").getByTestId("job").filter({ hasText: "python train.py --lr 0.1" });
  await expect(row).toContainText("main");
  await expect(row).toContainText("프로세스 2개");
  await row.getByRole("link").click();
  await expect(page).toHaveURL(/\/s\/main/);
  await expect(page.getByTestId("terminal")).toBeVisible();
});

test("stops asking while hidden and asks at once when shown again", async ({ lab, signedIn: page }) => {
  machine(lab);
  let asked = 0;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/api/machine") asked++;
  });
  await page.goto(`${lab.url}/machine`);
  await expect(section(page, "사용량").getByTestId("meter-memory")).toContainText("75%");
  const show = (state: string) =>
    page.evaluate((value) => {
      Object.defineProperty(document, "visibilityState", { value, configurable: true });
      document.dispatchEvent(new Event("visibilitychange"));
    }, state);
  await show("hidden");
  const before = asked;
  await page.waitForTimeout(2500);
  expect(asked).toBe(before);
  await show("visible");
  await expect.poll(() => asked).toBe(before + 1);
});

test("keeps the last values when the server cannot be reached", async ({ lab, signedIn: page }) => {
  machine(lab);
  await page.goto(`${lab.url}/machine`);
  const memory = section(page, "사용량").getByTestId("meter-memory");
  await expect(memory).toContainText("75%");
  await page.route("**/api/machine", (route) => route.abort());
  await expect(page.getByRole("alert")).toBeVisible({ timeout: 9000 });
  await expect(memory).toContainText("75%");
  await page.unroute("**/api/machine");
  await expect(page.getByRole("alert")).toHaveCount(0, { timeout: 9000 });
});

test("a watched job that ends raises a notice that opens its pane", async ({ lab, signedIn: page }) => {
  machine(lab);
  job(lab);
  await page.goto(`${lab.url}/machine`);
  const row = section(page, "내 작업").getByTestId("job").filter({ hasText: "python train.py" });
  const watch = row.getByRole("button", { name: "끝나면 알림" });
  await expect(watch).toHaveAttribute("aria-pressed", "false");
  await watch.click();
  await expect(watch).toHaveAttribute("aria-pressed", "true");

  await page.goto(`${lab.url}/settings`);
  await page.waitForTimeout(1500);
  await expect(page.getByTestId("notice")).toHaveCount(0);
  lab.endProcess(500);
  lab.endProcess(501);
  const notice = page.getByTestId("notice");
  await expect(notice).toContainText("끝남", { timeout: 15000 });
  await expect(notice).toContainText("python train.py");
  await notice.getByRole("link").click();
  await expect(page).toHaveURL(/\/s\/main/);

  // It is told once.
  await page.goto(`${lab.url}/machine`);
  await expect(section(page, "내 작업")).toContainText("돌고 있는 작업이 없습니다");
  await page.waitForTimeout(11000);
  await expect(page.getByTestId("notice")).toHaveCount(0);
});

test("does not ask again while an answer is still on its way", async ({ lab, signedIn: page }) => {
  machine(lab);
  await page.goto(`${lab.url}/machine`);
  await expect(section(page, "사용량").getByTestId("meter-memory")).toContainText("75%");
  let asked = 0;
  await page.route("**/api/machine", async (route) => {
    asked++;
    await new Promise((done) => setTimeout(done, 5000));
    await route.continue().catch(() => {});
  });
  await page.waitForTimeout(4000);
  expect(asked).toBe(1);
});

test("jobs that end together are each told, and stay until dismissed", async ({ lab, signedIn: page }) => {
  machine(lab);
  job(lab);
  lab.process({ pid: 700, comm: "big", pages: 400000, command: ["big", "--run"] });
  await page.goto(`${lab.url}/machine`);
  const rows = section(page, "내 작업").getByTestId("job");
  await rows.filter({ hasText: "python train.py" }).getByRole("button", { name: /끝나면 알림/ }).click();
  await rows.filter({ hasText: "big --run" }).getByRole("button", { name: /끝나면 알림/ }).click();
  lab.endProcess(500);
  lab.endProcess(501);
  lab.endProcess(700);
  const notices = page.getByTestId("notice");
  await expect(notices).toHaveCount(2, { timeout: 15000 });
  await expect(notices.filter({ hasText: "python train.py" })).toContainText("끝남");
  await expect(notices.filter({ hasText: "big --run" })).toContainText("끝남");
  // Unlike a waiting pane, nothing else on screen says a job ended, so these do not go away by themselves.
  await page.waitForTimeout(6500);
  await page.goto(`${lab.url}/settings`);
  await expect(notices).toHaveCount(2);
  await notices.filter({ hasText: "big --run" }).getByRole("button", { name: "닫기" }).click();
  await expect(notices).toHaveCount(1);
});

test("asks again every second and draws how CPU and memory went", async ({ lab, signedIn: page }) => {
  machine(lab);
  let asked = 0;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/api/machine") asked++;
  });
  await page.goto(`${lab.url}/machine`);
  await expect(section(page, "사용량").getByTestId("meter-memory")).toContainText("75%");
  await page.waitForTimeout(3500);
  expect(asked).toBeGreaterThanOrEqual(3);
  for (const id of ["meter-cpu", "meter-memory"]) {
    const drawn = await section(page, "사용량").getByTestId(id).getByTestId("history").locator("polyline").getAttribute("points");
    expect(drawn!.split(" ").length).toBeGreaterThanOrEqual(3);
  }
});

test("each user has bars for CPU, memory and GPU memory", async ({ lab, signedIn: page }) => {
  machine(lab);
  // 2 GiB of the machine's 8 GiB.
  lab.process({ pid: 700, comm: "work", pages: (2 * KB_PER_GIB) / 4 });
  await page.goto(`${lab.url}/machine`);
  const mine = section(page, "사용자").locator(".user-row.mine");
  await expect(mine.getByRole("progressbar", { name: "메모리" })).toHaveAttribute("aria-valuenow", "25");
  await expect(mine.getByRole("progressbar", { name: "CPU" })).toHaveAttribute("aria-valuenow", "0");
  await expect(mine.getByRole("progressbar")).toHaveCount(2, { timeout: 1000 });
});

test("shows the cloud pods as the lab's monitor scanned them", async ({ lab, signedIn: page }) => {
  machine(lab);
  await page.goto(`${lab.url}/machine`);
  await expect(section(page, "사용량")).toBeVisible();
  await expect(page.getByRole("region", { name: /^pods · / })).toHaveCount(0);

  const GIB = 1024 ** 3;
  lab.pod("pod1.json", {
    pod: "pod-1-0", connected: true, err: null, scanned_at: Date.now() / 1000,
    frame: {
      cpu_used: 30, cpu_quota: 120, mem_used: 200 * GIB, mem_max: 800 * GIB,
      gpus: [
        { i: 0, util: 97, used: 120 * GIB, total: 150 * GIB, temp: 61, owners: [["kim", 1, 1]] },
        { i: 1, util: 0, used: 0, total: 150 * GIB, temp: 30, owners: [] },
      ],
      users: { kim: { cpu: 12.5, mem: 20 * GIB, gpu_mem: 120 * GIB, gpus: [0], top: "python secret.py" }, lee: { cpu: 3, mem: 2 * GIB, gpu_mem: 0, gpus: [] } },
    },
  });
  lab.pod("pod2.json", { pod: "pod-2-0", connected: false, err: "timeout", frame: null, scanned_at: Date.now() / 1000 - 3600 });

  const pod = page.getByRole("region", { name: "pods · pod-1-0" });
  await expect(pod.getByTestId("meter-pod-cpu")).toContainText("25%");
  await expect(pod.getByTestId("meter-pod-cpu")).toContainText("30 / 120코어");
  await expect(pod.getByTestId("meter-pod-memory")).toContainText("200 GB / 800 GB");
  const gpus = pod.getByTestId("pod-gpu");
  await expect(gpus).toHaveCount(2);
  await expect(gpus.first()).toContainText("97%");
  await expect(gpus.first()).toContainText("120 / 150 GB");
  await expect(gpus.first()).toContainText("kim");
  await expect(gpus.first()).toContainText("61°C");
  await expect(pod.getByTestId("pod-user").first()).toContainText("kim");
  await expect(pod).not.toContainText("secret");
  // A pod that could not be reached says so, with how old that is.
  await expect(page.getByRole("region", { name: "pods · pod-2-0" })).toContainText("연결되지 않음");
});

test("shows the license seats as the lab's monitor scanned them, the lab's own first", async ({ lab, signedIn: page }) => {
  machine(lab);
  await page.goto(`${lab.url}/machine`);
  await expect(section(page, "사용량")).toBeVisible();
  await expect(page.getByRole("region", { name: "라이선스" })).toHaveCount(0);

  lab.pod("lic.json", {
    scanned_at: Date.now() / 1000,
    sections: [
      { title: "Vendor A", server: "27000@10.0.0.9", ok: true, rows: [
        { label: "Router", ours: 0, issued: 10, inuse: 10, users: [] },
        { label: "Placer", ours: 3, issued: 30, inuse: 5, users: [["kim", 2], ["lee", 1]] },
      ] },
      { title: "Vendor B", server: "27001@10.0.0.9", ok: false, rows: [] },
      { title: "Vendor C", server: "27002@10.0.0.9", ok: false, pending: true, rows: [] },
    ],
  });

  const licenses = page.getByRole("region", { name: "라이선스" });
  // Asked for every ten seconds: a scan is made a minute or so apart.
  await expect(licenses).toContainText("우리 3석 사용 중", { timeout: 15_000 });
  const vendor = licenses.getByRole("group", { name: "Vendor A" });
  const rows = vendor.getByTestId("license");
  await expect(rows).toHaveCount(2);
  // Seats the lab holds come first, with who holds them.
  await expect(rows.first()).toContainText("Placer");
  await expect(rows.first()).toContainText("5 / 30");
  await expect(rows.first()).toContainText("25석 남음");
  await expect(rows.first()).toContainText("kim ×2, lee");
  await expect(rows.first().getByRole("progressbar", { name: "Placer" })).toHaveAttribute("aria-valuenow", "17");
  await expect(rows.nth(1)).toContainText("0석 남음");
  await expect(licenses.getByRole("group", { name: "Vendor B" })).toContainText("응답 없음");
  await expect(licenses.getByRole("group", { name: "Vendor C" })).toContainText("조회 중");
  await expect(licenses).not.toContainText("10.0.0.9");

  // Turned off in the settings, the seats are not shown.
  await page.goto(`${lab.url}/settings`);
  await page.getByRole("combobox", { name: "서버 화면의 라이선스 좌석" }).selectOption("hide");
  await page.goto(`${lab.url}/machine`);
  await expect(section(page, "사용량")).toBeVisible();
  await expect(page.getByRole("region", { name: "라이선스" })).toHaveCount(0);
});
