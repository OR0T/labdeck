import { memo } from "react";

/** What the user typed, exactly as typed. */
export const UserItem = memo(function UserItem({ text }: { text: string }) {
  return <div className="item-user">{text}</div>;
});
