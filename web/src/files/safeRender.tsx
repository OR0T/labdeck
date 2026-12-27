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

/** Injects a strict CSP meta tag into untrusted HTML preview content so sandboxed iframes make zero network requests. */
export function sandboxHtml(raw: string): string {
  if (/<head[\s>]/i.test(raw)) {
    return raw.replace(/<head([^>]*)>/i, `<head$1>${HTML_PREVIEW_CSP}`);
  }
  if (/<html[\s>]/i.test(raw)) {
    return raw.replace(/<html([^>]*)>/i, `<html$1><head>${HTML_PREVIEW_CSP}</head>`);
  }
  if (/^\s*<!doctype[^>]*>/i.test(raw)) {
    return raw.replace(/^(\s*<!doctype[^>]*>)/i, `$1<head>${HTML_PREVIEW_CSP}</head>`);
  }
  return `<head>${HTML_PREVIEW_CSP}</head>${raw}`;
}
