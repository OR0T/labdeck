import { useState } from "react";
import { strings } from "./strings";

const CLOSED = "labdeck.update-refused.closed";

/** A new version did not come up and the one before it runs again. Closed once per version. */
export function RefusedNote({ version, running }: { version: string; running: string }) {
  const [closed, setClosed] = useState(() => localStorage.getItem(CLOSED));
  if (closed === version) return null;
  function close() {
    localStorage.setItem(CLOSED, version);
    setClosed(version);
  }
  return (
    <div className="banner" role="alert">
      {strings.updateRefused(version, running)}{" "}
      <button className="btn" onClick={close}>
        {strings.notices.close}
      </button>
    </div>
  );
}
