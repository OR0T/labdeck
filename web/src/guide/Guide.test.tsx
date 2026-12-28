import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HOME } from "../shell/windows";
import { strings } from "../strings";
import { GuideProvider, useGuide, Welcome } from "./Welcome";
import { matching } from "./topics";

function Page() {
  const { pathname } = useLocation();
  const guide = useGuide();
  return (
    <>
      <Welcome desktop />
      <Welcome />
      <button onClick={() => guide.open("index")}>도움말</button>
      <output>{pathname}</output>
    </>
  );
}

function visit(path = "/", desktop = true) {
  return render(<MemoryRouter initialEntries={[path]}><GuideProvider desktop={desktop}><Page /></GuideProvider></MemoryRouter>);
}

const button = (name: string) => screen.getByRole("button", { name });
const dialog = () => screen.findByRole("dialog", { name: "사용 안내" });

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));
  vi.stubGlobal("fetch", vi.fn());
  if (!HTMLDialogElement.prototype.showModal) {
    HTMLDialogElement.prototype.showModal = function () { this.open = true; };
    HTMLDialogElement.prototype.close = function () { this.open = false; };
  }
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.unstubAllGlobals();
});

describe("first steps", () => {
  it("covers all eight tools, including the names used by other layouts", () => {
    const names = strings.desktop.apps;
    expect(matching("", names).sort()).toEqual(Object.keys(HOME).sort());
    expect(matching("세션", names)).toContain("terminal");
    expect(matching("CoDeX", names)).toContain("programs");
    expect(matching("Codex", names)).toContain("terminal");
    expect(matching("파일 올리기", names)).toContain("files");
    expect(matching("파일올리기", names)).toContain("files");
    expect(matching("Codex 연결", names)).toContain("programs");
    expect(matching("라벨없음", names)).toEqual([]);
  });

  it("offers help once, keeps skip local and can replay from Settings", async () => {
    visit();
    fireEvent.click(button("건너뛰기"));
    cleanup();
    visit("/", false);
    expect(screen.queryByText("3단계 둘러보기")).not.toBeInTheDocument();
    fireEvent.click(button("도움말"));
    expect(await dialog()).toHaveTextContent("아래 메뉴");
    fireEvent.click(button("사용 안내 닫기"));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("does not interrupt a direct link or require writable local storage", async () => {
    visit("/s/example?w=1&p=2");
    expect(screen.queryByText("3단계 둘러보기")).not.toBeInTheDocument();
    const denied = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("private"); });
    try {
      fireEvent.click(button("도움말"));
      expect(await dialog()).toHaveTextContent("Dock");
      fireEvent.click(button("사용 안내 닫기"));
      expect(screen.getByText("/s/example")).toBeVisible();
    } finally {
      denied.mockRestore();
    }
  });

  it("practises without any API requests, opens a tool only on the final explicit action", async () => {
    visit();
    fireEvent.click(button("3단계 둘러보기"));
    const box = within(await dialog());
    for (const [i, action] of ["서버", "새 세션", "새 작업 공간"].entries()) {
      const next = button(i === 2 ? "기능 선택하기" : "다음");
      expect(next).toBeDisabled();
      fireEvent.click(button(action));
      expect(next).toHaveFocus();
      fireEvent.click(next);
    }
    const search = box.getByRole("searchbox");
    fireEvent.change(search, { target: { value: "no result" } });
    fireEvent.click(button("전체 보기"));
    fireEvent.change(search, { target: { value: "codex" } });
    fireEvent.click(box.getByRole("button", { name: /프로그램을 열고/ }));
    expect(box.getByText(/xpra/)).toBeVisible();
    expect(screen.getByText("/")).toBeVisible();
    expect(fetch).not.toHaveBeenCalled();
    fireEvent.click(button("프로그램 열기"));
    expect(screen.getByText("/programs")).toBeVisible();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });
});
