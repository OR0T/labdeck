import { useEffect, useState } from "react";
import { api } from "../api";
import { fileSize } from "../files/format";
import { strings } from "../strings";
import { lasted } from "./format";
import { Part } from "./Machine";
import { useSeen } from "../shell/seen";

const t = strings.machine;
const EVERY_MS = 60_000;
/** While they are being added up. */
const SOON_MS = 5000;

interface Home {
  name: string;
  path: string;
  uid: number;
  bytes: number;
  /** Folders left out: those that may not be read, and those on other disks. */
  closed: number;
  elsewhere: number;
  disk: number;
}
interface Found {
  at: number;
  homes: Home[];
  running: boolean;
  done: number;
  count: number;
  me: number;
}

/** How much of the disk every account's home takes up. Nothing where the server cannot tell. */
export function Homes() {
  const [found, setFound] = useState<Found | null>(null);
  const seen = useSeen();
  const running = found?.running ?? false;
  useEffect(() => {
    if (!seen) return;
    let over = false;
    const ask = () => document.visibilityState === "visible" && void api.get<Found>("/api/machine/homes").then((now) => !over && setFound(now), () => undefined);
    ask();
    const timer = setInterval(ask, running ? SOON_MS : EVERY_MS);
    return () => {
      over = true;
      clearInterval(timer);
    };
  }, [seen, running]);
  if (!found || (found.homes.length === 0 && !running)) return null;
  return (
    <section aria-label={t.homes}>
      <p className="group-label with-button">
        {t.homes}
        <span className="pod-note">{running ? t.homesRunning(found.done, found.count) : t.homesAge(lasted(Date.now() / 1000 - found.at))}</span>
        {!running && (
          <button type="button" onClick={() => void api.post<Found>("/api/machine/homes").then(setFound, () => undefined)}>
            {t.homesAnew}
          </button>
        )}
      </p>
      <div className="group">
        {found.homes.length === 0 && <p className="home-note">{t.homesFirst}</p>}
        {found.homes.map((home) => {
          const left = [home.closed > 0 && t.homesClosed(home.closed), home.elsewhere > 0 && t.homesElsewhere(home.elsewhere)].filter(Boolean).join(" · ");
          // Its own folder may not be read: all there is to tell is that.
          const unread = home.closed === 1 && home.bytes <= 4096;
          return (
            <div className={home.uid === found.me ? "home-row mine" : "home-row"} data-testid="home" title={[home.path, left].filter(Boolean).join("\n")} key={home.path}>
              <span className="ellipsis">{home.name}</span>
              {unread ? <span className="home-left">{t.homesUnread}</span> : <Part label={home.name} share={home.disk > 0 ? home.bytes / home.disk : 0} text={`${home.closed > 0 ? "≥ " : ""}${fileSize(home.bytes)}`} />}
              {left && !unread && <span className="home-left ellipsis">{left}</span>}
            </div>
          );
        })}
      </div>
    </section>
  );
}
