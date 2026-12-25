import type { Area, Win } from "./windows";

/** Geometry of the overview strip and its desktop cards, computed deterministically from the desktop area. */
export interface StripMetrics {
  topPad: number;
  sidePad: number;
  gap: number;
  border: number;
  radius: number;
  cardW: number;
  cardH: number;
  innerW: number;
  innerH: number;
  addW: number;
  stride: number;
  totalW: number;
  startX: number;
  stripH: number;
  overflows: boolean;
  cardX: (index: number) => number;
}

const clamp = (value: number, low: number, high: number) => Math.min(Math.max(value, low), Math.max(low, high));

/** Sizes desktop cards larger when there is room, matching the desktop aspect ratio. */
export function stripMetrics(area: Area, count: number): StripMetrics {
  const n = Math.max(count, 1);
  const border = 2;
  const radius = 10;
  const topPad = 14;
  const labelGap = 6;
  const labelH = 18;
  const bottomPad = 12;
  const sidePad = 20;
  const gap = n > 6 ? 12 : 16;
  const aspect = clamp(area.w / Math.max(area.h, 1), 1.2, 2.2);
  const maxInnerH = clamp(Math.round(area.h * 0.2), 92, 152);
  const addW = clamp(Math.round((maxInnerH + 2 * border) * 0.5), 56, 84);
  const idealInnerW = Math.min(260, Math.round(maxInnerH * aspect));
  const avail = area.w - 2 * sidePad - addW - n * gap;
  const innerW = clamp(Math.min(idealInnerW, Math.floor(avail / n) - 2 * border), 108, 260);
  const innerH = Math.max(66, Math.round(innerW / aspect));
  const cardW = innerW + 2 * border;
  const cardH = innerH + 2 * border;
  const stride = cardW + gap;
  const totalW = n * cardW + addW + n * gap;
  const overflows = totalW + 2 * sidePad > area.w;
  const startX = overflows ? sidePad : Math.round((area.w - totalW) / 2);
  const stripH = topPad + cardH + labelGap + labelH + bottomPad;
  const cardX = (index: number) => startX + index * stride;
  return { topPad, sidePad, gap, border, radius, cardW, cardH, innerW, innerH, addW, stride, totalW, startX, stripH, overflows, cardX };
}

export interface CardWindowGeometry {
  left: number;
  top: number;
  scale: number;
  clipTop: number;
  clipRight: number;
  clipBottom: number;
  clipLeft: number;
  clipPath: string;
}

/** Maps a live window onto its desktop card's inner mini area without changing its layout size. */
export function cardWindowGeometry(
  win: Win,
  spaceIndex: number,
  area: Area,
  metrics: StripMetrics,
  offsetX: number,
  scrollLeft = 0,
): CardWindowGeometry {
  const rect = win.full ? { x: 0, y: 0, w: area.w, h: area.h } : { x: win.x, y: win.y, w: win.w, h: win.h };
  const scale = Math.min(metrics.innerW / Math.max(area.w, 1), metrics.innerH / Math.max(area.h, 1));
  const padX = (metrics.innerW - area.w * scale) / 2;
  const padY = (metrics.innerH - area.h * scale) / 2;
  const miniLeft = metrics.cardX(spaceIndex) - scrollLeft + metrics.border + padX + offsetX;
  const miniTop = metrics.topPad + metrics.border + padY;
  const left = miniLeft + rect.x * scale;
  const top = miniTop + rect.y * scale;
  const clipTop = Math.max(0, -rect.y);
  const clipLeft = Math.max(0, -rect.x);
  const clipRight = Math.max(0, rect.x + rect.w - area.w);
  const clipBottom = Math.max(0, rect.y + rect.h - area.h);
  const cardCorner = Math.round((metrics.radius - metrics.border) / Math.max(scale, 0.01));
  const ownCorner = win.full ? 0 : 10;
  const near = 4;
  const atTop = rect.y <= near;
  const atLeft = rect.x <= near;
  const atRight = rect.x + rect.w >= area.w - near;
  const atBottom = rect.y + rect.h >= area.h - near;
  const tl = atTop && atLeft ? cardCorner : ownCorner;
  const tr = atTop && atRight ? cardCorner : ownCorner;
  const br = atBottom && atRight ? cardCorner : ownCorner;
  const bl = atBottom && atLeft ? cardCorner : ownCorner;
  const clipPath = `inset(${clipTop}px ${clipRight}px ${clipBottom}px ${clipLeft}px round ${tl}px ${tr}px ${br}px ${bl}px)`;
  return { left, top, scale, clipTop, clipRight, clipBottom, clipLeft, clipPath };
}

export interface SlotRect {
  left: number;
  width: number;
}

/** Finds the target slot index given initial slot bounds and horizontal drag delta. */
export function targetIndexFromSlots(slots: SlotRect[], from: number, dx: number): number {
  if (from < 0 || from >= slots.length) return from;
  const center = slots[from].left + slots[from].width / 2 + dx;
  let target = from;
  for (let i = 0; i < slots.length; i++) {
    if (i === from) continue;
    const mid = slots[i].left + slots[i].width / 2;
    if (i > from && center >= mid) target = i;
    else if (i < from && center <= mid) {
      target = i;
      break;
    }
  }
  return target;
}

/** Horizontal shift in pixels for a sibling item so it makes room during a drag. */
export function dragShiftFor(index: number, from: number, to: number, step: number): number {
  if (index === from) return 0;
  if (from < to && index > from && index <= to) return -step;
  if (from > to && index >= to && index < from) return step;
  return 0;
}

/** Moves an item in a plain array without mutating the original. */
export function reorderList<T>(items: readonly T[], from: number, to: number): T[] {
  if (from === to || from < 0 || from >= items.length || to < 0 || to >= items.length) return [...items];
  const next = [...items];
  const [moved] = next.splice(from, 1);
  next.splice(to, 0, moved);
  return next;
}

/** Applies a saved key order to live items: known keys keep their order, new items follow in their original order. */
export function applyOrder<T>(items: readonly T[], keyOf: (item: T) => string, saved: readonly string[]): T[] {
  if (saved.length === 0) return [...items];
  const rank = new Map<string, number>();
  saved.forEach((key, index) => {
    if (!rank.has(key)) rank.set(key, index);
  });
  return [...items].sort((a, b) => {
    const ra = rank.get(keyOf(a));
    const rb = rank.get(keyOf(b));
    if (ra !== undefined && rb !== undefined) return ra - rb;
    if (ra !== undefined) return -1;
    if (rb !== undefined) return 1;
    return 0;
  });
}
