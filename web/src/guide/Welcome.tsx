import { createContext, useContext, useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { recoveredLoads } from "../ahead";
import { later } from "../later";
import { readPref, writePref } from "../prefs";
import { HOME } from "../shell/windows";
import { strings } from "../strings";
import { Dialog } from "../ui/Dialog";
import "./welcome.css";

const t = strings.guide;
// A lost connection or a new server version can strand a lazy chunk.
// A failed help request must not unmount open terminals or editors.
const Guide = later(() => import("./Guide").catch((error: unknown) => {
  if (error instanceof Error) recoveredLoads.add(error);
  return { default: GuideUnavailable };
}));

function GuideUnavailable({ onClose }: { onClose: () => void }) {
  return (
    <Dialog title={t.label} onClose={onClose}>
      <p>사용 안내를 불러오지 못했습니다. 연결을 확인한 뒤 작업을 저장하고 화면을 새로 고치세요.</p>
      <button className="btn" onClick={onClose} autoFocus>닫기</button>
    </Dialog>
  );
}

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
export function Welcome({ desktop = false, after }: { desktop?: boolean; after?: RefObject<HTMLButtonElement | null> }) {
  const guide = useGuide();
  const used = useRef(false);
  useEffect(() => {
    // The button that opened the dialog disappears with the invitation.
    if (!guide.offer && used.current && document.activeElement === document.body) after?.current?.focus();
  }, [guide.offer, after]);
  if (!guide.offer || guide.desktop !== desktop) return null;
  return (
    <section className="welcome" aria-label={t.title} onClickCapture={() => { used.current = true; }}>
      <h2>{t.title}</h2>
      <p>{t.intro}</p>
      <div className="welcome-actions">
        <button className="btn primary" onClick={() => guide.open("tour")}>{t.tour}</button>
        <button className="btn" onClick={() => guide.open("index")}>{t.index}</button>
      </div>
      <button className="welcome-skip" onClick={guide.skip}>{t.skip}</button>
    </section>
  );
}
