import { memo, useState } from "react";
import { keyed, type Item } from "../../api";
import { baseName, contentUrl, isImageName } from "../../files/format";
import { useLook } from "../../files/look";
import { download } from "../../files/open";
import { strings } from "../../strings";
import { DiffView } from "./DiffView";
import { FoldButton, useFold } from "./Fold";
import { Picture } from "./Picture";

const t = strings.chat;
const SHOWN_LINES = 40;

type Tool = Extract<Item, { kind: "tool" }>;

/** The address of what the Artifact tool published. Nothing but claude.ai is taken for one. */
function published(item: Tool): string | null {
  if (item.name !== "Artifact" || !item.result || item.result.error) return null;
  return /https:\/\/claude\.ai\/(?:code\/)?artifact\/[\w-]+/.exec(item.result.text)?.[0] ?? null;
}

/** The files handed to the owner, by their whole paths, and what was said with them. */
function handed(item: Tool): { files: string[]; caption: string } | null {
  if (item.name !== "SendUserFile" || !item.result || item.result.error) return null;
  const { files, caption } = (item.input ?? {}) as { files?: unknown; caption?: unknown };
  const whole = Array.isArray(files) ? files.filter((path): path is string => typeof path === "string" && path.startsWith("/")) : [];
  return { files: whole, caption: typeof caption === "string" ? caption : "" };
}

const fileName = (input: unknown) => {
  const path = (input as { file_path?: unknown } | null)?.file_path;
  return typeof path === "string" ? (path.split("/").pop() ?? "") : "";
};

/** One tool call: a single line until opened, then what went in and what came out. */
export const ToolItem = memo(function ToolItem({ item }: { item: Tool }) {
  const [open, toggle] = useFold(item.id);
  const artifact = published(item);
  const given = handed(item);
  return (
    <div className="item-fold">
      <FoldButton open={open} onToggle={toggle}>
        <span className="fold-name num">{item.name}</span>
        <span className="fold-summary num ellipsis">{item.summary}</span>
        {item.result === null && <span className="spin" role="img" aria-label={t.running} />}
        {item.result?.error && (
          <span className="tool-failed" role="img" aria-label={t.failed}>
            !
          </span>
        )}
      </FoldButton>
      {artifact && (
        <a className="artifact" href={artifact} target="_blank" rel="noopener noreferrer">
          <span className="artifact-name ellipsis">{fileName(item.input) || t.artifact}</span>
          <span className="artifact-open">{t.artifactOpen}</span>
        </a>
      )}
      {given?.caption && <p className="handed-caption">{given.caption}</p>}
      {given?.files.map((path) => (
        <HandedFile key={path} path={path} />
      ))}
      {item.result?.images && (
        <div className="pictures">
          {item.result.images.map((place) => (
            <Picture key={`${place.at}:${place.block}:${place.part}`} place={place} />
          ))}
        </div>
      )}
      {open && (
        <div className="tool-detail">
          {item.diff ? <DiffView parts={item.diff} /> : <pre className="tool-pre">{JSON.stringify(item.input, null, 2)}</pre>}
          {item.result && <Output text={item.result.text} cut={item.result.truncated} error={item.result.error} />}
        </div>
      )}
    </div>
  );
});

/** A file handed over: a picture is shown, and any file is looked at over the talk or downloaded. */
function HandedFile({ path }: { path: string }) {
  const [look, looking] = useLook();
  const [state, setState] = useState<"there" | "unseen" | "failed">("there");
  return (
    <>
      {isImageName(path) && state === "there" && (
        <button type="button" className="handed-picture" onClick={() => look(path)} tabIndex={-1} aria-hidden="true">
          <img src={keyed(contentUrl(path))} alt="" loading="lazy" onError={() => setState("unseen")} />
        </button>
      )}
      <div className="artifact">
        <button type="button" className="artifact-name ellipsis" onClick={() => look(path)} title={path}>
          {baseName(path)}
        </button>
        <button type="button" className="artifact-open" onClick={() => void download(path).catch(() => setState("failed"))}>
          {t.handedDownload}
        </button>
      </div>
      {state === "failed" && (
        <p className="handed-caption" role="alert">
          {t.handedGone}
        </p>
      )}
      {looking}
    </>
  );
}

function Output({ text, cut, error }: { text: string; cut: boolean; error: boolean }) {
  const [all, setAll] = useState(false);
  const lines = text.split("\n");
  const long = lines.length > SHOWN_LINES;
  return (
    <>
      <pre className={error ? "tool-pre out bad" : "tool-pre out"}>{long && !all ? lines.slice(0, SHOWN_LINES).join("\n") : text}</pre>
      {long && !all && (
        <button className="more" onClick={() => setAll(true)}>
          {t.more}
        </button>
      )}
      {cut && (all || !long) && <div className="tool-cut">{t.cut}</div>}
    </>
  );
}
