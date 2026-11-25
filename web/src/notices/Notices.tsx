import { useEffect, useRef, useState } from "react";
import { Link, useLocation } from "react-router-dom";
import type { Snapshot } from "../api";
import { useEvents } from "../events-context";
import { sessionPath, type AgentPlace } from "../session/select";
import { strings } from "../strings";
import { newlyWaiting, waitingCount } from "./waiting";
import "./notices.css";

const SHOWN_MS = 5000;

/** Tells the user, wherever they are in the app, that a session began to wait for them. */
export function Notices() {
  const { snapshot } = useEvents();
  const location = useLocation();
  const previous = useRef<Snapshot | null>(null);
  const [notice, setNotice] = useState<AgentPlace | null>(null);

  useEffect(() => {
    if (!snapshot) return;
    const fresh = newlyWaiting(previous.current, snapshot);
    previous.current = snapshot;
    // A pane on screen shows its own state; a notice about it would only be in the way.
    const shown = new Set([...document.querySelectorAll<HTMLElement>("[data-pane]")].map((column) => column.dataset.pane));
    const elsewhere = fresh.filter((place) => !shown.has(place.pane.id));
    if (elsewhere.length > 0) setNotice(elsewhere[0]);
  }, [snapshot]);

  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(null), SHOWN_MS);
    return () => clearTimeout(timer);
  }, [notice]);

  // Going anywhere answers the notice.
  useEffect(() => setNotice(null), [location.pathname]);

  const count = waitingCount(snapshot);
  useEffect(() => {
    document.title = count > 0 ? `(${count}) ${strings.appName}` : strings.appName;
  }, [count]);

  if (!notice) return null;
  return (
    <div className="notice-toast" role="status" data-testid="notice">
      <Link to={sessionPath(notice.session.name, notice.window.id, notice.pane.id)}>
        <span className="who">
          {notice.session.name} · {strings.state[notice.agent.state]}
        </span>
        <span className="what ellipsis">{notice.agent.summary}</span>
      </Link>
    </div>
  );
}
