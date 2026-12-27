import { useEffect, useLayoutEffect } from "react";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";
import { useEvents } from "../events-context";
import { remember } from "../session/remembered";
import { moveRemembered, nameNow } from "../session/renamed";
import { SessionPanel, type Target } from "../session/SessionPanel";
import { formatBeside, parseBeside, Split } from "../shell/Split";
import { useDesktop } from "../shell/layout";
import { useWide } from "../shell/useWide";

/** The session named in the address. A wide screen and a window have the sessions as tabs over it and can put a second one beside it. */
export default function SessionView() {
  const { session: asked = "" } = useParams();
  const { snapshot } = useEvents();
  const navigate = useNavigate();
  const session = nameNow(snapshot, asked);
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

  // A session renamed, here or anywhere else, stays on screen, and the address takes its new name.
  const beside = parseBeside(params.get("r"));
  const besideName = beside && nameNow(snapshot, beside.session);
  useLayoutEffect(() => {
    if (session === asked && besideName === (beside?.session ?? null)) return;
    const query = new URLSearchParams(params);
    if (beside && besideName !== null) {
      if (besideName !== beside.session) moveRemembered(beside.session, besideName);
      query.set("r", formatBeside({ ...beside, session: besideName }));
    }
    if (session !== asked) moveRemembered(asked, session);
    navigate({ pathname: `/s/${encodeURIComponent(session)}`, search: query.toString() }, { replace: true });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session, asked, besideName, beside?.session]);

  // A tab is found again as it was left.
  useEffect(() => remember(session, params), [session, params]);

  return wide ? <Split target={target} onChange={change} /> : <SessionPanel target={target} onChange={change} />;
}
