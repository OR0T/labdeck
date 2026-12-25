// A stored value shown as its Excel number format says: the codes files use in practice. What a
// code asks for beyond these leaves the value as stored.

export interface Shown {
  text: string;
  color?: string;
}

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const KOREAN_DAYS = ["일", "월", "화", "수", "목", "금", "토"];
const COLORS: Record<string, string> = { black: "black", blue: "blue", cyan: "teal", green: "green", magenta: "magenta", red: "red", white: "white", yellow: "olive" };

export function columnName(index: number): string {
  let out = "";
  for (let n = index + 1; n > 0; n = Math.floor((n - 1) / 26)) out = String.fromCharCode(65 + ((n - 1) % 26)) + out;
  return out;
}

export function general(value: number): string {
  if (value === 0) return "0";
  const size = Math.abs(value);
  if (size >= 1e11 || size < 1e-9) {
    const [mantissa, exponent] = value.toExponential(5).split("e");
    return `${Number(mantissa)}E${exponent[0]}${exponent.slice(1).padStart(2, "0")}`;
  }
  return String(Number(value.toPrecision(10)));
}

type Token = { t: "lit" | "digit" | "date" | "other"; v: string };

interface Section {
  tokens: Token[];
  color?: string;
  condition?: (n: number) => boolean;
}

function parseSection(code: string): Section {
  const section: Section = { tokens: [] };
  const push = (t: Token["t"], v: string) => section.tokens.push({ t, v });
  for (let i = 0; i < code.length; i++) {
    const c = code[i];
    if (c === '"') {
      const end = code.indexOf('"', i + 1);
      push("lit", code.slice(i + 1, end < 0 ? code.length : end));
      i = end < 0 ? code.length : end;
    } else if (c === "\\" || c === "!") {
      push("lit", code[++i] ?? "");
    } else if (c === "_") {
      i++;
      push("lit", " ");
    } else if (c === "*") {
      i++;
    } else if (c === "[") {
      const end = code.indexOf("]", i);
      if (end < 0) continue;
      const inside = code.slice(i + 1, end);
      i = end;
      const color = COLORS[inside.toLowerCase()];
      const condition = /^(<=|>=|<>|<|>|=)(-?[\d.]+)$/.exec(inside);
      if (color) section.color = color;
      else if (/^(h+|m+|s+)$/i.test(inside)) push("date", `[${inside.toLowerCase()}]`);
      else if (inside.startsWith("$")) push("lit", inside.slice(1).split("-")[0]);
      else if (condition) {
        const limit = Number(condition[2]);
        const op = condition[1];
        section.condition = (n) =>
          op === "<" ? n < limit : op === ">" ? n > limit : op === "=" ? n === limit : op === "<=" ? n <= limit : op === ">=" ? n >= limit : n !== limit;
      }
    } else {
      const rest = code.slice(i);
      const word = /^(general|am\/pm|a\/p|y+|m+|d+|a{3,}|h+|s+(\.0+)?)/i.exec(rest)?.[0];
      if (word) {
        push(word.toLowerCase() === "general" ? "other" : "date", word.toLowerCase());
        i += word.length - 1;
      } else if ("0#?.,%".includes(c) || ((c === "E" || c === "e") && (code[i + 1] === "+" || code[i + 1] === "-"))) {
        if (c === "E" || c === "e") push("digit", `E${code[++i]}`);
        else push("digit", c);
      } else {
        push("lit", c);
      }
    }
  }
  return section;
}

function splitSections(code: string): string[] {
  const out = [""];
  let quoted = false;
  for (let i = 0; i < code.length; i++) {
    const c = code[i];
    if (c === "\\") {
      out[out.length - 1] += c + (code[++i] ?? "");
      continue;
    }
    if (c === '"') quoted = !quoted;
    if (c === ";" && !quoted) out.push("");
    else out[out.length - 1] += c;
  }
  return out;
}

const cache = new Map<string, Section[]>();
function sections(code: string): Section[] {
  let found = cache.get(code);
  if (!found) {
    found = splitSections(code).map(parseSection);
    if (cache.size > 500) cache.clear();
    cache.set(code, found);
  }
  return found;
}

const pad = (n: number, width: number) => String(n).padStart(width, "0");

function formatDate(serial: number, tokens: Token[], date1904: boolean): string | null {
  if (serial < 0 || serial >= 2958466) return null;
  const fraction = /\.0+/.exec(tokens.find((t) => t.t === "date" && t.v.startsWith("s"))?.v ?? "")?.[0].length ?? 0;
  const places = fraction ? fraction - 1 : 0;
  const unit = 10 ** places;
  const ticks = Math.round(serial * 86400 * unit);
  const days = Math.floor(ticks / (86400 * unit));
  const inDay = ticks - days * 86400 * unit;
  const seconds = Math.floor(inDay / unit);
  const hour = Math.floor(seconds / 3600);
  let year: number, month: number, day: number, weekday: number;
  if (!date1904 && days === 60) {
    // The day Excel counts and the calendar lacks.
    [year, month, day, weekday] = [1900, 2, 29, 3];
  } else {
    const epoch = date1904 ? Date.UTC(1904, 0, 1) : Date.UTC(1899, 11, days < 60 ? 31 : 30);
    const date = new Date(epoch + days * 86400000);
    [year, month, day, weekday] = [date.getUTCFullYear(), date.getUTCMonth() + 1, date.getUTCDate(), date.getUTCDay()];
  }
  const twelve = tokens.some((t) => t.v === "am/pm" || t.v === "a/p");
  let out = "";
  tokens.forEach((token, i) => {
    if (token.t !== "date") {
      out += token.v;
      return;
    }
    const v = token.v;
    const near = (step: number, letter: string) => {
      for (let j = i + step; j >= 0 && j < tokens.length; j += step) {
        if (tokens[j].t === "date") return tokens[j].v.replace("[", "").startsWith(letter);
      }
      return false;
    };
    if (v.startsWith("[h")) out += Math.floor(ticks / (3600 * unit));
    else if (v.startsWith("[m")) out += Math.floor(ticks / (60 * unit));
    else if (v.startsWith("[s")) out += Math.floor(ticks / unit);
    else if (v === "am/pm") out += hour < 12 ? "AM" : "PM";
    else if (v === "a/p") out += hour < 12 ? "A" : "P";
    else if (v[0] === "y") out += v.length > 2 ? year : pad(year % 100, 2);
    else if (v[0] === "a") out += v.length > 3 ? `${KOREAN_DAYS[weekday]}요일` : KOREAN_DAYS[weekday];
    else if (v[0] === "d") out += v.length === 3 ? DAYS[weekday].slice(0, 3) : v.length > 3 ? DAYS[weekday] : pad(day, v.length);
    else if (v[0] === "h") out += pad(twelve ? hour % 12 || 12 : hour, v.length);
    else if (v[0] === "s") out += pad(seconds % 60, Math.min(2, v.split(".")[0].length)) + (places ? `.${pad(inDay % unit, places)}` : "");
    else if (v.length <= 2 && (near(-1, "h") || near(1, "s"))) out += pad(Math.floor(seconds / 60) % 60, v.length);
    else out += v.length === 3 ? MONTHS[month - 1].slice(0, 3) : v.length === 4 ? MONTHS[month - 1] : v.length > 4 ? MONTHS[month - 1][0] : pad(month, v.length);
  });
  return out;
}

function fraction(value: number, pattern: string): string {
  const max = 10 ** Math.min(3, pattern.split("/")[1]?.length ?? 1) - 1;
  const fixed = Number(/\/(\d+)/.exec(pattern)?.[1] ?? 0);
  const whole = Math.floor(value);
  const rest = value - whole;
  let best = [0, 1];
  for (let d = fixed || 1; d <= (fixed || max); d++) {
    const n = Math.round(rest * d);
    if (Math.abs(rest - n / d) < Math.abs(rest - best[0] / best[1]) - 1e-12) best = [n, d];
  }
  if (best[0] === 0) return String(whole);
  if (best[0] === best[1]) return String(whole + 1);
  return `${whole ? `${whole} ` : ""}${best[0]}/${best[1]}`;
}

function formatNumber(value: number, tokens: Token[]): string {
  const digits = tokens.filter((t) => t.t === "digit").map((t) => t.v);
  const pattern = digits.join("");
  if (!digits.length) return tokens.map((t) => t.v).join("");
  if (tokens.some((t) => t.t === "lit" && t.v === "/") && /[?#0]/.test(pattern)) {
    const slash = tokens.findIndex((t) => t.v === "/");
    const denominator = tokens.slice(slash + 1).map((t) => t.v).join("").match(/^[?#0\d]+/)?.[0] ?? "?";
    return fraction(value, `?/${denominator}`);
  }
  const percent = digits.filter((d) => d === "%").length;
  value *= 100 ** percent;
  const exponent = digits.findIndex((d) => d.startsWith("E"));
  const mantissa = (exponent < 0 ? digits : digits.slice(0, exponent)).filter((d) => d !== "%");
  const dot = mantissa.indexOf(".");
  const before = (dot < 0 ? mantissa : mantissa.slice(0, dot)).join("");
  const after = dot < 0 ? "" : mantissa.slice(dot + 1).join("");
  // Commas after the last digit divide by a thousand each.
  const trailing = /,*$/.exec(dot < 0 ? before : after)![0].length;
  value /= 1000 ** trailing;
  const grouped = /[0#?],+[0#?]/.test(before);
  const places = after.replace(/,/g, "").length;
  const forced = after.replace(/[^0]+$/, "").replace(/,/g, "").length;
  const zeros = (before.match(/0/g) ?? []).length;
  let power = 0;
  if (exponent >= 0 && value !== 0) {
    const step = Math.max(1, before.replace(/,/g, "").length);
    power = Math.floor(Math.floor(Math.log10(Math.abs(value))) / step) * step;
    value /= 10 ** power;
  }
  let [whole, part = ""] = Math.abs(value).toFixed(Math.min(places, 30)).split(".");
  while (part.length > forced && part.endsWith("0")) part = part.slice(0, -1);
  if (whole === "0") whole = "";
  whole = whole.padStart(zeros, "0");
  if (grouped) whole = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  let number = (value < 0 && /[1-9]/.test(whole + part) ? "-" : "") + whole + (dot >= 0 && part ? `.${part}` : "");
  if (exponent >= 0) {
    const width = digits.slice(exponent + 1).filter((d) => d === "0").length;
    const sign = power < 0 ? "-" : digits[exponent] === "E+" ? "+" : "";
    number += `E${sign}${pad(Math.abs(power), width)}`;
  }
  // The number goes where its first digit stood; what stood around the digits stays.
  let out = "";
  let placed = false;
  let inExponent = false;
  for (const token of tokens) {
    if (token.t === "digit") {
      if (token.v === "%") out += "%";
      else if (!placed) out += number;
      placed ||= token.v !== "%";
      inExponent ||= token.v.startsWith("E");
    } else if (!inExponent || token.t === "lit") {
      out += token.v;
    }
  }
  return out;
}

export function formatCell(value: number | string | boolean, code = "General", date1904 = false): Shown {
  if (typeof value === "boolean") return { text: value ? "TRUE" : "FALSE" };
  const all = sections(code);
  if (typeof value === "string") {
    const section = all.length > 3 ? all[3] : all.length === 1 && code.includes("@") ? all[0] : null;
    if (!section) return { text: value };
    return { text: section.tokens.map((t) => (t.v === "@" ? value : t.v)).join(""), color: section.color };
  }
  let section: Section;
  let own = false;
  if (all[0].condition || all[1]?.condition) {
    section = all.find((s) => s.condition?.(value)) ?? all.find((s) => !s.condition) ?? all[0];
  } else if (value < 0 && all.length > 1) {
    [section, own] = [all[1], true];
  } else {
    section = value === 0 && all.length > 2 ? all[2] : all[0];
  }
  const { tokens, color } = section;
  let text: string | null;
  if (tokens.some((t) => t.t === "date")) {
    text = formatDate(value, tokens, date1904);
  } else if (tokens.some((t) => t.t === "other") || code === "@") {
    text = tokens.map((t) => (t.t === "other" || t.v === "@" ? general(own ? Math.abs(value) : value) : t.v)).join("");
  } else {
    text = formatNumber(own ? Math.abs(value) : value, tokens);
    if (!own && value < 0 && !text.includes("-")) {
      if (/[1-9]/.test(text)) text = `-${text}`;
    }
  }
  return { text: text ?? general(value), color };
}
