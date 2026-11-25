// Notices raised from anywhere in the app and shown in one place.

export interface Notice {
  title: string;
  text: string;
  /** Where a tap on the notice goes. */
  to: string;
}

const listeners = new Set<(notice: Notice) => void>();

export function raise(notice: Notice) {
  for (const listener of listeners) listener(notice);
}

/** Calls `listener` for every notice until the returned function is called. */
export function onNotice(listener: (notice: Notice) => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
