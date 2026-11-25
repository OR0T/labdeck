import { memo } from "react";
import { strings } from "../../strings";
import { FoldButton, useFold } from "./Fold";

export const ThinkingItem = memo(function ThinkingItem({ id, text }: { id?: string; text: string }) {
  const [open, toggle] = useFold(id);
  return (
    <div className="item-fold">
      <FoldButton open={open} onToggle={toggle}>
        <span className="fold-name">{strings.chat.thinking}</span>
      </FoldButton>
      {open && <div className="item-thinking">{text}</div>}
    </div>
  );
});
