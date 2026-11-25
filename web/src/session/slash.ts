// Suggesting command and skill names after a slash in the message box.

export interface SlashCommand {
  name: string;
  description: string;
  source: string;
}

export interface SlashToken {
  /** Where the slash is. */
  start: number;
  /** What has been typed after it, up to the caret. */
  query: string;
}

const MAX_SHOWN = 8;

/** The slash word the caret is in, if the slash begins a word and no blank or second slash follows it. */
export function slashToken(text: string, caret: number): SlashToken | null {
  const before = text.slice(0, caret);
  const start = Math.max(before.lastIndexOf(" "), before.lastIndexOf("\n")) + 1;
  const word = before.slice(start);
  if (!word.startsWith("/") || word.indexOf("/", 1) >= 0) return null;
  return { start, query: word.slice(1) };
}

/** Names that start with the query (also after a "plugin:" prefix) come first, then names that contain it. */
export function rank(commands: SlashCommand[], query: string): SlashCommand[] {
  const needle = query.toLowerCase();
  const score = (command: SlashCommand) => {
    const name = command.name.toLowerCase();
    if (name.startsWith(needle)) return 0;
    if (name.slice(name.indexOf(":") + 1).startsWith(needle)) return 1;
    return name.includes(needle) ? 2 : -1;
  };
  return commands
    .map((command, index) => ({ command, index, score: score(command) }))
    .filter((entry) => entry.score >= 0)
    .sort((a, b) => a.score - b.score || a.index - b.index)
    .slice(0, MAX_SHOWN)
    .map((entry) => entry.command);
}

/** The text with the slash word replaced by the chosen name, and where the caret goes. */
export function complete(text: string, token: SlashToken, name: string): { text: string; caret: number } {
  const end = token.start + 1 + token.query.length;
  const rest = text.slice(end);
  const inserted = `/${name}${rest.startsWith(" ") ? "" : " "}`;
  return { text: text.slice(0, token.start) + inserted + rest, caret: token.start + name.length + 2 };
}
