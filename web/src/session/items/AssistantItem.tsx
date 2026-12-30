import { createContext, memo, useContext, useRef, useState, type ReactNode } from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { strings } from "../../strings";
import { copyText } from "../copy";
import { fileIn, FileName } from "./FileName";

const t = strings.chat;

const plugins = [remarkGfm];

const components: Components = {
  // A link in an answer must never replace the app or get a handle on its window. One to a file is
  // no address of the web.
  a: ({ node: _node, ...props }) =>
    /^[a-z][a-z0-9+.-]*:|^\/\/|^#/i.test(props.href ?? "") ? <a {...props} target="_blank" rel="noopener noreferrer" /> : <FileName file={fileOf(props.href) || fileIn(String(props.children))}><InBlock.Provider value={true}>{props.children}</InBlock.Provider></FileName>,
  code: ({ node: _node, ...props }) => <Code {...props} />,
  // Wide tables scroll inside themselves instead of widening the page.
  table: ({ node: _node, ...props }) => (
    <div className="md-table">
      <table {...props} />
    </div>
  ),
  pre: ({ node: _node, ...props }) => <CodeBlock {...props} />,
};

const InBlock = createContext(false);

/** A file named by a link, without the place in it, written as `:12` or `#L12`. */
function fileOf(href = ""): string {
  const bare = href.replace(/#.*$/, "").replace(/(:\d+){1,2}$/, "");
  try {
    return decodeURIComponent(bare);
  } catch {
    return bare;
  }
}

function Code(props: { children?: ReactNode }) {
  const inBlock = useContext(InBlock);
  const code = <code {...props} />;
  return inBlock || typeof props.children !== "string" ? code : <FileName file={fileIn(props.children)}>{code}</FileName>;
}

/** What a copy button says for a moment after it is pressed. */
function useCopied(): [string, (text: string) => void] {
  const [said, setSaid] = useState("");
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  return [
    said,
    (text: string) => {
      void copyText(text).then((done) => {
        setSaid(done ? t.copied : t.copyFailed);
        clearTimeout(timer.current);
        timer.current = setTimeout(() => setSaid(""), 2000);
      });
    },
  ];
}

/** A code block, with a button that copies what is in it. */
function CodeBlock({ children, ...props }: { children?: ReactNode }) {
  const pre = useRef<HTMLPreElement>(null);
  const [said, copy] = useCopied();
  return (
    <div className="md-code">
      <pre ref={pre} {...props}>
        <InBlock.Provider value={true}>{children}</InBlock.Provider>
      </pre>
      <button type="button" className="copy-code" aria-label={t.copyCode} onClick={() => copy(pre.current?.textContent ?? "")}>
        {said || t.copy}
      </button>
    </div>
  );
}

/**
 * An answer, as markdown. No raw-HTML plugin is loaded, so any HTML in the
 * text is shown as the characters it is made of.
 */
export const AssistantItem = memo(function AssistantItem({ text }: { text: string }) {
  const [said, copy] = useCopied();
  return (
    <div className="item-assistant md">
      <Markdown remarkPlugins={plugins} components={components}>
        {text}
      </Markdown>
      <div className="item-tools">
        <button type="button" className="copy-answer" aria-label={t.copyAnswer} onClick={() => copy(text)}>
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <rect x="8" y="8" width="12" height="12" rx="2.5" />
            <path d="M16 8V6.5A2.5 2.5 0 0 0 13.5 4h-7A2.5 2.5 0 0 0 4 6.5v7A2.5 2.5 0 0 0 6.5 16H8" />
          </svg>
        </button>
        <span role="status" className="copied">
          {said}
        </span>
      </div>
    </div>
  );
});
