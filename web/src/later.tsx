import { useLayoutEffect, useState, type ComponentType, type ReactNode } from "react";

/** A component whose code is fetched when it is first shown; `waiting` stands in its place until then.
 *  React's own `lazy` does the same, but it shows what came only 300 ms after it last had
 *  something waiting on the page, however fast the code was: every window opened that much later. */
export function later<P extends object>(load: () => Promise<{ default: ComponentType<P> }>, waiting?: () => ReactNode): ComponentType<P> {
  let Found: ComponentType<P> | undefined;
  return function Later(props: P) {
    const Shown = Found;
    const [came, setCame] = useState<{ error?: unknown }>({});
    useLayoutEffect(() => {
      if (Shown) return;
      let over = false;
      load().then(
        (code) => {
          Found = code.default;
          if (!over) setCame({});
        },
        (error: unknown) => !over && setCame({ error }),
      );
      return () => {
        over = true;
      };
    }, [Shown]);
    if ("error" in came) throw came.error;
    return Shown ? <Shown {...props} /> : waiting?.();
  };
}
