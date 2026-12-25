import { render, screen, fireEvent } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";
import { Sidebar } from "./Sidebar";
import { StatusBar } from "./StatusBar";
import { Toolbar } from "./Toolbar";

const noop = () => undefined;

describe("files accessibility and responsive controls", () => {
  it("gives every toolbar button an accessible name on both desktop and phone", () => {
    for (const isPhone of [false, true]) {
      const { container, unmount } = render(
        <MemoryRouter>
          <Toolbar
            path="/home/user/work"
            inTrash={false}
            canBack={true}
            canForward={false}
            canUp={true}
            view="list"
            showHidden={false}
            searchQuery=""
            searching={false}
            canUndo={true}
            isPhone={isPhone}
            isCompact={false}
            sidebarOpen={false}
            disabled={false}
            onBack={noop}
            onForward={noop}
            onUp={noop}
            onNavigate={noop}
            onToggleSidebar={noop}
            onViewChange={noop}
            onToggleHidden={noop}
            onNewFolder={noop}
            onUploadPick={noop}
            onSearchChange={noop}
            onSearchCancel={noop}
            onUndo={noop}
          />
        </MemoryRouter>,
      );
      const buttons = container.querySelectorAll("button");
      expect(buttons.length).toBeGreaterThan(4);
      buttons.forEach((btn) => {
        const name = (btn.getAttribute("aria-label") || btn.textContent || "").trim();
        expect(name.length, `button missing label (isPhone=${isPhone})`).toBeGreaterThan(0);
      });
      unmount();
    }
  });

  it("turns clickable crumbs into an editable path field and navigates on submit", () => {
    const onNavigate = vi.fn();
    render(
      <MemoryRouter>
        <Toolbar
          path="/home/user/work"
          inTrash={false}
          canBack={false}
          canForward={false}
          canUp={true}
          view="list"
          showHidden={false}
          searchQuery=""
          searching={false}
          canUndo={false}
          isPhone={false}
          isCompact={false}
          sidebarOpen={false}
          disabled={false}
          onBack={noop}
          onForward={noop}
          onUp={noop}
          onNavigate={onNavigate}
          onToggleSidebar={noop}
          onViewChange={noop}
          onToggleHidden={noop}
          onNewFolder={noop}
          onUploadPick={noop}
          onSearchChange={noop}
          onSearchCancel={noop}
          onUndo={noop}
        />
      </MemoryRouter>,
    );
    fireEvent.click(screen.getByRole("button", { name: "경로 입력" }));
    const input = screen.getByRole("textbox", { name: "이동할 경로" });
    fireEvent.change(input, { target: { value: "/var/log" } });
    fireEvent.submit(input.closest("form")!);
    expect(onNavigate).toHaveBeenCalledWith("/var/log");
  });

  it("exposes sidebar places and status bar live region", () => {
    render(
      <>
        <Sidebar
          homePath="/home/me"
          currentPath="/home/me"
          inTrash={false}
          trashCount={2}
          bookmarks={[{ path: "/data", label: "data" }]}
          recent={["/home/me/runs"]}
          onNavigate={noop}
          onOpenTrash={noop}
          onAddBookmark={noop}
          onRemoveBookmark={noop}
        />
        <StatusBar
          totalCount={120}
          selectedCount={3}
          selectedBytes={4096}
          freeBytes={1024 ** 3 * 50}
          truncated={false}
          statusNote=""
          activeTransfers={1}
          totalTransfers={2}
          transfersOpen={false}
          onToggleTransfers={noop}
        />
      </>,
    );
    expect(screen.getByRole("complementary", { name: "위치 사이드바" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /홈/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /휴지통/ })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("120개 항목");
    expect(screen.getByRole("status")).toHaveTextContent("3개 선택");
    expect(screen.getByRole("status")).toHaveTextContent("50 GB");
  });
});
