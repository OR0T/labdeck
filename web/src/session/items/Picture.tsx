import { createContext, memo, useContext, useState } from "react";
import { idPath, keyed } from "../../api";
import { strings } from "../../strings";

/** The pane whose conversation the items belong to; pictures are fetched through it. */
export const PaneContext = createContext("");
/** A replacement agent can put a different picture at the same byte offset. */
export const SessionContext = createContext<string | undefined>(undefined);

/** Where a picture is in the transcript: the line, the place in the message, the place in a result. */
export interface Place {
  at: number;
  block: number;
  part?: number;
}

/** A picture of the conversation. It is small until touched, then as wide as the column. */
export function Picture({ place }: { place: Place }) {
  const pane = useContext(PaneContext);
  const session = useContext(SessionContext);
  const scope = session ? `&session_id=${encodeURIComponent(session)}` : "";
  const [wide, setWide] = useState(false);
  const part = place.part === undefined ? "" : `&part=${place.part}`;
  return (
    <button className="picture" data-wide={wide} onClick={() => setWide(!wide)} aria-label={strings.chat.picture}>
      <img src={keyed(`/api/panes/${idPath(pane)}/conversation/image?at=${place.at}&block=${place.block}${part}${scope}`)} alt="" loading="lazy" />
    </button>
  );
}

/** A picture the user sent. */
export const PictureItem = memo(function PictureItem({ image }: { image: Place }) {
  return (
    <div className="item-picture">
      <Picture place={image} />
    </div>
  );
});
