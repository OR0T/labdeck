import { useEffect } from "react";
import { useParams, useSearchParams } from "react-router-dom";
import { remember } from "../session/remembered";
import { SessionPanel, type Target } from "../session/SessionPanel";
import { Split } from "../shell/Split";
import { useDesktop } from "../shell/layout";
import { useWide } from "../shell/useWide";

/** The session named in the address. A wide screen and a window have the sessions as tabs over it and can put a second one beside it. */
export default function SessionView() {
  const { session = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const windowed = useDesktop();
  const wide = useWide() || windowed;
  const target: Target = { session, window: params.get("w"), pane: params.get("p"), view: params.get("view") };

  function change(next: Target) {
    const query = new URLSearchParams(params);
    for (const [key, value] of [["w", next.window], ["p", next.pane], ["view", next.view]] as const) {
      if (value) query.set(key, value);
      else query.delete(key);
    }
    setParams(query, { replace: true });
    // At once: another tab can be asked for before this change is drawn.
    remember(session, query);
  }

  // A tab is found again as it was left.
  useEffect(() => remember(session, params), [session, params]);

  return wide ? <Split target={target} onChange={change} /> : <SessionPanel target={target} onChange={change} />;
}
