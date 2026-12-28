import { createContext, useContext, useState, type ReactNode } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { later } from "../later";
import { readPref, writePref } from "../prefs";
import { Mark } from "../shell/marks";
import { HOME } from "../shell/windows";
import { strings } from "../strings";
import "./welcome.css";

const t = strings.guide;
const Guide = later(() => import("./Guide"));
type Start = "tour" | "index";
const Context = createContext({
  desktop: false,
  offer: false,
  open: (_start: Start) => {},
  skip: () => {},
});
export const useGuide = () => useContext(Context);

/** Lives outside the individual window routers. Opening a tool from Settings must leave
 *  the Settings window and any work in it intact. */
export function GuideProvider({ desktop, children }: { desktop: boolean; children: ReactNode }) {
  const location = useLocation();
  const navigate = useNavigate();
  const [offer, setOffer] = useState(() => location.pathname === "/" && !location.search && !readPref("welcome-seen", false));
  const [start, setStart] = useState<Start | null>(null);

  function skip() {
    setOffer(false);
    writePref("welcome-seen", true);
  }

  return (
    <Context.Provider value={{ desktop, offer, open: setStart, skip }}>
      {children}
      {start && (
        <Guide
          start={start}
          desktop={desktop}
          onClose={() => { setStart(null); skip(); }}
          onOpen={(app) => {
            setStart(null);
            skip();
            navigate(HOME[app], { replace: desktop });
          }}
        />
      )}
    </Context.Provider>
  );
}

/** An invitation in unused space. It never grabs focus or covers an open window. */
export function Welcome({ desktop = false }: { desktop?: boolean }) {
  const guide = useGuide();
  if (!guide.offer || guide.desktop !== desktop) return null;
  return (
    <section className="welcome" aria-label={t.title}>
      <div className="welcome-marks" aria-hidden="true">
        <Mark app="files" /><Mark app="terminal" /><Mark app="machine" />
      </div>
      <h2>{t.title}</h2>
      <p>{t.intro}</p>
      <div className="welcome-actions">
        <button className="btn primary" onClick={() => guide.open("tour")}>{t.tour}</button>
        <button className="btn" onClick={() => guide.open("index")}>{t.index}</button>
      </div>
      <small>{t.again}</small>
      <button className="welcome-skip" onClick={guide.skip}>{t.skip}</button>
    </section>
  );
}
