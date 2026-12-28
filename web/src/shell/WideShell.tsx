import { useEffect, useState } from "react";
import { NavLink, Outlet, useLocation, useSearchParams } from "react-router-dom";
import { readPref, writePref } from "../prefs";
import { useEvents } from "../events-context";
import { waitingAgent } from "../screens/Sessions";
import { WaitingDot } from "../session/Dot";
import { strings } from "../strings";
import "../session/session.css";
import "./shell.css";

const t = strings.session;

export function WideShell() {
  const { snapshot } = useEvents();
  const [params, setParams] = useSearchParams();
  const inSession = useLocation().pathname.startsWith("/s/");
  const beside = params.get("r");
  const sessions = [...(snapshot?.sessions ?? [])].sort((a, b) => a.name.localeCompare(b.name));

  // The whole screen for the work: the menu goes away until it is asked back.
  const [hidden, setHidden] = useState(() => readPref("menu-hidden", false));
  const toggle = () =>
    setHidden((was) => {
      writePref("menu-hidden", !was);
      return !was;
    });
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key === "\\") {
        if (event.target instanceof Element && event.target.closest("dialog")) return;
        event.preventDefault();
        event.stopPropagation();
        toggle();
      }
    };
    // Before the terminal's own field sees it as Ctrl+\.
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  function openBeside(name: string) {
    const query = new URLSearchParams(params);
    query.set("r", name);
    setParams(query, { replace: true });
  }

  return (
    <div className="shell wide">
      {hidden && (
        <button className="side-show" aria-label={strings.nav.show} title={`${strings.nav.show} (Ctrl+\\)`} onClick={toggle}>
          <span />
        </button>
      )}
      <nav className="sidebar" aria-label={strings.nav.label} hidden={hidden}>
        <div className="brand">
          {strings.appName}
          <button className="side-hide" aria-label={strings.nav.hide} title={`${strings.nav.hide} (Ctrl+\\)`} onClick={toggle}>
            ⇤
          </button>
        </div>
        <NavLink className="nav" to="/sessions">
          {strings.nav.sessions}
        </NavLink>
        <div className="side-sessions">
          {sessions.map((session) => (
            <div className="side-row" key={session.id}>
              {/* The second column stays as it is while the first one changes session. */}
              <NavLink className="nav sub" to={{ pathname: `/s/${encodeURIComponent(session.name)}`, search: beside ? `?r=${encodeURIComponent(beside)}` : "" }}>
                <span className="ellipsis">{session.name}</span>
                <WaitingDot agent={waitingAgent(session)} />
              </NavLink>
              {inSession && (
                <button className="side-beside" aria-label={t.openBesideOf(session.name)} title={t.openBeside} onClick={() => openBeside(session.name)}>
                  ◫
                </button>
              )}
            </div>
          ))}
        </div>
        <NavLink className="nav" to="/files">
          {strings.nav.files}
        </NavLink>
        <NavLink className="nav" to="/machine">
          {strings.nav.machine}
        </NavLink>
        <NavLink className="nav" to="/reviews">
          {strings.nav.reviews}
        </NavLink>
        <NavLink className="nav" to="/papers">
          {strings.nav.papers}
        </NavLink>
        <NavLink className="nav" to="/programs">
          {strings.nav.programs}
        </NavLink>
        <NavLink className="nav" to="/agents">
          {strings.nav.agents}
        </NavLink>
        <div className="spacer" />
        <NavLink className="nav" to="/settings">
          {strings.nav.settings}
        </NavLink>
      </nav>
      <main className="shell-main">
        <Outlet />
      </main>
    </div>
  );
}
