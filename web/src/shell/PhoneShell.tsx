import { NavLink, Outlet, useLocation } from "react-router-dom";
import { strings } from "../strings";
import "./shell.css";

export function PhoneShell() {
  // Inside a session the whole screen belongs to it; the way out is its back button.
  const path = useLocation().pathname;
  const inSession = path.startsWith("/s/") || path === "/reviews/open" || path === "/papers/view";
  return (
    <div className="shell phone">
      <main className={inSession ? "shell-main" : "shell-main with-tabs"}>
        <Outlet />
      </main>
      {!inSession && (
        <nav className="tabbar" aria-label={strings.nav.label}>
          <NavLink to="/" end>
            {strings.nav.today}
          </NavLink>
          <NavLink to="/sessions">{strings.nav.sessions}</NavLink>
          <NavLink to="/files">{strings.nav.files}</NavLink>
          <NavLink to="/machine">{strings.nav.machine}</NavLink>
          <NavLink to="/reviews">{strings.nav.reviews}</NavLink>
          <NavLink to="/papers">{strings.nav.papers}</NavLink>
        </nav>
      )}
    </div>
  );
}
