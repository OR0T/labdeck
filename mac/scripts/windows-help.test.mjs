import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const read = name => readFileSync(new URL("../ui/" + name, import.meta.url), "utf8");
const html = read("windows-help.html");
const script = read("windows-help.js");

test("offline guide has local resources and working section targets", () => {
  assert.doesNotMatch(html, /(?:href|src)="(?!#|icon\.png"|windows-help\.(?:css|js)")/);
  assert.doesNotMatch(script, /__TAURI__|fetch\(|innerHTML/);
  assert.doesNotMatch(read("windows-help.css"), /@import|url\(/);
  const links = [...html.matchAll(/href="#([^"]+)"/g)].map(m => m[1]);
  assert.ok(links.length);
  assert.deepEqual(links, [...html.matchAll(/<section id="([^"]+)">/g)].map(m => m[1]));
});

// Keep the real guide text, aliases and grouping. No webview or SSH connection needed.
function guide() {
  const events = {};
  const on = (name, listener) => { events[name] = listener; };
  const controls = Object.fromEntries(["search", "clear", "print", "result", "nav"].map(id =>
    [id, { value: "", focus() {}, addEventListener: (event, fn) => on(id + event, fn) }]));
  const sections = [...html.matchAll(/<section [^>]+>([\s\S]*?)<\/section>/g)].map(([, body]) => {
    const title = { textContent: body.match(/<h2>(.*?)<\/h2>/)[1] };
    const items = [...body.matchAll(/<details( open)? data-keywords="([^"]*)">([\s\S]*?)<\/details>/g)]
      .map(([, open, keywords, content]) => ({
        open: Boolean(open), hidden: false, dataset: { keywords },
        textContent: content.replace(/<[^>]+>/g, ""), normalize() {}, querySelectorAll: () => [],
      }));
    return { hidden: false, querySelectorAll: () => items,
      querySelector: selector => selector === "h2" ? title : items.find(item => !item.hidden) };
  });
  const document = {
    querySelectorAll: () => sections, querySelector: id => controls[id], getElementById: id => controls[id],
    addEventListener: on, createTreeWalker: () => ({ nextNode: () => false }),
  };
  runInNewContext(script, { document, window: { scrollTo() {}, addEventListener: on }, NodeFilter: { SHOW_TEXT: 4 } });
  const search = value => { controls.search.value = value; events.searchinput(); };
  const items = sections.flatMap(s => s.querySelectorAll());
  return { controls, events, items, search, visible: () => items.filter(item => !item.hidden) };
}

test("search uses aliases, multiple words, mixed case and literal punctuation", () => {
  const { search, visible, controls } = guide();
  for (const query of ["CoDeX 새 세션", "코덱스", "설정코드", "LocalForward 충돌", "서버 확인 적용"]) {
    search(query);
    assert.equal(visible().length, 1, query);
    assert.ok(visible()[0].open);
  }
  search(".*[");
  assert.equal(visible().length, 0);
  assert.match(controls.result.textContent, /검색 결과가 없습니다/);
});

test("first-use searches lead to the SSH, port and login instructions, including older servers", () => {
  const { search, visible } = guide();
  for (const [query, expected] of [
    ["SSH 별칭 -p", /Host my-lab[\s\S]*Port 2222[\s\S]*새로고침/],
    ["실제 포트", /내 계정[\s\S]*8770[\s\S]*9012[\s\S]*직접 입력[\s\S]*이 PC의 포트/],
    ["인증 실패 BatchMode", /ssh -o BatchMode=yes my-lab exit/],
    ["첫로그인 설정코드", /Linux 터미널[\s\S]*~\/\.local\/bin\/labdeck setup-code[\s\S]*10분[\s\S]*10자/],
    ["안내 다시보기", /처음 연결 안내[\s\S]*로그인 후 설정 → 사용 안내[\s\S]*이전 버전[\s\S]*도움말 → Windows 사용법/],
  ]) {
    search(query);
    assert.equal(visible().length, 1, query);
    assert.match(visible()[0].textContent, expected, query);
  }
});

test("Codex help covers program-first use, switching agents and starting from a shell", () => {
  const { search, visible } = guide();
  for (const [query, steps] of [
    ["프로그램 코덱스", /새 작업 공간[\s\S]*툴 창[\s\S]*에이전트[\s\S]*Codex 시작[\s\S]*멈춤/],
    ["AI 변경", /변경[\s\S]*프로그램[\s\S]*이전 AI의 대화/],
    ["tmux Codex", /새 세션[\s\S]*codex[\s\S]*대화[\s\S]*터미널/],
  ]) {
    search(query);
    assert.equal(visible().length, 1, query);
    assert.match(visible()[0].textContent, steps, query);
  }
  assert.doesNotMatch(html, /Claude Code용입니다/);
});

test("print restores search results and Esc restores expanded topics outside IME composition", () => {
  const { search, visible, items, events } = guide();
  items[2].open = true;
  const before = items.map(i => i.open);
  search("Codex");
  events.beforeprint();
  assert.ok(visible().length === items.length && items.every(i => i.open));
  events.afterprint();
  assert.equal(visible().length, 1);
  events.keydown({ key: "Escape", isComposing: true });
  assert.equal(visible().length, 1);
  events.keydown({ key: "Escape", preventDefault() {} });
  assert.equal(visible().length, items.length);
  assert.deepEqual(items.map(i => i.open), before);
});
