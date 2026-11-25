// The palette: tools, colours, widths, undo and redo. Plain DOM, so the same palette sits
// in the reader and over another tool's pages.

import type { Tool } from "./model";
import type { Notebook } from "./notebook";
import { inkStyle } from "./style";
import { COLOURS, WIDTHS, type InkTools } from "./tools";

const TOOLS: [Tool, string][] = [["hand", "손"], ["pen", "펜"], ["marker", "형광펜"], ["eraser", "지우개"]];

export function inkToolbar(tools: InkTools, book: Notebook): { element: HTMLElement; destroy(): void } {
  inkStyle();
  const bar = document.createElement("div");
  bar.className = "ink-bar";
  bar.setAttribute("role", "toolbar");
  bar.setAttribute("aria-label", "필기 도구");

  const updates: (() => void)[] = [];
  const group = (label?: string) => {
    const element = document.createElement("span");
    element.className = "ink-group";
    if (label) {
      element.setAttribute("role", "group");
      element.setAttribute("aria-label", label);
    }
    bar.append(element);
    return element;
  };
  const button = (into: HTMLElement, label: string, text: string, press: () => void, state: (self: HTMLButtonElement) => void) => {
    const element = document.createElement("button");
    element.type = "button";
    if (text) element.textContent = text;
    else element.append(document.createElement("i"));
    if (text !== label) element.setAttribute("aria-label", label);
    element.addEventListener("click", press);
    into.append(element);
    updates.push(() => state(element));
    return element;
  };
  const pressed = (on: () => boolean) => (self: HTMLButtonElement) => self.setAttribute("aria-pressed", String(on()));

  const picks = group();
  for (const [tool, label] of TOOLS) button(picks, label, label, () => tools.pick(tool), pressed(() => tools.tool === tool));

  const colours = group("색");
  for (let n = 0; n < COLOURS.pen.length; n++) {
    button(colours, `색 ${n + 1}`, "", () => tools.setColour(n), (self) => {
      self.className = "ink-swatch";
      self.style.setProperty("--c", COLOURS[tools.shown][n]);
      pressed(() => tools.colourIndex(tools.shown) === n)(self);
    });
  }
  const widths = group("굵기");
  for (let n = 0; n < WIDTHS.pen.length; n++) {
    button(widths, `굵기 ${n + 1}`, "", () => tools.setWidth(n), (self) => {
      self.className = "ink-width";
      self.style.setProperty("--w", `${2 + n * 3}px`);
      pressed(() => tools.widthIndex(tools.shown) === n)(self);
    });
  }

  const steps = group();
  steps.classList.add("ink-steps");
  button(steps, "되돌리기", "↶", () => book.undo(), (self) => (self.disabled = !book.canUndo));
  button(steps, "다시 하기", "↷", () => book.redo(), (self) => (self.disabled = !book.canRedo));
  button(group(), "손가락으로 쓰기", "손가락", () => tools.setFinger(!tools.finger), pressed(() => tools.finger));

  const update = () => updates.forEach((one) => one());
  update();
  const stops = [tools.subscribe(update), book.subscribe(update)];
  return {
    element: bar,
    destroy() {
      for (const stop of stops) stop();
      bar.remove();
    },
  };
}
