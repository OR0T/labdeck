import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";
import { api, type Item } from "../../api";
import { AssistantItem } from "./AssistantItem";
import { DiffView, diffLines } from "./DiffView";
import { QuestionItem } from "./QuestionItem";
import { ThinkingItem } from "./ThinkingItem";
import { PaneContext, PictureItem, SessionContext } from "./Picture";
import { ToolItem } from "./ToolItem";
import { UserItem } from "./UserItem";

type Tool = Extract<Item, { kind: "tool" }>;
const tool = (over: Partial<Tool>): Tool => ({
  id: "t1", ts: null, kind: "tool", name: "Bash", summary: "ls -la", input: { command: "ls -la" }, result: null, diff: null, ...over,
});

describe("AssistantItem", () => {
  it("markdown renders gfm tables and code", () => {
    const text = "| 이름 | 값 |\n|---|---|\n| lr | 0.1 |\n\n```python\nprint(1)\n```\n\n그리고 `inline` 과 ~~지움~~";
    const { container } = render(<AssistantItem text={text} />);
    expect(container.querySelector("table")).not.toBeNull();
    expect(container.querySelectorAll("td")).toHaveLength(2);
    expect(container.querySelector("pre code")?.textContent).toBe("print(1)\n");
    expect(container.querySelector("p code")?.textContent).toBe("inline");
    expect(container.querySelector("del")?.textContent).toBe("지움");
  });

  it("raw html in messages is shown as text", () => {
    const { container } = render(<AssistantItem text={'앞 <img src=x onerror="window.hacked=1"> <script>window.hacked=2</script> 뒤'} />);
    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector("script")).toBeNull();
    expect(container.textContent).toContain("<img src=x");
  });

  it("links open in a new tab with noopener", () => {
    render(<AssistantItem text="[문서](https://example.com/a)" />);
    const link = screen.getByRole("link", { name: "문서" });
    expect(link.getAttribute("target")).toBe("_blank");
    expect(link.getAttribute("rel")).toContain("noopener");
    expect(link.getAttribute("rel")).toContain("noreferrer");
  });

  it("drops links that would run script", () => {
    const { container } = render(<AssistantItem text="[x](javascript:alert(1))" />);
    expect(container.querySelector("a")?.getAttribute("href") ?? "").not.toContain("javascript:");
  });
});

describe("UserItem", () => {
  it("shows text as written, without markdown or html", () => {
    const { container } = render(<UserItem text={"# 제목 아님\n<b>굵게 아님</b>"} />);
    expect(container.querySelector("h1")).toBeNull();
    expect(container.querySelector("b")).toBeNull();
    expect(container.textContent).toContain("# 제목 아님");
  });
});

describe("DiffView", () => {
  it("diff marks removed and added lines", () => {
    const { container } = render(<DiffView parts={[{ path: "src/a.py", old: "x = 1\ny = 2\nz = 3", new: "x = 1\ny = 20\nz = 3" }]} />);
    expect(screen.getByText("src/a.py")).toBeTruthy();
    const removed = [...container.querySelectorAll(".diff-line.del")].map((e) => e.textContent);
    const added = [...container.querySelectorAll(".diff-line.add")].map((e) => e.textContent);
    expect(removed).toEqual(["-y = 2"]);
    expect(added).toEqual(["+y = 20"]);
    expect(container.querySelectorAll(".diff-line.same")).toHaveLength(2);
  });

  it("a new file is all additions", () => {
    expect(diffLines("", "a\nb")).toEqual([{ kind: "add", text: "a" }, { kind: "add", text: "b" }]);
  });

  it("falls back to whole-block replacement for very large inputs", () => {
    const old = Array.from({ length: 3000 }, (_, i) => `old ${i}`).join("\n");
    const next = Array.from({ length: 3000 }, (_, i) => `new ${i}`).join("\n");
    const lines = diffLines(old, next);
    expect(lines).toHaveLength(6000);
    expect(lines[0].kind).toBe("del");
    expect(lines[5999].kind).toBe("add");
  });
});

describe("ToolItem", () => {
  it("starts as one line and opens to input and result", () => {
    render(<ToolItem item={tool({ result: { text: "total 0", truncated: false, error: false } })} />);
    expect(screen.getByText("ls -la")).toBeTruthy();
    expect(screen.queryByText("total 0")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Bash/ }));
    expect(screen.getByText("total 0")).toBeTruthy();
    expect(screen.getByText(/"command": "ls -la"/)).toBeTruthy();
  });

  it("long tool output is collapsed until expanded", () => {
    const text = Array.from({ length: 100 }, (_, i) => `line-${i}`).join("\n");
    render(<ToolItem item={tool({ result: { text, truncated: false, error: false } })} />);
    fireEvent.click(screen.getByRole("button", { name: /Bash/ }));
    expect(screen.getByText(/line-39/)).toBeTruthy();
    expect(screen.queryByText(/line-40/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "더 보기" }));
    expect(screen.getByText(/line-99/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "더 보기" })).toBeNull();
  });

  it("marks a failed tool and says when the server cut the output", () => {
    render(<ToolItem item={tool({ result: { text: "boom", truncated: true, error: true } })} />);
    expect(screen.getByRole("img", { name: "실패" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Bash/ }));
    expect(screen.getByText(/뒷부분은 생략/)).toBeTruthy();
  });

  it("shows that a tool is still running", () => {
    render(<ToolItem item={tool({})} />);
    expect(screen.getByRole("img", { name: "실행 중" })).toBeTruthy();
  });

  it("shows an edit as a diff", () => {
    const item = tool({ name: "Edit", summary: "a.py", diff: [{ path: "a.py", old: "a", new: "b" }], result: { text: "ok", truncated: false, error: false } });
    const { container } = render(<ToolItem item={item} />);
    fireEvent.click(screen.getByRole("button", { name: /Edit/ }));
    expect(container.querySelector(".diff-line.add")?.textContent).toBe("+b");
  });
});

describe("ThinkingItem", () => {
  it("is closed until tapped", () => {
    render(<ThinkingItem text="속으로 한 생각" />);
    expect(screen.queryByText("속으로 한 생각")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "생각" }));
    expect(screen.getByText("속으로 한 생각")).toBeTruthy();
  });
});

describe("QuestionItem", () => {
  const prompts = [{ question: "어느 쪽으로 할까요?", options: [{ label: "A안", description: "빠름" }, { label: "B안", description: "정확함" }] }];
  it("lists the question and its options", () => {
    render(<QuestionItem prompts={prompts} answered={false} />);
    expect(screen.getByText("어느 쪽으로 할까요?")).toBeTruthy();
    expect(screen.getAllByRole("listitem")).toHaveLength(2);
    expect(screen.getByText("정확함")).toBeTruthy();
    expect(screen.queryByText("답함")).toBeNull();
  });
  it("says when it has been answered", () => {
    render(<QuestionItem prompts={prompts} answered />);
    expect(screen.getByText("답함")).toBeTruthy();
  });
  it("uses the Codex question id even if two questions have the same text", () => {
    render(<QuestionItem prompts={["a", "b"].map((id) => ({ ...prompts[0], id }))} answered answers={{ a: "A안", b: "B안" }} />);
    expect(screen.getAllByText(/^답함/).map((node) => node.textContent)).toEqual(["답함 · A안", "답함 · B안"]);
  });
});

describe("pictures and artifacts", () => {
  const done = { text: "", truncated: false, error: false };

  it("a picture in a tool's result shows without opening the tool", () => {
    const item = tool({ name: "Read", result: { ...done, images: [{ at: 10, block: 0, part: 1 }] } });
    const { container } = render(
      <PaneContext.Provider value="%3">
        <ToolItem item={item} />
      </PaneContext.Provider>,
    );
    expect(container.querySelector("img")?.getAttribute("src")).toBe("/api/panes/%253/conversation/image?at=10&block=0&part=1&key=");
    expect(container.querySelector(".tool-detail")).toBeNull();
  });

  it("a picture the user sent is fetched from its place in the message", () => {
    const { container } = render(
      <PaneContext.Provider value="%3">
        <PictureItem image={{ at: 99, block: 2 }} />
      </PaneContext.Provider>,
    );
    expect(container.querySelector("img")?.getAttribute("src")).toBe("/api/panes/%253/conversation/image?at=99&block=2&key=");
  });

  it("never reuses a picture URL across agent sessions in the same pane", () => {
    const picture = (id: string) => (
      <SessionContext.Provider value={id}><PictureItem image={{ at: 0, block: 1 }} /></SessionContext.Provider>
    );
    const { container, rerender } = render(picture("first"));
    const url = () => container.querySelector("img")?.getAttribute("src");
    expect(url()).toContain("&session_id=first&");
    rerender(picture("second"));
    expect(url()).toContain("&session_id=second&");
  });

  it("a published artifact is a link that opens outside the app", () => {
    const item = tool({ name: "Artifact", input: { file_path: "/made/up/report.html" }, result: { ...done, text: "Published: https://claude.ai/code/artifact/abc-123." } });
    render(<ToolItem item={item} />);
    const link = screen.getByRole("link");
    expect(link.getAttribute("href")).toBe("https://claude.ai/code/artifact/abc-123");
    expect(link.getAttribute("target")).toBe("_blank");
    expect(link.getAttribute("rel")).toContain("noopener");
    expect(link.textContent).toContain("report.html");
  });

  it("only an address at claude.ai counts as an artifact", () => {
    const item = tool({ name: "Artifact", result: { ...done, text: "see https://claude.ai.evil.example/code/artifact/abc and https://evil.example/artifact/x" } });
    render(<ToolItem item={item} />);
    expect(screen.queryByRole("link")).toBeNull();
  });

  it("a file handed over is shown with its name, looked at without leaving the talk, and downloaded", () => {
    const item = tool({ name: "SendUserFile", input: { files: ["/made/up/plot one.png", "/made/up/report.pdf", "beside.txt"], caption: "두 파일입니다" }, result: { ...done, text: "2 files delivered to user." } });
    const { container } = render(<MemoryRouter><ToolItem item={item} /></MemoryRouter>);
    expect(container.textContent).toContain("두 파일입니다");
    expect(screen.queryByRole("link")).toBeNull();
    expect(["plot one.png", "report.pdf"].map((name) => screen.getByRole("button", { name }).title)).toEqual(["/made/up/plot one.png", "/made/up/report.pdf"]);
    expect(screen.getAllByRole("button", { name: /내려받기/ })).toHaveLength(2);
    expect([...container.querySelectorAll("img")].map((img) => img.getAttribute("src"))).toEqual([expect.stringContaining("/api/files/content?path=%2Fmade%2Fup%2Fplot%20one.png")]);
  });

  it("a file that was not handed over is not offered", () => {
    const item = tool({ name: "SendUserFile", input: { files: ["/made/up/a.png"] }, result: { ...done, error: true, text: "no such file" } });
    render(<MemoryRouter><ToolItem item={item} /></MemoryRouter>);
    expect(screen.queryByRole("button", { name: "a.png" })).toBeNull();
  });

  it("a file named in an answer is looked at from it; other words, code blocks and addresses stay as they are", async () => {
    const asked: string[][] = [];
    vi.spyOn(api, "post").mockImplementation(async (_path, body) => {
      const { names } = body as { names: string[] };
      asked.push(names);
      return names.filter((name) => name.startsWith("src/")).map((name) => ({ name, path: `/made/up/${name}`, size: 1, modified: 1 })) as never;
    });
    const text = "`src/a.ts:12` [그 파일](src/b%20c.ts#L3) [d](src/d.ts:4) `gone.ts` `npm run build src/x.ts` [web](https://example.org/a.ts)\n\n```\nsrc/block.ts\n```";
    render(<MemoryRouter><PaneContext.Provider value="%1"><AssistantItem text={text} /></PaneContext.Provider></MemoryRouter>);
    await waitFor(() => expect(screen.getAllByRole("button").filter((button) => button.className === "file-name").map((button) => [button.textContent, button.title])).toEqual([
      ["src/a.ts:12", "/made/up/src/a.ts"],
      ["그 파일", "/made/up/src/b c.ts"],
      ["d", "/made/up/src/d.ts"],
    ]));
    expect(asked).toEqual([["src/a.ts", "src/b c.ts", "src/d.ts", "gone.ts"]]);
    expect(screen.getByRole("link").getAttribute("href")).toBe("https://example.org/a.ts");
    vi.restoreAllMocks();
  });
});
