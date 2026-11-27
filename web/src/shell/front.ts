import { createContext } from "react";

/** Whether what is drawn here is in the window in front; true where there are no windows. */
export const FrontContext = createContext(true);

/** The number of a tab asked for with Command (or Control and Alt) and a digit; 0 for any other key. */
export function tabKey(event: KeyboardEvent): number {
  const digit = /^Digit([1-9])$/.exec(event.code);
  return digit && (event.metaKey || (event.ctrlKey && event.altKey)) ? Number(digit[1]) : 0;
}
