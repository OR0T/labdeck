import { NavLink, Outlet, useLocation } from "react-router-dom";
import { strings } from "../strings";
import { Mark } from "./marks";
import type { App } from "./windows";
import "./shell.css";

const TABS: [string, App, string][] = [
  ["/", "today", strings.nav.today],
  ["/sessions", "terminal", strings.nav.sessions],
  ["/files", "files", strings.nav.files],
  ["/machine", "machine", strings.nav.machine],
  ["/reviews", "reviews", strings.nav.reviews],
  ["/papers", "papers", strings.nav.papers],
];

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
          {TABS.map(([to, app, name]) => (
            <NavLink key={to} to={to} end={to === "/"}>
              <Mark app={app} />
              {name}
            </NavLink>
          ))}
        </nav>
      )}
    </div>
  );
}
