import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, expect, it, vi } from "vitest";
import { strings } from "../strings";
import { FilePreviewBody } from "./FilePreviewBody";
import FileView from "./FileView";

const originalFetch = globalThis.fetch;

afterEach(() => {
  globalThis.fetch = originalFetch;
  vi.restoreAllMocks();
});

/** A server with one file of this content, opened with the view for its `kind`. */
function serve(kind: string, content: string) {
  globalThis.fetch = vi.fn().mockImplementation(async (url: RequestInfo | URL) =>
    String(url).startsWith("/api/files/text/open")
      ? new Response(JSON.stringify({ kind, dialect: null, table: null, size: 10, id: "1-1", gz: false, cut: false, symlink: false }), { headers: { "content-type": "application/json" } })
      : new Response(content, { headers: { "content-type": "text/plain; charset=utf-8", etag: '"1"' } }),
  );
}

const editor = () => screen.findByLabelText(strings.files.editing) as Promise<HTMLTextAreaElement>;
const show = (path: string) => render(<FilePreviewBody path={path} zoom={1} onZoom={() => undefined} />);

async function type(text: string) {
  fireEvent.click(await screen.findByRole("button", { name: strings.files.edit }));
  fireEvent.change(await editor(), { target: { value: text } });
}

it("keeps what was typed when the window is closed, and shows it when the file is opened again", async () => {
  serve("text", "old");
  show("/w/notes.txt");
  await type("typed for an hour");
  cleanup();
  show("/w/notes.txt");
  expect((await editor()).value).toBe("typed for an hour");
  // The file itself is as it was: leaving the editor shows it, and the text is let go.
  fireEvent.click(screen.getByRole("button", { name: strings.files.discardChanges }));
  await waitFor(() => expect(screen.getByTestId("file-text").textContent).toBe("old"));
  cleanup();
  show("/w/notes.txt");
  expect((await screen.findByTestId("file-text")).textContent).toBe("old");
});

it("keeps it for a file that opens in a view of its own", async () => {
  // Typed while the file was small text; what it is opened as may have changed since.
  serve("text", "old");
  show("/w/run.log");
  await type("typed");
  cleanup();
  serve("log", "old");
  show("/w/run.log");
  expect((await editor()).value).toBe("typed");
});

it("lets it go when the page asked and the answer was to close", async () => {
  serve("text", "old");
  vi.spyOn(window, "confirm").mockReturnValue(true);
  const view = () =>
    render(
      <MemoryRouter initialEntries={["/files/view?path=%2Fw%2Fa.txt"]}>
        <Routes>
          <Route path="files/view" element={<FileView />} />
          <Route path="files" element={<p>folder</p>} />
        </Routes>
      </MemoryRouter>,
    );
  view();
  await type("typed");
  fireEvent.click(screen.getByRole("link", { name: strings.files.toFolder }));
  await screen.findByText("folder");
  expect(window.confirm).toHaveBeenCalled();
  cleanup();
  view();
  expect((await screen.findByTestId("file-text")).textContent).toBe("old");
});
