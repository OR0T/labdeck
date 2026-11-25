import { memo } from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";

const plugins = [remarkGfm];

const components: Components = {
  // A link in an answer must never replace the app or get a handle on its window.
  a: ({ node: _node, ...props }) => <a {...props} target="_blank" rel="noopener noreferrer" />,
  // Wide tables scroll inside themselves instead of widening the page.
  table: ({ node: _node, ...props }) => (
    <div className="md-table">
      <table {...props} />
    </div>
  ),
};

/**
 * An answer, as markdown. No raw-HTML plugin is loaded, so any HTML in the
 * text is shown as the characters it is made of.
 */
export const AssistantItem = memo(function AssistantItem({ text }: { text: string }) {
  return (
    <div className="item-assistant md">
      <Markdown remarkPlugins={plugins} components={components}>
        {text}
      </Markdown>
    </div>
  );
});
