import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import { BrowserRouter, Navigate, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import { api, UNAUTHORIZED } from "./api";
import { Notices } from "./notices/Notices";
import { EventsProvider, useEvents } from "./events-context";
import { HostContext } from "./host";
import { Login } from "./screens/Login";
import { PhoneShell } from "./shell/PhoneShell";
import { useViewportHeight } from "./shell/useViewportHeight";
import { useWide } from "./shell/useWide";
import { WideShell } from "./shell/WideShell";
import { strings } from "./strings";
import "./ui.css";

// Each screen is fetched when first opened, so the first paint stays small.
const Today = lazy(() => import("./screens/Today"));
const Sessions = lazy(() => import("./screens/Sessions"));
const SessionView = lazy(() => import("./screens/SessionView"));
const Files = lazy(() => import("./files/Files"));
const Machine = lazy(() => import("./machine/Machine"));
const Reviews = lazy(() => import("./reviews/Reviews"));
const ReviewFrame = lazy(() => import("./reviews/ReviewFrame"));
const Papers = lazy(() => import("./papers/Papers"));
const Reader = lazy(() => import("./papers/Reader"));
const OpenInReader = lazy(() => import("./papers/Papers").then((m) => ({ default: m.OpenInReader })));
const FileView = lazy(() => import("./files/FileView"));
const Settings = lazy(() => import("./screens/Settings").then((m) => ({ default: m.Settings })));

interface AuthState {
  configured: boolean;
  authed: boolean;
  host?: string;
}

export function App() {
  return (
    <BrowserRouter>
      <Gate />
    </BrowserRouter>
  );
}

function Gate() {
  const [auth, setAuth] = useState<AuthState | null>(null);
  const navigate = useNavigate();
  const location = useLocation();

  const check = useCallback(() => {
    api.get<AuthState>("/api/auth/state").then(setAuth, () => setTimeout(check, 2000));
  }, []);
  useEffect(check, [check]);
  useEffect(() => {
    const signedOut = () => setAuth((known) => (known ? { ...known, authed: false } : known));
    window.addEventListener(UNAUTHORIZED, signedOut);
    return () => window.removeEventListener(UNAUTHORIZED, signedOut);
  }, []);

  if (!auth) return null;
  if (!auth.authed) {
    if (location.pathname !== "/login") return <Navigate to="/login" replace state={{ from: location.pathname + location.search }} />;
    return (
      <Login
        configured={auth.configured}
        onSignedIn={() => {
          setAuth({ configured: true, authed: true });
          check(); // learns the server's name, which is only told to someone signed in
          navigate((location.state as { from?: string } | null)?.from ?? "/", { replace: true });
        }}
      />
    );
  }
  if (location.pathname === "/login") return <Navigate to="/" replace />;
  return (
    <HostContext.Provider value={auth.host ?? ""}>
      <EventsProvider>
        <Signed onSignedOut={() => setAuth({ configured: true, authed: false })} />
      </EventsProvider>
    </HostContext.Provider>
  );
}

function Signed({ onSignedOut }: { onSignedOut: () => void }) {
  const wide = useWide();
  useViewportHeight();
  return (
    <>
      <ConnectionBanner />
      <Notices />
      <Suspense fallback={null}>
        <Routes>
          <Route element={wide ? <WideShell /> : <PhoneShell />}>
            <Route index element={<Today />} />
            <Route path="sessions" element={<Sessions />} />
            <Route path="s/:session" element={<SessionView />} />
            <Route path="files" element={<Files />} />
            <Route path="files/view" element={<FileView />} />
            <Route path="machine" element={<Machine />} />
            <Route path="reviews" element={<Reviews />} />
            <Route path="reviews/open" element={<ReviewFrame />} />
            <Route path="papers" element={<Papers />} />
            <Route path="papers/view" element={<Reader />} />
            <Route path="papers/open" element={<OpenInReader />} />
            <Route path="settings" element={<Settings onSignedOut={onSignedOut} />} />
            <Route path="*" element={<Navigate to="/" replace />} />
          </Route>
        </Routes>
      </Suspense>
    </>
  );
}

/** Shown once the connection has been down for a moment, not on every blip. */
function ConnectionBanner() {
  const { connected } = useEvents();
  const [show, setShow] = useState(false);
  useEffect(() => {
    if (connected) {
      setShow(false);
      return;
    }
    const timer = setTimeout(() => setShow(true), 1000);
    return () => clearTimeout(timer);
  }, [connected]);
  return show ? (
    <div className="banner" role="status">
      {strings.reconnecting}
    </div>
  ) : null;
}
