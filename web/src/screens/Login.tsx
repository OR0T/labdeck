import { useState, type FormEvent } from "react";
import { api, ApiError } from "../api";
import { strings } from "../strings";
import "./screens.css";

const t = strings.login;

/** `configured` is false until a password has been set with a setup code. */
export function Login({ configured, outside, onSignedIn }: { configured: boolean; outside?: "asked" | "unset"; onSignedIn: () => void }) {
  const [appCode, setAppCode] = useState("");
  const [useCode, setUseCode] = useState(!configured);
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const [remember, setRemember] = useState(true);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError("");
    try {
      if (useCode) await api.post("/api/auth/setup", { code, password, remember });
      else await api.post("/api/auth/login", outside ? { password, code: appCode, remember } : { password, remember });
      onSignedIn();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="login">
      <form onSubmit={submit}>
        <h1>{strings.appName}</h1>
        <p className="lead">{t.lead}</p>
        {useCode && (
          <>
            <label className="field">
              <span>{t.code}</span>
              <input
                value={code}
                onChange={(e) => setCode(e.target.value)}
                autoCapitalize="characters"
                autoCorrect="off"
                autoComplete="one-time-code"
                spellCheck={false}
                className="num"
                required
              />
            </label>
            <p className="help">
              {t.codeHelpBefore}
              <code>{t.codeCommand}</code>
              {t.codeHelpAfter}
            </p>
            <details className="help">
              <summary>{t.setupHelp}</summary>
              <p>{t.setupHint}</p>
              <code>{t.localCommand}</code>
            </details>
          </>
        )}
        <label className="field">
          <span>{useCode ? t.newPassword : t.password}</span>
          <input
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete={useCode ? "new-password" : "current-password"}
            placeholder={useCode ? t.passwordHint : undefined}
            required
          />
        </label>
        {useCode && <p className="help">{configured ? t.resetHelp : t.passwordHelp}</p>}
        {!useCode && outside === "asked" && (
          <label className="field">
            <span>{t.appCode}</span>
            <input
              value={appCode}
              onChange={(e) => setAppCode(e.target.value)}
              inputMode="numeric"
              autoComplete="one-time-code"
              placeholder={t.appCodeHint}
              className="num"
              required
            />
          </label>
        )}
        {!useCode && outside === "unset" && (
          <div className="notice" role="status">
            {t.outsideUnset}
          </div>
        )}
        <label className="check">
          <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} />
          {t.remember}
        </label>
        {error && (
          <div className="notice bad" role="alert">
            {error}
          </div>
        )}
        <button className="btn primary wide" disabled={busy || (!useCode && outside === "unset")}>
          {useCode ? t.setPassword : t.submit}
        </button>
        {configured && (
          <button type="button" className="btn plain" onClick={() => { setUseCode(!useCode); setError(""); }}>
            {useCode ? t.backToPassword : t.forgot}
          </button>
        )}
      </form>
    </div>
  );
}
