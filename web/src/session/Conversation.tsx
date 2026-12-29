import { useVirtualizer, measureElement } from "@tanstack/react-virtual";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, idPath, type AgentKind, type AgentState, type Conversation as Page, type Item, type ItemPatch } from "../api";
import { useEvents, useEventsClient } from "../events-context";
import { useSeen } from "../shell/seen";
import { strings } from "../strings";
import { Composer } from "./Composer";
import { mailbox, rememberFirst, type Target } from "./destination";
import { AssistantItem } from "./items/AssistantItem";
import { FoldContext } from "./items/Fold";
import { PaneContext, PictureItem, SessionContext } from "./items/Picture";
import { QuestionItem } from "./items/QuestionItem";
import { ThinkingItem } from "./items/ThinkingItem";
import { ToolGroupItem } from "./items/ToolGroupItem";
import { ToolItem } from "./items/ToolItem";
import { match, outbox, useSendError, useSent } from "./outbox";
import { groupTools, rowHolds, type Row as RowItem } from "./toolGroups";
import { UserItem } from "./items/UserItem";
import { addNewer, addOlder, emptyThread, renew, type Thread } from "./thread";
import { measured } from "../ui/measured";
import "./conversation.css";

const footHeight = measured("--foot-height");

const t = strings.chat;
/** Closer to the end than this counts as "at the bottom". */
const NEAR_BOTTOM_PX = 48;
/** Closer to the start than this fetches the page before. */
const NEAR_TOP_PX = 400;
/** How long the working sign waits, after a send, for the state to say that work started. */
const START_MS = 15_000;
/** How long, with the agent idle, a sent message may still be missing from the transcript. */
const SHOW_MS = 30_000;
/** How many pages back a sent message is looked for after the talk was read anew. */
const LOOK_BACK = 10;

interface Props {
  pane: string;
  kind?: AgentKind;
  sessionId?: string;
  processId?: string;
  state: AgentState | null;
  /** How many commands Claude left running when its turn ended. */
  background: number;
  onOpenTerminal: () => void;
}

type Status = "loading" | "ready" | "unavailable" | "failed";

/** Reset the thread, menu and command cache when an agent is replaced in the same pane. */
export default function Conversation(props: Props) {
  const { pane, kind = "claude", processId } = props;
  // Claude Code goes on in its pane with another session, after /clear or a plan taken with a fresh
  // context: what is written and sent meanwhile is for the pane.
  const sessionId = kind === "codex" ? props.sessionId : undefined;
  const target = useMemo(() => ({ kind, session_id: sessionId }), [kind, sessionId]);
  const box = useMemo(() => mailbox(pane, target, processId), [pane, target, processId]);
  useLayoutEffect(() => rememberFirst(pane, target, processId), [pane, target, processId]);
  return <Talk key={box} {...props} box={box} target={target} />;
}

function Talk({ pane, state, background, onOpenTerminal, target, box }: Props & { target: Target; box: string }) {
  const client = useEventsClient();
  const { connected } = useEvents();
  const [thread, setThread] = useState<Thread>(emptyThread);
  const [status, setStatus] = useState<Status>("loading");
  const [away, setAway] = useState(false);
  /** Counts the sessions this pane went through while it was shown. */
  const [session, setSession] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  const before = useRef<number | null>(null);
  const fetching = useRef(false);
  /** Counts the times the talk was begun anew: a page asked for before that is not of it. */
  const begun = useRef(0);
  /** The session whose talk is shown, once it is there. */
  const shown = useRef<number | null>(null);
  const stick = useRef(true);
  /** How tall the list and its view were when its end was last known to be in view. */
  const end = useRef({ height: 0, view: 0 });
  /** Set just before older items go in front: the row to keep where it is. */
  const anchor = useRef<{ id: string; gap: number } | null>(null);
  const folds = useMemo(() => new Map<string, boolean>(), []);
  const sent = useSent(box);
  const { left, claimed } = useMemo(() => match(sent, thread.items), [sent, thread.items]);
  /** The row of a message that was sent keeps the key it had while on its way, so it is the
   *  same row, as tall as it was, when the transcript's own takes its place. */
  const keys = useRef(new Map<string, string>());
  for (const [item, entry] of claimed) keys.current.set(item, entry);
  const items = useMemo(
    () => [...groupTools(thread.items), ...left.map((entry): Shown => ({ id: entry.id, kind: "sending", text: entry.text }))],
    [thread.items, left],
  );
  useLayoutEffect(() => outbox.taken(box, claimed), [box, claimed]);

  /** Counts the sends whose turn may not have started yet. */
  const [starting, setStarting] = useState(0);
  const refused = useSendError(box);
  useEffect(() => setStarting(0), [state, refused]);
  useEffect(() => {
    if (!starting) return;
    const timer = setTimeout(() => setStarting(0), START_MS);
    return () => clearTimeout(timer);
  }, [starting]);
  const waiting = state === "question" || state === "permission";
  const working = state === "working" || (starting > 0 && !waiting);

  // What still has not shown once the agent is idle never will: a command that writes nothing.
  useEffect(() => {
    if (!sent.length || !connected || status === "loading" || (state !== "done" && state !== null)) return;
    const timer = setTimeout(() => outbox.expire(box), SHOW_MS);
    return () => clearTimeout(timer);
  }, [box, sent, connected, status, state]);

  const seen = useSeen();
  /** Where the reader was while the list was last laid out. */
  const place = useRef(0);
  const virtualizer = useVirtualizer({
    count: items.length,
    // In a window that is put away every row measures nothing: its last size stays.
    measureElement: (element, entry, instance) =>
      element.getClientRects().length ? measureElement(element, entry, instance) : (instance.itemSizeCache.get(instance.options.getItemKey(instance.indexFromElement(element))) ?? 88),
    getScrollElement: () => list.current,
    estimateSize: () => 88,
    overscan: 6,
    getItemKey: (index) => keys.current.get(items[index].id) ?? items[index].id,
  });

  const talk = useRef(thread);
  talk.current = thread;
  const rows = useRef(items);
  rows.current = items;

  const fetchPage = useCallback(
    async (cursor: number | null): Promise<Page> => {
      const params = new URLSearchParams();
      if (cursor !== null) params.set("before", String(cursor));
      if (target.session_id) params.set("session_id", target.session_id);
      // Safari before 17 has no `size` on it.
      const query = params.toString();
      return api.get<Page>(`/api/panes/${idPath(pane)}/conversation${query && `?${query}`}`);
    },
    [pane, target],
  );

  /** Fetches the page before what is shown. Pages can be empty (bookkeeping lines only), so it keeps going. */
  const loadOlder = useCallback(async () => {
    if (fetching.current || before.current === null) return;
    fetching.current = true;
    const mine = begun.current;
    try {
      while (before.current !== null) {
        const page = await fetchPage(before.current);
        if (mine !== begun.current) return;
        before.current = page.before;
        if (page.items.length === 0) continue;
        const el = list.current;
        const first = el ? virtualizer.getVirtualItems().find((row) => row.end > el.scrollTop) : undefined;
        if (el && first) anchor.current = { id: rows.current[first.index].id, gap: first.start - el.scrollTop };
        setThread((now) => addOlder(now, page.items));
        break;
      }
    } catch {
      // Left as it is; the next scroll to the top tries again.
    } finally {
      if (mine === begun.current) fetching.current = false;
    }
  }, [fetchPage, virtualizer]);

  // The live items are asked for first, so nothing falls between the fetch and the subscription.
  useEffect(() => {
    if (!connected) return;
    let stale = false;
    const anew = () => {
      begun.current += 1;
      anchor.current = null;
      fetching.current = false;
      folds.clear();
      keys.current.clear();
      looked.current = 0;
      setThread(emptyThread());
      before.current = null;
      stick.current = true;
      end.current = { height: 0, view: 0 };
    };
    // After a break in the connection the same talk goes on where the reader is.
    if (shown.current !== session) {
      shown.current = null;
      anew();
    }
    setStatus("loading");
    /** What comes before the page does: it goes behind it. */
    let early: (Item | ItemPatch)[] | null = [];
    const unlisten = client.onConversation(pane, (incoming, again, sessionId) => {
      if (sessionId && target.session_id && sessionId !== target.session_id) return;
      if (!again) return early ? void early.push(...incoming) : setThread((now) => addNewer(now, incoming));
      outbox.dropCommands(box);
      setSession((n) => n + 1);
    });
    const unwatch = client.watch(pane);
    fetchPage(null).then(
      (page) => {
        if (stale) return;
        const behind = early ?? [];
        early = null;
        if (shown.current !== null && renew(talk.current, page.items)) {
          setThread((now) => addNewer(renew(now, page.items) ?? now, behind));
        } else {
          if (shown.current !== null) anew();
          before.current = page.before;
          setThread(addNewer(addOlder(emptyThread(), page.items), behind));
        }
        shown.current = session;
        setStatus(page.available ? "ready" : "unavailable");
      },
      () => {
        if (stale) return;
        const behind = early ?? [];
        early = null;
        if (shown.current !== null) anew();
        shown.current = null;
        setThread((now) => addNewer(now, behind));
        setStatus("failed");
      },
    );
    return () => {
      stale = true;
      unlisten();
      unwatch();
    };
  }, [client, pane, connected, fetchPage, session, box, target]);

  const total = virtualizer.getTotalSize();

  // After older items went in front, put the row that was on top back where it was.
  useLayoutEffect(() => {
    const kept = anchor.current;
    const el = list.current;
    if (!kept || !el) return;
    anchor.current = null;
    const index = items.findIndex((row) => rowHolds(row, kept.id));
    const offset = index < 0 ? undefined : virtualizer.getOffsetForIndex(index, "start");
    if (offset) el.scrollTop = offset[0] - kept.gap;
  }, [items, virtualizer]);

  // Follow new items only while the reader is at the bottom.
  useLayoutEffect(() => {
    const el = list.current;
    if (!el || !stick.current) return;
    // Rows that a scroll upwards brings in are measured before the scroll itself is told of.
    const height = Math.min(end.current.height, el.scrollHeight);
    const view = Math.max(end.current.view, el.clientHeight);
    if (height - el.scrollTop - view < NEAR_BOTTOM_PX) toEnd(el);
  }, [total, items.length, working, waiting, background]);

  // Put away, the list forgets where it was and cannot be scrolled: put there once it is seen.
  useLayoutEffect(() => {
    const el = list.current;
    if (!seen || !el) return;
    if (stick.current) toEnd(el);
    else el.scrollTop = place.current;
  }, [seen]);

  // Read anew, the talk starts at its latest page. What was sent longer ago than that is looked
  // for further back, as far as the item that was last when it was sent.
  const looked = useRef(0);
  useEffect(() => {
    if (status !== "ready") return;
    const lost = left.filter((entry) => !thread.items.some((item) => item.id === entry.after));
    if (!lost.length) looked.current = 0;
    else if (before.current === null || fetching.current) return;
    else if (looked.current < LOOK_BACK) {
      looked.current += 1;
      void loadOlder();
    } else outbox.forget(box, lost);
  }, [box, status, left, thread.items, loadOlder]);

  // A short conversation may not fill the screen; fetch more without waiting for a scroll.
  useEffect(() => {
    const el = list.current;
    // A list that is not laid out reads as scrolled to its top.
    if (status === "ready" && el && el.clientHeight && el.scrollTop < NEAR_TOP_PX) void loadOlder();
  }, [status, total, seen, loadOlder]);

  // The box under the talk grows with what is written in it, and the keyboard takes from the list:
  // whoever is at the end stays there.
  const foot = useCallback((bar: HTMLDivElement | null) => {
    const forget = footHeight(bar);
    const el = list.current;
    if (!bar || !el || typeof ResizeObserver === "undefined") return forget;
    const sizes = new ResizeObserver(() => el.clientHeight && stick.current && toEnd(el));
    sizes.observe(bar);
    sizes.observe(el);
    return () => {
      sizes.disconnect();
      forget?.();
    };
  }, []);

  function send(text: string) {
    outbox.send(box, text, thread.items.at(-1)?.id ?? null, { pane, target });
    // A command may be done with no turn at all, so it gets no sign of its own.
    if (!text.startsWith("/")) setStarting((n) => n + 1);
    // Whoever sends goes to the end, wherever they were reading.
    stick.current = true;
    end.current = { height: 0, view: 0 };
    setAway(false);
  }

  function toEnd(el: HTMLElement) {
    // Rows can be measured before the browser reports this scroll. Let the
    // virtualizer keep the end in view instead of correcting the old offset.
    virtualizer.scrollToEnd();
    end.current = { height: el.scrollHeight, view: el.clientHeight };
  }

  function onScroll() {
    const el = list.current!;
    if (!el.clientHeight) return;
    place.current = el.scrollTop;
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < NEAR_BOTTOM_PX;
    stick.current = atBottom;
    if (atBottom) end.current = { height: el.scrollHeight, view: el.clientHeight };
    setAway(!atBottom);
    if (el.scrollTop < NEAR_TOP_PX) void loadOlder();
  }

  function toLatest() {
    stick.current = true;
    setAway(false);
    toEnd(list.current!);
  }

  const startingCodex = target.kind === "codex" && target.session_id?.startsWith("pending-");
  return (
    <div className="chat" data-testid="conversation" data-pane={pane} data-agent={target.kind}>
      <div className="chat-list" ref={list} onScroll={onScroll} data-testid="conversation-list">
        {status === "ready" && items.length === 0 && !startingCodex && <p className="chat-note">{t.empty}</p>}
        {(status === "failed" || status === "unavailable" || (startingCodex && !items.length)) && (
          <p className="chat-note">
            {status === "failed" ? t.loadFailed : startingCodex ? t.codexStart : t.unavailable}{" "}
            <button className="tb-btn" onClick={onOpenTerminal}>{strings.session.terminal}</button>
          </p>
        )}
        <PaneContext.Provider value={pane}>
        <SessionContext.Provider value={target.session_id}>
        <FoldContext.Provider value={folds}>
          <div className="chat-rows" style={{ height: total }}>
            {virtualizer.getVirtualItems().map((row) => (
              <div
                key={row.key}
                ref={virtualizer.measureElement}
                data-index={row.index}
                data-testid="item"
                className="chat-row"
                style={{ transform: `translateY(${row.start}px)` }}
              >
                <Row item={items[row.index]} />
              </div>
            ))}
          </div>
        </FoldContext.Provider>
        </SessionContext.Provider>
        </PaneContext.Provider>
        {working && (
          <div className="chat-working" role="status" data-still={!seen}>
            <i />
            <i />
            <i />
            <span className="visually-hidden">{t.working(strings.agentName[target.kind])}</span>
          </div>
        )}
        {waiting && (
          <div className="chat-waiting" role="status">
            <i aria-hidden="true" />
            {t.waiting}
          </div>
        )}
        {!working && !waiting && background > 0 && (
          <div className="chat-background" role="status">
            {t.background(background)}
          </div>
        )}
      </div>
      {away && (
        <button className="chat-latest" onClick={toLatest}>
          {t.latest}
        </button>
      )}
      <div className="chat-foot" ref={foot}>
        <Composer pane={pane} mailbox={box} target={target} state={state} onSend={send} onOpenTerminal={onOpenTerminal} />
      </div>
    </div>
  );
}

/** A row of the list: an item of the talk, or a message on its way into it. */
type Shown = RowItem | { id: string; kind: "sending"; text: string };

function Row({ item }: { item: Shown }) {
  switch (item.kind) {
    case "tools":
      return <ToolGroupItem group={item} />;
    case "user":
      return <UserItem text={item.text} />;
    case "sending":
      return <UserItem text={item.text.replace(/\r\n?/g, "\n").trimEnd()} sending />;
    case "assistant":
      return <AssistantItem text={item.text} />;
    case "image":
      return <PictureItem image={item.image} />;
    case "thinking":
      return <ThinkingItem id={item.id} text={item.text} />;
    case "tool":
      return <ToolItem item={item} />;
    case "question":
      return <QuestionItem prompts={item.prompts} answered={item.answered} answers={item.answers} />;
  }
}
