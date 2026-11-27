import { useParams, useSearchParams } from "react-router-dom";
import { SessionPanel, type Target } from "../session/SessionPanel";
import { Split } from "../shell/Split";
import { useWide } from "../shell/useWide";
import { SessionTabs } from "./SessionTabs";

/** The session named in the address. Wide screens have the sessions as tabs over it and can put a second one beside it. */
export default function SessionView() {
  const { session = "" } = useParams();
  const [params, setParams] = useSearchParams();
  const wide = useWide();
  const target: Target = { session, window: params.get("w"), pane: params.get("p"), view: params.get("view") };

  function change(next: Target) {
    const query = new URLSearchParams(params);
    for (const [key, value] of [["w", next.window], ["p", next.pane], ["view", next.view]] as const) {
      if (value) query.set(key, value);
      else query.delete(key);
    }
    setParams(query, { replace: true });
  }

  if (!wide) return <SessionPanel target={target} onChange={change} />;
  return (
    <div className="session-tabbed">
      <SessionTabs current={session} />
      <Split target={target} onChange={change} />
    </div>
  );
}
