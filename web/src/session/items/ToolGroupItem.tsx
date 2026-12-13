import { memo } from "react";
import { strings } from "../../strings";
import type { ToolGroup } from "../toolGroups";
import { FoldButton, useFold } from "./Fold";
import { ToolItem } from "./ToolItem";

/** Tools that ran one after another, as one line naming them, opened to each of them. */
export const ToolGroupItem = memo(function ToolGroupItem({ group }: { group: ToolGroup }) {
  const [open, toggle] = useFold(group.id);
  const names = [...new Set(group.tools.map((tool) => tool.name))].join(", ");
  return (
    <div className="item-fold tool-group">
      <FoldButton open={open} onToggle={toggle}>
        <span className="fold-name">{strings.chat.toolsUsed(group.tools.length)}</span>
        <span className="fold-summary num ellipsis">{names}</span>
      </FoldButton>
      {open && (
        <div className="tool-group-list">
          {group.tools.map((tool) => (
            <ToolItem key={tool.id} item={tool} />
          ))}
        </div>
      )}
    </div>
  );
});
