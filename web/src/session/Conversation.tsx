import { useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, idPath, type AgentState, type Conversation as Page } from "../api";
import { useEvents, useEventsClient } from "../events-context";
import { strings } from "../strings";
import { Composer } from "./Composer";
import { AssistantItem } from "./items/AssistantItem";
import { FoldContext } from "./items/Fold";
import { PaneContext, PictureItem } from "./items/Picture";
import { QuestionItem } from "./items/QuestionItem";
import { ThinkingItem } from "./items/ThinkingItem";
import { ToolGroupItem } from "./items/ToolGroupItem";
import { ToolItem } from "./items/ToolItem";
import { groupTools, rowHolds, type Row as RowItem } from "./toolGroups";
import { UserItem } from "./items/UserItem";
import { addNewer, addOlder, emptyThread, type Thread } from "./thread";
import "./conversation.css";

const t = strings.chat;
/** Closer to the end than this counts as "at the bottom". */
const NEAR_BOTTOM_PX = 48;
/** Closer to the start than this fetches the page before. */
const NEAR_TOP_PX = 400;

interface Props {
  pane: string;
  state: AgentState | null;
  onOpenTerminal: () => void;
}

type Status = "loading" | "ready" | "unavailable" | "failed";

/** The Claude Code conversation of one pane, read from its transcript. */
export default function Conversation({ pane, state, onOpenTerminal }: Props) {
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
  const stick = useRef(true);
  /** Set just before older items go in front: the row to keep where it is. */
  const anchor = useRef<{ id: string; gap: number } | null>(null);
  const folds = useMemo(() => new Map<string, boolean>(), []);
  const items = useMemo(() => groupTools(thread.items), [thread.items]);

  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => list.current,
    estimateSize: () => 88,
    overscan: 6,
    getItemKey: (index) => items[index].id,
  });

  const fetchPage = useCallback(
    async (cursor: number | null): Promise<Page> => {
      const query = cursor === null ? "" : `?before=${cursor}`;
      return api.get<Page>(`/api/panes/${idPath(pane)}/conversation${query}`);
    },
    [pane],
  );

  /** Fetches the page before what is shown. Pages can be empty (bookkeeping lines only), so it keeps going. */
  const loadOlder = useCallback(async () => {
    if (fetching.current || before.current === null) return;
    fetching.current = true;
    try {
      while (before.current !== null) {
        const page = await fetchPage(before.current);
        before.current = page.before;
        if (page.items.length === 0) continue;
        const el = list.current;
        const first = el ? virtualizer.getVirtualItems().find((row) => row.end > el.scrollTop) : undefined;
        if (el && first) anchor.current = { id: String(first.key), gap: first.start - el.scrollTop };
        setThread((now) => addOlder(now, page.items));
        break;
      }
    } catch {
      // Left as it is; the next scroll to the top tries again.
    } finally {
      fetching.current = false;
    }
  }, [fetchPage, virtualizer]);

  // The live items are asked for first, so nothing falls between the fetch and the subscription.
  useEffect(() => {
    if (!connected) return;
    let stale = false;
    folds.clear();
    setThread(emptyThread());
    setStatus("loading");
    before.current = null;
    stick.current = true;
    const unlisten = client.onConversation(pane, (incoming, again) => (again ? setSession((n) => n + 1) : setThread((now) => addNewer(now, incoming))));
    const unwatch = client.watch(pane);
    fetchPage(null).then(
      (page) => {
        if (stale) return;
        before.current = page.before;
        setThread((now) => addOlder(now, page.items));
        setStatus(page.available ? "ready" : "unavailable");
      },
      () => !stale && setStatus("failed"),
    );
    return () => {
      stale = true;
      unlisten();
      unwatch();
    };
  }, [client, pane, connected, fetchPage, session]);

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
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [total, items.length]);

  // A short conversation may not fill the screen; fetch more without waiting for a scroll.
  useEffect(() => {
    const el = list.current;
    if (status === "ready" && el && el.scrollTop < NEAR_TOP_PX) void loadOlder();
  }, [status, total, loadOlder]);

  function onScroll() {
    const el = list.current!;
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < NEAR_BOTTOM_PX;
    stick.current = atBottom;
    setAway(!atBottom);
    if (el.scrollTop < NEAR_TOP_PX) void loadOlder();
  }

  function toLatest() {
    stick.current = true;
    setAway(false);
    const el = list.current!;
    el.scrollTop = el.scrollHeight;
  }

  return (
    <div className="chat" data-testid="conversation" data-pane={pane}>
      <div className="chat-list" ref={list} onScroll={onScroll} data-testid="conversation-list">
        {status === "ready" && items.length === 0 && <p className="chat-note">{t.empty}</p>}
        {status === "unavailable" && <p className="chat-note">{t.unavailable}</p>}
        {status === "failed" && <p className="chat-note">{t.loadFailed}</p>}
        <PaneContext.Provider value={pane}>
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
        </PaneContext.Provider>
      </div>
      {away && (
        <button className="chat-latest" onClick={toLatest}>
          {t.latest}
        </button>
      )}
      <Composer pane={pane} state={state} onOpenTerminal={onOpenTerminal} />
    </div>
  );
}

function Row({ item }: { item: RowItem }) {
  switch (item.kind) {
    case "tools":
      return <ToolGroupItem group={item} />;
    case "user":
      return <UserItem text={item.text} />;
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
