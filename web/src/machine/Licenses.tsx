import { useEffect, useState } from "react";
import { api } from "../api";
import { strings } from "../strings";
import { lasted } from "./format";
import { Part } from "./Machine";
import { useSeen } from "../shell/seen";

const t = strings.machine;
const EVERY_MS = 10_000;
/** A scan older than this says how old it is. */
const OLD = 300;

interface Row {
  label: string;
  issued: number;
  inuse: number;
  ours: number;
  users: { name: string; seats: number }[];
}
interface Scan {
  at: number | null;
  sections: { title: string; ok: boolean; pending: boolean; rows: Row[] }[];
}

/** The EDA license seats, as the lab's monitor last scanned them. Nothing where there is no scan. */
export function Licenses() {
  const [scan, setScan] = useState<Scan>({ at: null, sections: [] });
  const seen = useSeen();
  useEffect(() => {
    if (!seen) return;
    let over = false;
    const ask = () => document.visibilityState === "visible" && void api.get<Scan>("/api/licenses").then((found) => !over && setScan(found), () => undefined);
    ask();
    const timer = setInterval(ask, EVERY_MS);
    return () => {
      over = true;
      clearInterval(timer);
    };
  }, [seen]);
  if (scan.at === null || scan.sections.length === 0) return null;
  const age = Date.now() / 1000 - scan.at;
  const ours = scan.sections.reduce((sum, section) => sum + section.rows.reduce((seats, row) => seats + row.ours, 0), 0);
  return (
    <section aria-label={t.licenses}>
      <p className="group-label">
        {t.licenses}
        <span className="pod-note">
          {t.licenseOurs(ours)}
          {age > OLD && ` · ${t.podOld(lasted(age))}`}
        </span>
      </p>
      {scan.sections.map((section) => (
        <div className="group" role="group" aria-label={section.title} key={section.title}>
          <p className="lic-vendor">
            {section.title}
            {!section.ok && <span className="pod-note">{section.pending ? t.licensePending : t.licenseDown}</span>}
          </p>
          {[...section.rows.filter((row) => row.ours > 0), ...section.rows.filter((row) => row.ours === 0)].map((row) => {
            const free = Math.max(0, row.issued - row.inuse);
            return (
              <div className={row.ours > 0 ? "lic-row" : "lic-row idle"} data-testid="license" key={row.label}>
                <span className="ellipsis">{row.label}</span>
                <Part label={row.label} share={row.issued > 0 ? row.inuse / row.issued : 0} text={`${row.inuse} / ${row.issued}`} />
                <span className={free > 0 ? "num" : "num full"}>{t.licenseFree(free)}</span>
                {row.users.length > 0 && <span className="lic-users ellipsis">{row.users.map((user) => (user.seats > 1 ? `${user.name} ×${user.seats}` : user.name)).join(", ")}</span>}
              </div>
            );
          })}
        </div>
      ))}
    </section>
  );
}
