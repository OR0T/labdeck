import { memo } from "react";
import { strings } from "../../strings";

/** What the user typed, exactly as typed. `sending`: the transcript does not have it yet. */
export const UserItem = memo(function UserItem({ text, sending }: { text: string; sending?: boolean }) {
  return (
    <div className={sending ? "item-user sending" : "item-user"}>
      {text}
      {sending && <span className="visually-hidden"> {strings.chat.sending}</span>}
    </div>
  );
});
