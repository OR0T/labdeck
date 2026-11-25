/** The largest file the server stores for a message. */
export const ATTACH_LIMIT = 100 * 1024 * 1024;

export const fitsAttachment = (size: number) => size <= ATTACH_LIMIT;
