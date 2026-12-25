import { createContext, useContext } from "react";
import { keyed } from "../../api";

/** The file's path and stamp, for the addresses of the pictures inside it. */
export const FileOf = createContext({ path: "", stamp: "" });

export function useMedia(): (part: string) => string {
  const { path, stamp } = useContext(FileOf);
  return (part) => keyed(`/api/files/office/media?path=${encodeURIComponent(path)}&part=${encodeURIComponent(part)}&v=${stamp}`);
}

const quoted = (name: string) => `"${name.replace(/["\\]/g, "")}"`;

/** The document's own faces first, the page's Korean face for what the device lacks. */
export function fonts(...names: (string | null | undefined)[]): string {
  return [...names.filter((n): n is string => !!n).map(quoted), "var(--font-ui)"].join(", ");
}
