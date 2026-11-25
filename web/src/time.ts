import { strings } from "./strings";

/** "방금", "5분 전", "3시간 전", then a date. `then` is in seconds since the epoch. */
export function ago(then: number, now: number = Date.now() / 1000): string {
  const seconds = Math.max(0, now - then);
  if (seconds < 60) return strings.time.now;
  if (seconds < 3600) return strings.time.minutes(Math.floor(seconds / 60));
  if (seconds < 86400) return strings.time.hours(Math.floor(seconds / 3600));
  const date = new Date(then * 1000);
  return `${date.getMonth() + 1}월 ${date.getDate()}일`;
}
