import { useCallback, useEffect, useState, useSyncExternalStore, type FormEvent } from "react";
import { api, ApiError, type Device } from "../api";
import { FONT_MAX, FONT_MIN, forgetUnsaved, readPref, terminalFontSize, writePref } from "../prefs";
import { strings } from "../strings";
import { useGuide } from "../guide/Welcome";
import { chooseDockSide, DOCK_SIDES, keptDockSide, onDock, type DockSide } from "../shell/dock";
import { chooseLayout, chosenLayout, onLayout, type Layout } from "../shell/layout";
import { chooseWallpaper, chosenWallpaper, putUp, WALLPAPERS, type Wallpaper } from "../shell/wallpaper";
import { chooseTheme, design, terminalTheme, theme, type Design, type TerminalTheme, type Theme } from "../theme";
import { ago } from "../time";
import { Icon } from "../files/icons";
import { Tool } from "../ui/Tool";
import { Authenticator, Outside } from "./Authenticator";
import "./screens.css";

const t = strings.settings;
const PARTS = [
  { id: "devices", label: t.devices, icon: <Icon.device /> },
  { id: "password", label: t.totp.password, icon: <Icon.lock /> },
  { id: "totp", label: t.totp.title, icon: <Icon.key /> },
  { id: "outside", label: t.outside.title, icon: <Icon.globe /> },
  { id: "look", label: t.look, icon: <Icon.look /> },
  { id: "terminal", label: t.terminal, icon: <Icon.terminal /> },
];

export function Settings({ onSignedOut }: { onSignedOut: () => void }) {
  const guide = useGuide();
  const [devices, setDevices] = useState<Device[]>([]);
  const [naming, setNaming] = useState<string | null>(null);
  const [nameError, setNameError] = useState("");
  const [fontSize, setFontSize] = useState(terminalFontSize);
  const [termTools, setTermTools] = useState(() => readPref<string>("term.tools", "auto"));
  const [licenses, setLicenses] = useState(() => readPref("machine.licenses", true));
  const [look, setLook] = useState<Theme>(theme);
  const [shape, setShape] = useState<Design>(design);
  const layout = useSyncExternalStore(onLayout, chosenLayout);
  const dockSide = useSyncExternalStore(onDock, keptDockSide);
  const [terminalLook, setTerminalLook] = useState<TerminalTheme>(terminalTheme);
  const [wallpaper, setWallpaper] = useState<Wallpaper>(chosenWallpaper);
  const [wallpaperError, setWallpaperError] = useState("");
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [error, setError] = useState("");
  const [done, setDone] = useState("");

  const load = useCallback(() => {
    api.get<Device[]>("/api/auth/devices").then(setDevices, () => {});
  }, []);
  useEffect(load, [load]);

  function changeFont(by: number) {
    const size = Math.min(FONT_MAX, Math.max(FONT_MIN, fontSize + by));
    setFontSize(size);
    writePref("terminal-font", size);
  }

  async function changePassword(event: FormEvent) {
    event.preventDefault();
    setError("");
    setDone("");
    try {
      await api.post("/api/auth/password", { current, new: next });
      setCurrent("");
      setNext("");
      setDone(t.passwordChanged);
      load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  function startNaming(label: string) {
    setNameError("");
    setNaming(label);
  }

  async function saveName(event: FormEvent) {
    event.preventDefault();
    try {
      await api.put("/api/auth/devices/current", { label: naming ?? "" });
      setNaming(null);
      load();
    } catch (e) {
      setNameError(e instanceof ApiError ? e.message : String(e));
    }
  }

  async function signOut(id: number) {
    await api.del(`/api/auth/devices/${id}`).catch(() => {});
    load();
  }

  async function signOutOthers() {
    await Promise.all(devices.filter((d) => !d.current).map((d) => api.del(`/api/auth/devices/${d.id}`).catch(() => {})));
    load();
  }

  async function logout() {
    await api.post("/api/auth/logout").catch(() => {});
    forgetUnsaved();
    onSignedOut();
  }

  return (
    <Tool
      title={t.title}
      parts={PARTS}
      className="settings"
      actions={
        <>
          <button className="btn" onClick={() => guide.open("index")}>{strings.guide.label}</button>
          <button className="btn danger" onClick={logout}>{t.logout}</button>
        </>
      }
    >
      <p className="group-label" id="devices-label" data-part="devices">
        {t.devices}
      </p>
      <div className="group">
        <ul className="device-list" aria-labelledby="devices-label">
          {devices.map((device) => (
            <li className="row" key={device.id}>
              {device.current && naming !== null ? (
                <form className="grow device-naming" onSubmit={saveName}>
                  <label className="field">
                    <input
                      aria-label={t.deviceName}
                      value={naming}
                      maxLength={40}
                      autoFocus
                      onChange={(e) => setNaming(e.target.value)}
                      onKeyDown={(e) => e.key === "Escape" && setNaming(null)}
                    />
                  </label>
                  {nameError && (
                    <div className="notice bad" role="alert">
                      {nameError}
                    </div>
                  )}
                  <div className="device-naming-actions">
                    <button type="button" className="btn" onClick={() => setNaming(null)}>
                      {strings.common.cancel}
                    </button>
                    <button className="btn primary">{strings.common.save}</button>
                  </div>
                </form>
              ) : (
                <div className="grow">
                  <div className="row-name">
                    <span className="device-name">{device.label}</span>
                    {device.current && <span className="badge">{t.thisDevice}</span>}
                  </div>
                  <div className="muted">
                    {t.lastSeen} {ago(device.seen)}
                  </div>
                </div>
              )}
              {device.current && naming === null && (
                <button className="btn" onClick={() => startNaming(device.label)}>
                  {t.renameDevice}
                </button>
              )}
              {!device.current && (
                <button className="btn danger" onClick={() => signOut(device.id)}>
                  {t.signOutDevice}
                </button>
              )}
            </li>
          ))}
        </ul>
        {devices.some((d) => !d.current) && (
          <div className="row">
            <button className="btn danger wide" onClick={signOutOthers}>
              {t.signOutOthers}
            </button>
          </div>
        )}
      </div>

      <p className="group-label" data-part="password">
        {t.password}
      </p>
      <form className="group settings-form" onSubmit={changePassword}>
        <label className="field">
          <span>{t.currentPassword}</span>
          <input type="password" value={current} onChange={(e) => setCurrent(e.target.value)} autoComplete="current-password" required />
        </label>
        <label className="field">
          <span>{t.newPassword}</span>
          <input type="password" value={next} onChange={(e) => setNext(e.target.value)} autoComplete="new-password" required />
        </label>
        {error && (
          <div className="notice bad" role="alert">
            {error}
          </div>
        )}
        {done && (
          <div className="notice good" role="status">
            {done}
          </div>
        )}
        <button className="btn primary">{t.changePassword}</button>
      </form>

      <Authenticator />
      <Outside />

      <p className="group-label" data-part="look">
        {t.look}
      </p>
      <div className="group">
        <label className="row">
          <span className="row-name">{t.theme}</span>
          <select
            value={look}
            onChange={(e) => {
              setLook(e.target.value as Theme);
              chooseTheme("theme", e.target.value);
            }}
          >
            {(["system", "light", "dark", "night", "warm"] as const).map((value) => (
              <option key={value} value={value}>
                {t.themes[value]}
              </option>
            ))}
          </select>
        </label>
        <label className="row">
          <span className="row-name">{t.design}</span>
          <select
            value={shape}
            onChange={(e) => {
              setShape(e.target.value as Design);
              chooseTheme("design", e.target.value);
            }}
          >
            {(["labdeck", "raw"] as const).map((value) => (
              <option key={value} value={value}>
                {t.designs[value]}
              </option>
            ))}
          </select>
        </label>
        <label className="row">
          <span className="row-name">{t.termTools}</span>
          <select
            aria-label={t.termTools}
            value={termTools}
            onChange={(e) => {
              writePref("term.tools", e.target.value);
              setTermTools(e.target.value);
            }}
          >
            {(["auto", "show"] as const).map((value) => (
              <option key={value} value={value}>
                {t.termToolsHow[value]}
              </option>
            ))}
          </select>
        </label>
        <label className="row">
          <span className="row-name">{t.layout}</span>
          <select aria-label={t.layout} value={layout} onChange={(e) => chooseLayout(e.target.value as Layout)}>
            {(["classic", "desktop"] as const).map((value) => (
              <option key={value} value={value}>
                {t.layouts[value]}
              </option>
            ))}
          </select>
        </label>
        <label className="row">
          <span className="row-name">{t.dockSide}</span>
          <select aria-label={t.dockSide} value={dockSide ?? ""} onChange={(e) => chooseDockSide((e.target.value || null) as DockSide | null)}>
            {/* Left to the screen: the bottom with a mouse or held upright, the left on a touch screen lying wide. */}
            <option value="">{t.dockAuto}</option>
            {DOCK_SIDES.map((value) => (
              <option key={value} value={value}>
                {t.dockSides[value]}
              </option>
            ))}
          </select>
        </label>
        <label className="row">
          <span className="row-name">{t.licenses}</span>
          <select
            aria-label={t.licenses}
            value={licenses ? "show" : "hide"}
            onChange={(e) => {
              writePref("machine.licenses", e.target.value === "show");
              setLicenses(e.target.value === "show");
            }}
          >
            {(["show", "hide"] as const).map((value) => (
              <option key={value} value={value}>
                {t.licensesHow[value]}
              </option>
            ))}
          </select>
        </label>
        {/* Behind the windows of the desktop. */}
        <div className="row">
          <span className="row-name">{t.wallpaper}</span>
          <span className="row-end">
            <select
              aria-label={t.wallpaper}
              value={wallpaper}
              onChange={(e) => {
                setWallpaper(e.target.value as Wallpaper);
                chooseWallpaper(e.target.value as Wallpaper);
              }}
            >
              {WALLPAPERS.map((value) => (
                <option key={value} value={value}>
                  {t.wallpapers[value]}
                </option>
              ))}
            </select>
            <label className="btn">
              {t.putUp}
              <input
                type="file"
                accept="image/png,image/jpeg,image/webp,image/gif"
                hidden
                onChange={(e) => {
                  const file = e.target.files?.[0];
                  e.target.value = "";
                  if (!file) return;
                  setWallpaperError("");
                  putUp(file).then(
                    () => setWallpaper("image"),
                    (failed) => setWallpaperError(failed instanceof ApiError ? failed.message : String(failed)),
                  );
                }}
              />
            </label>
          </span>
        </div>
        {wallpaperError && (
          <p className="notice bad" role="alert">
            {wallpaperError}
          </p>
        )}
      </div>

      <p className="group-label" data-part="terminal">
        {t.terminal}
      </p>
      <div className="group">
        <label className="row">
          <span className="row-name">{t.terminalTheme}</span>
          <select
            value={terminalLook}
            onChange={(e) => {
              setTerminalLook(e.target.value as TerminalTheme);
              chooseTheme("terminal-theme", e.target.value);
            }}
          >
            {(["app", "light", "dark", "night", "warm"] as const).map((value) => (
              <option key={value} value={value}>
                {t.themes[value]}
              </option>
            ))}
          </select>
        </label>
        <div className="row">
          <span className="row-name">{t.fontSize}</span>
          <div className="stepper">
            <button className="btn icon" aria-label={t.smaller} onClick={() => changeFont(-1)} disabled={fontSize <= FONT_MIN}>
              −
            </button>
            <span className="value num" data-testid="font-size">
              {fontSize}
            </span>
            <button className="btn icon" aria-label={t.larger} onClick={() => changeFont(1)} disabled={fontSize >= FONT_MAX}>
              +
            </button>
          </div>
        </div>
      </div>
    </Tool>
  );
}
