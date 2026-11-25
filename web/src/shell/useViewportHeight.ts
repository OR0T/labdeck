import { useEffect } from "react";

/**
 * Keeps `--app-height` equal to the part of the screen not covered by the
 * on-screen keyboard. iOS leaves the page its full height and slides it under
 * the keyboard instead, which would hide the input line at the bottom.
 */
export function useViewportHeight() {
  useEffect(() => {
    const view = window.visualViewport;
    if (!view) return;
    const apply = () => {
      document.documentElement.style.setProperty("--app-height", `${view.height}px`);
      // Undo the scroll iOS applies to bring a focused field into view.
      if (view.offsetTop > 0) window.scrollTo(0, 0);
    };
    apply();
    view.addEventListener("resize", apply);
    view.addEventListener("scroll", apply);
    return () => {
      view.removeEventListener("resize", apply);
      view.removeEventListener("scroll", apply);
      document.documentElement.style.removeProperty("--app-height");
    };
  }, []);
}
