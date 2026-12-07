import { Suspense, useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { BrowserRouter, Navigate, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import { screenRoutes } from "./screens/routes";
import { Desktop } from "./shell/Desktop";
import { chosenLayout, onLayout } from "./shell/layout";
import { api, UNAUTHORIZED } from "./api";
import { Notices } from "./notices/Notices";
import { EventsProvider, useEvents } from "./events-context";
import { HostContext } from "./host";
import { Login } from "./screens/Login";
import { PhoneShell } from "./shell/PhoneShell";
import { useViewportHeight } from "./shell/useViewportHeight";
import { useRoomForWindows, useWide } from "./shell/useWide";
import { WideShell } from "./shell/WideShell";
import { strings } from "./strings";
import "./ui.css";

interface AuthState {
  configured: boolean;
  authed: boolean;
  host?: string;
  /** Under the outside name: the authenticator app's code is asked for, or no app is added yet. */
  code?: "asked" | "unset";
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
        outside={auth.code}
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
  const room = useRoomForWindows();
  useViewportHeight();
  const layout = useSyncExternalStore(onLayout, chosenLayout);
  return (
    <>
      <ConnectionBanner />
      <Notices />
      <Suspense fallback={null}>
        {room && layout === "desktop" ? (
          <Desktop onSignedOut={onSignedOut} />
        ) : (
        <Routes>
          <Route element={wide ? <WideShell /> : <PhoneShell />}>{screenRoutes(onSignedOut)}</Route>
        </Routes>
        )}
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
