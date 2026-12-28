import { useEffect } from "react";

/** An on-screen keyboard covers far more than this; a hardware keyboard's shortcut bar covers less. */
const KEYBOARD_PX = 120;

/** Something from `from` up to the page can be scrolled by a finger that goes `down` or across. */
function scrolls(from: Element | null, down: boolean): boolean {
  for (let el = from; el && el !== document.body; el = el.parentElement) {
    const style = getComputedStyle(el);
    if (!/auto|scroll/.test(down ? style.overflowY : style.overflowX)) continue;
    // One pixel is what rounding leaves, as in the row of session tabs.
    if ((down ? el.scrollHeight - el.clientHeight : el.scrollWidth - el.clientWidth) > 1) return true;
  }
  return false;
}

/** The finger may be dragging an end of what is selected in a text field. */
function selecting(el: EventTarget | null): boolean {
  if (!(el instanceof HTMLTextAreaElement || el instanceof HTMLInputElement)) return false;
  return el === document.activeElement && el.selectionStart !== el.selectionEnd;
}

/**
 * Keeps `--app-height` equal to the part of the screen not covered by the
 * on-screen keyboard. iOS leaves the page its full height and slides it under
 * the keyboard instead, which would hide the input line at the bottom. It also lets a finger slide
 * that page about, so while the keyboard is up a finger moves only what scrolls by itself.
 */
export function useViewportHeight() {
  useEffect(() => {
    const view = window.visualViewport;
    if (!view) return;
    const apply = () => {
      // Zoomed in with two fingers, less of the page is in view, and the page is as tall as before.
      document.documentElement.style.setProperty("--app-height", `${view.height * view.scale}px`);
      document.documentElement.toggleAttribute("data-keyboard", view.scale <= 1.01 && window.innerHeight - view.height > KEYBOARD_PX);
      // Undo the scroll iOS applies to bring a focused field into view.
      if (view.offsetTop > 0) window.scrollTo(0, 0);
    };
    let from = { x: 0, y: 0 };
    const start = ({ touches: [touch] }: TouchEvent) => {
      from = { x: touch.clientX, y: touch.clientY };
    };
    const hold = (e: TouchEvent) => {
      if (e.touches.length !== 1 || !e.cancelable || view.scale > 1.01) return;
      if (window.innerHeight - view.height <= KEYBOARD_PX) return;
      const [touch] = e.touches;
      const down = Math.abs(touch.clientY - from.y) >= Math.abs(touch.clientX - from.x);
      if (!scrolls(e.target as Element, down) && !selecting(e.target)) e.preventDefault();
    };
    apply();
    document.addEventListener("touchstart", start, { passive: true });
    document.addEventListener("touchmove", hold, { passive: false });
    view.addEventListener("resize", apply);
    view.addEventListener("scroll", apply);
    return () => {
      document.removeEventListener("touchstart", start);
      document.removeEventListener("touchmove", hold);
      view.removeEventListener("resize", apply);
      view.removeEventListener("scroll", apply);
      document.documentElement.style.removeProperty("--app-height");
      document.documentElement.removeAttribute("data-keyboard");
    };
  }, []);
}
