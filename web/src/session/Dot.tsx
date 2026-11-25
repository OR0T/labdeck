import type { Agent } from "../api";
import { strings } from "../strings";
import { isWaiting } from "./select";

/** The amber mark beside anything that is waiting for an answer. */
export function WaitingDot({ agent }: { agent: Agent | null | undefined }) {
  if (!agent || !isWaiting(agent)) return null;
  return <span className="dot waiting" role="img" aria-label={strings.state[agent.state]} />;
}
