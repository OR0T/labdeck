import { useState } from "react";
import { Navigate, useSearchParams } from "react-router-dom";
import { strings } from "../strings";
import { Tool } from "../ui/Tool";
import { Back, CloseDialog } from "./parts";
import { Screen } from "./Screen";
import { workspacePath } from "./state";
import { usePrograms } from "./usePrograms";

const t = strings.programs;

/** The display all programs shared before there were workspaces, until it is closed. */
export default function ProgramView() {
  const [params] = useSearchParams();
  const id = params.get("w") ?? "old";
  const { data, change } = usePrograms();
  const [closing, setClosing] = useState(false);
  if (id !== "old") return <Navigate to={workspacePath({ id, name: params.get("name") ?? "" })} replace />;
  const old = data?.old_session;
  return (
    <>
      <Tool
        className="ws"
        title={t.oldSession}
        lead={<Back />}
        actions={
          old && (
            <button className="tb-btn danger" onClick={() => setClosing(true)}>
              {t.close}
            </button>
          )
        }
      >
        <Screen workspace="old" on={Boolean(old)} shown off={<p>{data ? t.displayOff : strings.loading}</p>} />
      </Tool>
      {closing && old && <CloseDialog id="old" name={t.oldSession} windows={old.windows} change={change} onClose={() => setClosing(false)} />}
    </>
  );
}
