import { NavLink, Outlet } from "react-router-dom";
import { strings } from "../strings";
import "./shell.css";

export function WideShell() {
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
