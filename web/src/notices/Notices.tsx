import { useEffect, useRef, useState } from "react";
import { Link, useLocation } from "react-router-dom";
import { api, type Snapshot } from "../api";
import { useEvents } from "../events-context";
import { sessionPath } from "../session/select";
import { strings } from "../strings";
import { onNotice, raise, type Notice } from "./bus";
import { dismiss, ended, endedJobs, markEnded, watched } from "./jobs";
import { newlyWaiting, waitingCount } from "./waiting";
import "./notices.css";

const SHOWN_MS = 5000;
const JOBS_EVERY_MS = 10_000;
/** More notices than this at once would cover the screen; the oldest give way. */
const MOST = 4;

/** Asks now and then whether the watched jobs still run, and notes the ones that ended. */
async function checkJobs() {
  const list = watched();
  // Told when the app is next looked at, not while nobody can see it.
  if (list.length === 0 || document.visibilityState !== "visible") return;
  try {
    const { alive } = await api.post<{ alive: boolean[] }>("/api/machine/alive", { jobs: list.map((job) => job.id) });
    for (const job of ended(list, alive)) markEnded(job);
  } catch {
    // Asked again next time.
  }
}

/** Tells the user, wherever they are in the app, that something needs a look. */
export function Notices() {
  const { snapshot } = useEvents();
  const location = useLocation();
  const previous = useRef<Snapshot | null>(null);
  const [notices, setNotices] = useState<(Notice & { key: number })[]>([]);
  const nextKey = useRef(0);
  const drop = (key: number) => setNotices((list) => list.filter((notice) => notice.key !== key));
  // Nothing else on screen says that a job ended, so these stay, across reloads too, until
  // tapped or closed.
  const [done, setDone] = useState(endedJobs);
  const close = (id: string) => {
    dismiss(id);
    setDone(endedJobs());
  };

  useEffect(
    () =>
      onNotice((notice) => {
        const key = nextKey.current++;
        setNotices((list) => [...list, { ...notice, key }].slice(-MOST));
        setTimeout(() => drop(key), SHOWN_MS);
      }),
    [],
  );

  useEffect(() => {
    if (!snapshot) return;
    const fresh = newlyWaiting(previous.current, snapshot);
    previous.current = snapshot;
    // A pane on screen shows its own state; a notice about it would only be in the way. A window
    // put away, on another desktop, under others or small in a desktop's card shows nothing.
    const onScreen = [...document.querySelectorAll<HTMLElement>("[data-pane]")].filter((column) => !column.closest(".win[hidden], .win[data-under], .win[data-in-card]"));
    const shown = new Set(onScreen.map((column) => column.dataset.pane));
    for (const place of fresh.filter((candidate) => !shown.has(candidate.pane.id))) {
      raise({
        title: `${place.session.name} · ${strings.agentName[place.agent.kind]} · ${strings.state[place.agent.state]}`,
        text: place.agent.summary,
        to: sessionPath(place.session.name, place.window.id, place.pane.id),
      });
    }
  }, [snapshot]);

  useEffect(() => {
    const check = () => void checkJobs().then(() => setDone(endedJobs()));
    const timer = setInterval(check, JOBS_EVERY_MS);
    document.addEventListener("visibilitychange", check);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", check);
    };
  }, []);

  // Going anywhere answers the passing notices.
  useEffect(() => setNotices([]), [location.pathname]);

  const count = waitingCount(snapshot);
  useEffect(() => {
    document.title = count > 0 ? `(${count}) ${strings.appName}` : strings.appName;
  }, [count]);

  if (notices.length === 0 && done.length === 0) return null;
  return (
    <div className="notice-stack" role="status">
      {notices.map((notice) => (
        <div className="notice-toast" data-testid="notice" key={notice.key}>
          <Link to={notice.to} onClick={() => drop(notice.key)}>
            <span className="who">{notice.title}</span>
            <span className="what ellipsis">{notice.text}</span>
          </Link>
        </div>
      ))}
      {done.slice(-MOST).map((job) => (
        <div className="notice-toast" data-testid="notice" key={job.id}>
          <Link to={job.pane ? sessionPath(job.pane.session, job.pane.window, job.pane.pane) : "/machine"} onClick={() => close(job.id)}>
            <span className="who">{strings.machine.ended}</span>
            <span className="what ellipsis">{job.command}</span>
          </Link>
          <button aria-label={strings.notices.close} onClick={() => close(job.id)}>
            ×
          </button>
        </div>
      ))}
    </div>
  );
}
