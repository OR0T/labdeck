/** A ref that keeps how tall its element is in a variable of the element around it, for what goes
 *  on under a floating bar and still has to end, or start, clear of it. */
export const measured = (name: `--${string}`) => (bar: HTMLElement | null) => {
  if (!bar || typeof ResizeObserver === "undefined") return;
  const around = bar.parentElement!;
  const tell = () => around.style.setProperty(name, `${bar.offsetHeight}px`);
  tell();
  const sizes = new ResizeObserver(tell);
  sizes.observe(bar);
  return () => sizes.disconnect();
};
