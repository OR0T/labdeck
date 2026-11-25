// How the machine screen writes its numbers.

/** A share between 0 and 1 as a whole percent. */
export const percent = (share: number | null) => (share === null ? "–" : `${Math.round(share * 100)}%`);

/** How many cores are busy. */
export const cores = (count: number) => (count >= 10 ? String(Math.round(count)) : count.toFixed(1));

/** The used share, from a total and what is left of it. */
export const used = (total: number, available: number) => (total > 0 ? (total - available) / total : null);

/** The points of a line through shares between 0 and 1, for a drawing of this size. */
export function points(values: (number | null)[], width: number, height: number): string {
  if (values.length < 2) return "";
  const round = (n: number) => Math.round(n * 10) / 10;
  return values
    .map((value, at) => {
      const share = Math.min(1, Math.max(0, value ?? 0));
      return `${round((at / (values.length - 1)) * width)},${round(height - share * height)}`;
    })
    .join(" ");
}

/**
 * The order to show rows in. The server ranks anew with every sample, and rows that
 * swapped places every second could not be read, so the ranking is taken only now and then.
 */
export function ranked(shown: string[], names: string[], settle: boolean): string[] {
  if (settle) return names;
  return [...shown.filter((name) => names.includes(name)), ...names.filter((name) => !shown.includes(name))];
}

/** How long something has been running. */
export function lasted(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  if (s < 60) return `${s}초`;
  if (s < 3600) return `${Math.floor(s / 60)}분`;
  if (s < 86400) return `${Math.floor(s / 3600)}시간 ${Math.floor((s % 3600) / 60)}분`;
  return `${Math.floor(s / 86400)}일 ${Math.floor((s % 86400) / 3600)}시간`;
}
