// Rows or columns, all one size but for those the file sizes itself: where each starts and which
// is at a place, without holding a million numbers.

export interface Axis {
  total: number;
  size: (index: number) => number;
  start: (index: number) => number;
  at: (offset: number) => number;
}

/** `sized` is runs of `[first, last, pixels]`. */
export function axis(count: number, usual: number, sized: [number, number, number][]): Axis {
  const runs: { first: number; last: number; px: number; extra: number }[] = [];
  let extra = 0;
  let after = 0;
  for (const [first, last, px] of [...sized].sort((a, b) => a[0] - b[0])) {
    const from = Math.max(first, after);
    const to = Math.min(last, count - 1);
    if (to < from) continue;
    runs.push({ first: from, last: to, px, extra });
    extra += (to - from + 1) * (px - usual);
    after = to + 1;
  }
  /** The last run starting at or before `index`. */
  const before = (index: number) => {
    let low = 0;
    let high = runs.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (runs[middle].first <= index) low = middle + 1;
      else high = middle;
    }
    return runs[low - 1];
  };
  const start = (index: number) => {
    const run = before(index);
    if (!run) return index * usual;
    return index * usual + run.extra + (Math.min(index, run.last + 1) - run.first) * (run.px - usual);
  };
  return {
    total: start(count),
    size: (index) => {
      const run = before(index);
      return run && index <= run.last ? run.px : usual;
    },
    start,
    at: (offset) => {
      let low = 0;
      let high = count - 1;
      while (low < high) {
        const middle = (low + high + 1) >> 1;
        if (start(middle) <= offset) low = middle;
        else high = middle - 1;
      }
      return low;
    },
  };
}
