import { useEffect, useRef, useState } from "react";
import { Link, useLocation } from "react-router-dom";
import { api, type Snapshot } from "../api";
import { useEvents } from "../events-context";
import { sessionPath } from "../session/select";
import { strings } from "../strings";
import { onNotice, raise, type Notice } from "./bus";
import { ended, unwatch, watched } from "./jobs";
import { newlyWaiting, waitingCount } from "./waiting";
import "./notices.css";

const SHOWN_MS = 5000;
const JOBS_EVERY_MS = 10_000;

/** Asks now and then whether the watched jobs still run, and tells when one ended. */
async function checkJobs() {
  const list = watched();
  if (list.length === 0) return;
  try {
    const { alive } = await api.post<{ alive: boolean[] }>("/api/machine/alive", { jobs: list.map((job) => job.id) });
    for (const job of ended(list, alive)) {
      unwatch(job.id);
      raise({
        title: strings.machine.ended,
        text: job.command,
        to: job.pane ? sessionPath(job.pane.session, job.pane.window, job.pane.pane) : "/machine",
      });
    }
  } catch {
    // Asked again next time.
  }
}

/** Tells the user, wherever they are in the app, that something needs a look. */
export function Notices() {
  const { snapshot } = useEvents();
  const location = useLocation();
  const previous = useRef<Snapshot | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);

  useEffect(() => onNotice(setNotice), []);

  useEffect(() => {
    if (!snapshot) return;
    const fresh = newlyWaiting(previous.current, snapshot);
    previous.current = snapshot;
    // A pane on screen shows its own state; a notice about it would only be in the way.
    const shown = new Set([...document.querySelectorAll<HTMLElement>("[data-pane]")].map((column) => column.dataset.pane));
    const place = fresh.find((candidate) => !shown.has(candidate.pane.id));
    if (place) {
      raise({
        title: `${place.session.name} · ${strings.state[place.agent.state]}`,
        text: place.agent.summary,
        to: sessionPath(place.session.name, place.window.id, place.pane.id),
      });
    }
  }, [snapshot]);

  useEffect(() => {
    const timer = setInterval(checkJobs, JOBS_EVERY_MS);
    return () => clearInterval(timer);
  }, []);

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
      <Link to={notice.to}>
        <span className="who">{notice.title}</span>
        <span className="what ellipsis">{notice.text}</span>
      </Link>
    </div>
  );
}
