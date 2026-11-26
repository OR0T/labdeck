// How things move. Motion here only says where something came from or went: a window out of
// its icon and back into it. Short, on a curve that settles, and not at all for someone who
// asked their device for less motion.

export const DURATION = { quick: 200, window: 300 } as const;
/** Arrives a little past its place and settles, as something with weight does. */
export const SETTLE = "cubic-bezier(0.2, 0.9, 0.25, 1.08)";
/** Leaves without lingering. */
export const LEAVE = "cubic-bezier(0.4, 0, 0.8, 0.4)";

export const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

/** The frames of an element growing out of `from` (another element's place) into its own. */
function between(element: Element, from: Element): Keyframe[] {
  const [own, start] = [element.getBoundingClientRect(), from.getBoundingClientRect()];
  const dx = start.left + start.width / 2 - (own.left + own.width / 2);
  const dy = start.top + start.height / 2 - (own.top + own.height / 2);
  const scale = Math.max(0.05, Math.min(start.width / Math.max(own.width, 1), 1));
  return [
    { transform: `translate(${dx}px, ${dy}px) scale(${scale})`, opacity: 0 },
    { transform: "none", opacity: 1 },
  ];
}

/** Grows `element` out of `from`. Nothing happens without motion, or without a place to come from. */
export function arrive(element: Element, from: Element | null) {
  if (still() || !from || !element.animate) return;
  element.animate(between(element, from), { duration: DURATION.window, easing: SETTLE });
}

/** Shrinks `element` into `into`, then calls `done`. Without motion `done` is called at once. */
export function leave(element: Element | null, into: Element | null, done: () => void) {
  if (still() || !element || !into || !element.animate) return done();
  const gone = element.animate(between(element, into).reverse(), { duration: DURATION.quick, easing: LEAVE, fill: "forwards" });
  // Its last frame holds until `done` has taken the element away, and is then let go of:
  // an element that comes back later must not still be shrunk and clear.
  const end = () => {
    done();
    requestAnimationFrame(() => gone.cancel());
  };
  gone.finished.then(end, done);
}
