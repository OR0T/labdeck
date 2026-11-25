import css from "./ink.css?inline";

/** Puts the handwriting styles into the page, once. */
export function inkStyle() {
  if (document.getElementById("labdeck-ink-style")) return;
  const style = document.createElement("style");
  style.id = "labdeck-ink-style";
  style.textContent = css;
  document.head.append(style);
}
