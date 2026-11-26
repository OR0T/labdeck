import { useCallback, useEffect, useState, type FormEvent } from "react";
import { api, ApiError } from "../api";
import { strings } from "../strings";

const t = strings.settings.totp;

interface Started {
  secret: string;
  uri: string;
  svg: string;
}

/** The authenticator app whose code is asked for when signing in from outside. */
export function Authenticator() {
  const [state, setState] = useState<{ totp?: boolean; public_host?: string | null } | null>(null);
  const [started, setStarted] = useState<Started | null>(null);
  const [removing, setRemoving] = useState(false);
  const [text, setText] = useState("");
  const [error, setError] = useState("");

  const load = useCallback(() => {
    api.get<{ totp?: boolean; public_host?: string | null }>("/api/auth/state").then(setState, () => {});
  }, []);
  useEffect(load, [load]);

  const act = async (work: () => Promise<unknown>) => {
    setError("");
    try {
      await work();
      setText("");
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  };
  const confirm = (event: FormEvent) => {
    event.preventDefault();
    void act(async () => {
      await api.post("/api/auth/totp/confirm", { code: text });
      setStarted(null);
      load();
    });
  };
  const remove = (event: FormEvent) => {
    event.preventDefault();
    void act(async () => {
      await api.post("/api/auth/totp/off", { password: text });
      setRemoving(false);
      load();
    });
  };

  if (!state) return null;
  const alert = error && (
    <div className="notice bad" role="alert">
      {error}
    </div>
  );
  return (
    <>
      <p className="group-label" id="totp-label">
        {t.title}
      </p>
      <div className="group settings-form" role="group" aria-labelledby="totp-label">
        <p>{state.totp ? t.on : t.off}</p>
        {state.public_host && <p className="muted">{t.address(state.public_host)}</p>}
        {started ? (
          <form className="totp" onSubmit={confirm}>
            <p>{t.scan}</p>
            <img className="totp-qr" alt={t.qr} src={`data:image/svg+xml,${encodeURIComponent(started.svg)}`} />
            <code className="num" data-testid="totp-secret">
              {started.secret.match(/.{4}/g)!.join(" ")}
            </code>
            <a className="btn" href={started.uri}>
              {t.open}
            </a>
            <label className="field">
              <span>{t.code}</span>
              <input value={text} onChange={(e) => setText(e.target.value)} inputMode="numeric" autoComplete="one-time-code" className="num" required />
            </label>
            {alert}
            <button className="btn primary">{t.confirm}</button>
          </form>
        ) : removing ? (
          <form onSubmit={remove}>
            <p>{t.removeAsk}</p>
            <label className="field">
              <span>{t.password}</span>
              <input type="password" value={text} onChange={(e) => setText(e.target.value)} autoComplete="current-password" required />
            </label>
            {alert}
            <button className="btn danger">{t.removeYes}</button>
          </form>
        ) : state.totp ? (
          <button className="btn danger" onClick={() => setRemoving(true)}>
            {t.remove}
          </button>
        ) : (
          <>
            {alert}
            <button className="btn primary" onClick={() => void act(async () => setStarted(await api.post<Started>("/api/auth/totp/start")))}>
              {t.add}
            </button>
          </>
        )}
      </div>
    </>
  );
}
