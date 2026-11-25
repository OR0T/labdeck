import { NavLink, Outlet, useLocation, useSearchParams } from "react-router-dom";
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

  function openBeside(name: string) {
    const query = new URLSearchParams(params);
    query.set("r", name);
    setParams(query, { replace: true });
  }

  return (
    <div className="shell wide">
      <nav className="sidebar" aria-label={strings.nav.label}>
        <div className="brand">{strings.appName}</div>
        <NavLink className="nav" to="/" end>
          {strings.nav.today}
        </NavLink>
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
