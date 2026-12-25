/** Whether a key press outside a place to type would take the page back in the browser's history.
 *  In the Mac app that leaves labdeck for the screen that asks for a server. */
export function leavesPage(event: KeyboardEvent): boolean {
  if (event.key !== "Backspace" || event.metaKey || event.ctrlKey) return false;
  const path = event.composedPath();
  return !path.some(
    (node) =>
      node instanceof HTMLTextAreaElement ||
      (node instanceof HTMLInputElement && !["button", "checkbox", "radio", "range", "color", "file", "submit", "reset"].includes(node.type)) ||
      (node instanceof HTMLElement && (node.isContentEditable || node.getAttribute("contenteditable") === "true")),
  );
}

export function keepBackspace(target: Window = window) {
  target.addEventListener("keydown", (event) => {
    if (leavesPage(event)) event.preventDefault();
  });
}
