// How files nobody vouches for are drawn: Markdown that fetches nothing, and HTML for a frame that
// runs nothing.

import type { Components } from "react-markdown";
import remarkGfm from "remark-gfm";

export const MD_PLUGINS = [remarkGfm];

export const SAFE_MD_COMPONENTS: Components = {
  a: ({ node: _node, ...props }) => <a {...props} target="_blank" rel="noopener noreferrer" />,
  // Never fire network requests to external servers, other localhost ports, or /api/* from untrusted Markdown files.
  img: ({ node: _node, src, alt }) => {
    if (typeof src === "string" && /^data:image\/(?:png|jpe?g|gif|webp);base64,/i.test(src)) {
      return <img src={src} alt={alt ?? ""} />;
    }
    return <span className="md-img-blocked">{alt ? `[${alt}]` : "[image]"}</span>;
  },
  table: ({ node: _node, ...props }) => (
    <div className="md-table">
      <table {...props} />
    </div>
  ),
};

export const HTML_PREVIEW_CSP =
  `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:;">`;

/** The page with a strict policy, so that its frame asks nothing of the network. It stands behind the
 *  doctype, or first of all: a browser takes what is there into the head, while a `<head>` found by
 *  searching may be one inside a comment. */
export function sandboxHtml(raw: string): string {
  const start = /^(?:\s|<!--(?!-?>)(?:(?!--!?>)[^])*--!?>)*<!doctype[^>]*>/i.exec(raw)?.[0] ?? "";
  return start + HTML_PREVIEW_CSP + raw.slice(start.length);
}
