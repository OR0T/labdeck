// Jobs the user asked to be told about when they end. Kept on this device.

import { readPref, writePref } from "../prefs";

export interface WatchedJob {
  /** The job's id from the server: pid and start time. */
  id: string;
  command: string;
  pane: { session: string; window: string; pane: string } | null;
}

const KEY = "jobs.watch";

export const watched = () => readPref<WatchedJob[]>(KEY, []);

export function watch(job: WatchedJob) {
  if (!watched().some((known) => known.id === job.id)) writePref(KEY, [...watched(), job]);
}

export function unwatch(id: string) {
  writePref(KEY, watched().filter((job) => job.id !== id));
}

const ENDED = "jobs.ended";

/** Jobs that ended and that the user has not yet been seen to notice. */
export const endedJobs = () => readPref<WatchedJob[]>(ENDED, []);

/** A watched job has ended: it is no longer watched, and is kept until dismissed. */
export function markEnded(job: WatchedJob) {
  unwatch(job.id);
  writePref(ENDED, [...endedJobs().filter((known) => known.id !== job.id), job]);
}

export function dismiss(id: string) {
  writePref(ENDED, endedJobs().filter((job) => job.id !== id));
}

/** The jobs of `list` that the server says are no longer running. */
export function ended(list: WatchedJob[], alive: boolean[]): WatchedJob[] {
  if (alive.length !== list.length) return [];
  return list.filter((_, index) => !alive[index]);
}
