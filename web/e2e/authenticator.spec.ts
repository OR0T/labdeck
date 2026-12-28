import { createHmac } from "node:crypto";
import { expect, PASSWORD, test } from "./fixtures";

/** The six digits an authenticator app shows for this key now. */
function appCode(secret: string): string {
  const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  let bits = "";
  for (const letter of secret) bits += letters.indexOf(letter).toString(2).padStart(5, "0");
  const key = Buffer.from(bits.match(/.{8}/g)!.map((byte) => parseInt(byte, 2)));
  const step = Buffer.alloc(8);
  step.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30_000)));
  const hash = createHmac("sha1", key).update(step).digest();
  const at = hash[19] & 15;
  return String((hash.readUInt32BE(at) & 0x7fffffff) % 1_000_000).padStart(6, "0");
}

test("an authenticator app is added with its code and taken off with the password", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/settings`);
  const group = page.getByRole("group", { name: "인증 앱" });
  await expect(group).toContainText("등록되지 않았습니다");
  await group.getByRole("button", { name: "인증 앱 등록" }).click();
  await expect(group.getByRole("img", { name: "인증 앱으로 찍는 QR 코드" })).toBeVisible();
  const secret = (await group.getByTestId("totp-secret").innerText()).replace(/\s/g, "");
  expect(secret).toMatch(/^[A-Z2-7]{32}$/);
  await expect(group.getByRole("link", { name: "이 기기의 인증 앱에 추가" })).toHaveAttribute("href", `otpauth://totp/labdeck?secret=${secret}&issuer=labdeck`);

  await group.getByLabel("앱에 보이는 6자리").fill("000000");
  await group.getByRole("button", { name: "확인" }).click();
  await expect(group.getByRole("alert")).toContainText("인증 코드가 틀렸습니다");
  await group.getByLabel("앱에 보이는 6자리").fill(appCode(secret));
  await group.getByRole("button", { name: "확인" }).click();
  await expect(group).toContainText("등록되어 있습니다");
  await expect(group.getByTestId("totp-secret")).toHaveCount(0);
  await page.reload();
  await expect(group).toContainText("등록되어 있습니다");

  await group.getByRole("button", { name: "인증 앱 빼기" }).click();
  await group.getByLabel("비밀번호").fill("not the password");
  await group.getByRole("button", { name: "빼기", exact: true }).click();
  await expect(group.getByRole("alert")).toContainText("비밀번호가 틀렸습니다");
  await group.getByLabel("비밀번호").fill(PASSWORD);
  await group.getByRole("button", { name: "빼기", exact: true }).click();
  await expect(group).toContainText("등록되지 않았습니다");
});

test("signing in from outside asks for the app's code as well", async ({ lab, page }) => {
  let sent: unknown;
  await page.route("**/api/auth/state", (route) => route.fulfill({ json: { configured: true, authed: false, code: "asked" } }));
  await page.route("**/api/auth/login", (route) => {
    sent = route.request().postDataJSON();
    return route.fulfill({ status: 401, json: { error: "bad_sign_in", message: "비밀번호 또는 인증 코드가 틀렸습니다." } });
  });
  await page.goto(`${lab.url}/login`);
  await page.getByLabel("비밀번호").fill("some password");
  const code = page.getByLabel("인증 코드");
  await expect(code).toHaveAttribute("inputmode", "numeric");
  await expect(code).toHaveAttribute("autocomplete", "one-time-code");
  await code.fill("123456");
  await page.getByRole("button", { name: "로그인" }).click();
  await expect(page.getByRole("alert")).toContainText("비밀번호 또는 인증 코드가 틀렸습니다");
  expect(sent).toEqual({ password: "some password", code: "123456", remember: true });
});

test("outside, before an app is added, the page says where to add one", async ({ lab, page }) => {
  await page.route("**/api/auth/state", (route) => route.fulfill({ json: { configured: true, authed: false, code: "unset" } }));
  await page.goto(`${lab.url}/login`);
  await expect(page.getByRole("status")).toContainText("인증 앱을 등록");
  await expect(page.getByRole("button", { name: "로그인" })).toBeDisabled();
  await expect(page.getByLabel("인증 코드")).toHaveCount(0);
});

test("the door outside opens once an app is added, shows its address, and closes", async ({ lab, signedIn: page }) => {
  await page.goto(`${lab.url}/settings`);
  const door = page.getByRole("group", { name: "밖에서 접속" });
  await expect(door).toContainText("닫혀 있습니다");
  await door.getByRole("button", { name: "밖에서 열기" }).click();
  await expect(door.getByRole("alert")).toContainText("먼저 인증 앱을 등록");

  const group = page.getByRole("group", { name: "인증 앱" });
  await group.getByRole("button", { name: "인증 앱 등록" }).click();
  const secret = (await group.getByTestId("totp-secret").innerText()).replace(/\s/g, "");
  await group.getByLabel("앱에 보이는 6자리").fill(appCode(secret));
  await group.getByRole("button", { name: "확인" }).click();
  await expect(group).toContainText("등록되어 있습니다");

  await door.getByRole("button", { name: "밖에서 열기" }).click();
  await expect(door.getByRole("alert")).toHaveCount(0);
  await expect(door.getByRole("link", { name: "https://made-up-for-tests.trycloudflare.com" })).toBeVisible();
  await expect(door).toContainText("열려 있습니다");
  // It is still open, with the same address, when the screen is opened again.
  await page.reload();
  await expect(door.getByRole("link", { name: "https://made-up-for-tests.trycloudflare.com" })).toBeVisible();

  await door.getByRole("button", { name: "닫기" }).click();
  await expect(door).toContainText("닫혀 있습니다");
  await expect(door.getByRole("link")).toHaveCount(0);
});

test("signed out outside, the page asks for the app's code without being loaded again", async ({ lab, signedIn: page }) => {
  // The server tells of the code only a browser that is not signed in.
  await page.route("**/api/auth/state", async (route) => {
    const response = await route.fetch();
    const said = await response.json();
    await route.fulfill({ response, json: said.authed ? said : { ...said, code: "asked" } });
  });
  await page.goto(`${lab.url}/settings`);
  await page.getByRole("button", { name: "로그아웃", exact: true }).click();
  await expect(page.getByLabel("비밀번호", { exact: true })).toBeVisible();
  await expect(page.getByLabel("인증 코드")).toBeVisible();
});
