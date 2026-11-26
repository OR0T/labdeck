import { chosenDock, onLayout } from "./layout";
import { warm } from "../reviews/warm";
import { useCallback, useContext, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { MemoryRouter, Routes, UNSAFE_LocationContext, UNSAFE_RouteContext, useLocation } from "react-router-dom";
import { api } from "../api";
import { useEvents } from "../events-context";
import { baseName } from "../files/format";
import { HostContext } from "../host";
import { useUsage } from "../machine/usage";
import { readPref, writePref } from "../prefs";
import type { Library } from "../papers/Papers";
import { openPath, type Review } from "../reviews/Reviews";
import { screenRoutes } from "../screens/routes";
import { waitingAgent } from "../screens/Sessions";
import { sessionPath } from "../session/select";
import { strings } from "../strings";
import { Mark } from "./marks";
import { Menu, type Entry } from "./Menu";
import { arrive, DURATION, leave } from "./motion";
import { Search, type Found } from "./Search";
import * as desk from "./windows";
import { appOf, type App, type Area, type Desk, type Spot, type Win } from "./windows";
import "../session/session.css";
import "./desktop.css";
import "./shell.css";

const t = strings.desktop;
const HOME: Record<App, string> = { terminal: "/sessions", files: "/files", machine: "/machine", reviews: "/reviews", papers: "/papers", settings: "/settings" };
const APPS = Object.keys(HOME) as App[];
/** A window let go this close to an edge takes that half of the screen; at the top, all of it. */
const EDGE = 6;
/** What the review tools have open is asked for this often, and this many of them fit in the Dock. */
const TOOLS_EVERY_MS = 10_000;
const TOOLS_MOST = 6;
/** Under a window that fills the screen the Dock comes up this close to the bottom edge, and stays within this. */
const DOCK_EDGE = 8;
const DOCK_REACH = 110;
/** How long the Dock stays after its handle was touched and nothing is on it. */
const DOCK_STAYS_MS = 4000;
/** What stands on the icon of a document, so that it tells which tool has it. */
const TOOL_MARKS: Record<string, string> = { "tex-mcp": "TeX", "html-mcp": "HTML", sunlight: "Sun" };
/** The windows go to the server this long after they last changed. */
const SAVE_MS = 400;
/** The keys of the window menu, held with Control and Alt: neither a terminal nor the browser uses those. */
const KEYS = { new: "KeyN", close: "KeyW", minimise: "KeyM", full: "KeyF", left: "ArrowLeft", right: "ArrowRight", all: "ArrowUp", search: "KeyK" } as const;
type Act = keyof typeof KEYS;
const shown = (code: string) => `⌃⌥${code.startsWith("Key") ? code.slice(3) : ({ ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑" })[code]}`;

/** What a window is called: the thing it shows, or its application. */
function titleOf(path: string): string {
  const [place, query = ""] = path.split("?");
  const session = /^\/s\/([^/]+)/.exec(place)?.[1];
  if (session) return decodeURIComponent(session);
  const file = new URLSearchParams(query).get("path");
  if (file && (place === "/files/view" || place === "/papers/view")) return baseName(file);
  const review = place === "/reviews/open" && new URLSearchParams(query).get("name");
  if (review) return review;
  return t.apps[appOf(path)];
}

const iconOf = (app: App) => document.querySelector(`.dock [data-dock="${app}"]`);

/** A router of the window's own, so each window is at a place of its own. */
function Place({ path, onPath, children }: { path: string; onPath: (path: string) => void; children: ReactNode }) {
  const start = useRef(path);
  return (
    // The page's own router is around the desktop; a window starts over inside it.
    <UNSAFE_LocationContext.Provider value={null as never}>
      <UNSAFE_RouteContext.Provider value={{ outlet: null, matches: [], isDataRoute: false }}>
        <MemoryRouter initialEntries={[start.current]}>
          <Told onPath={onPath} />
          {children}
        </MemoryRouter>
      </UNSAFE_RouteContext.Provider>
    </UNSAFE_LocationContext.Provider>
  );
}

function Told({ onPath }: { onPath: (path: string) => void }) {
  const location = useLocation();
  const path = location.pathname + location.search;
  useEffect(() => onPath(path), [path, onPath]);
  return null;
}

interface FrameProps {
  win: Win;
  order: number;
  isFront: boolean;
  area: Area;
  change: (how: (now: Desk) => Desk) => void;
  /** Where it is while all windows are shown at once, and what choosing it there does. */
  spot?: Spot;
  onPick: () => void;
  children: ReactNode;
}

function Frame({ win, order, isFront, area, change, spot, onPick, children }: FrameProps) {
  const frame = useRef<HTMLElement>(null);
  const app = appOf(win.path);
  const title = titleOf(win.path);
  const shown = !win.min;

  // Out of its icon when it opens and when it comes back from the Dock.
  useLayoutEffect(() => {
    if (shown && frame.current) arrive(frame.current, iconOf(app));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shown]);

  /** Follows the pointer from where it went down until it is let go. */
  const drag = (event: ReactPointerEvent, each: (dx: number, dy: number) => void, end?: (x: number, y: number) => void) => {
    if (event.button !== 0 || (event.target as Element).closest("button")) return;
    event.preventDefault();
    const grip = event.currentTarget as HTMLElement;
    grip.setPointerCapture(event.pointerId);
    const [x0, y0] = [event.clientX, event.clientY];
    const onMove = (moved: PointerEvent) => each(moved.clientX - x0, moved.clientY - y0);
    const onEnd = (ended: PointerEvent) => {
      grip.removeEventListener("pointermove", onMove);
      grip.removeEventListener("pointerup", onEnd);
      grip.removeEventListener("pointercancel", onEnd);
      if (ended.type === "pointerup") end?.(ended.clientX, ended.clientY);
    };
    grip.addEventListener("pointermove", onMove);
    grip.addEventListener("pointerup", onEnd);
    grip.addEventListener("pointercancel", onEnd);
  };
  const move = (event: ReactPointerEvent) => {
    if (win.full) return;
    const { x, y } = win;
    drag(
      event,
      (dx, dy) => change((now) => desk.place(now, win.id, { x: x + dx, y: y + dy }, area)),
      (px, py) => {
        const space = frame.current?.parentElement?.getBoundingClientRect();
        if (!space) return;
        if (py - space.top <= EDGE) change((now) => desk.toggleFull(now, win.id));
        else if (px - space.left <= EDGE) change((now) => desk.snap(now, win.id, "left", area));
        else if (space.right - px <= EDGE) change((now) => desk.snap(now, win.id, "right", area));
      },
    );
  };
  const resize = (event: ReactPointerEvent) => {
    const { w, h } = win;
    drag(event, (dx, dy) => change((now) => desk.place(now, win.id, { w: w + dx, h: h + dy }, area)));
  };
  const away = (then: (now: Desk) => Desk) => leave(frame.current, iconOf(app), () => change(then));

  return (
    <section
      ref={frame}
      className="win"
      role="dialog"
      aria-label={title}
      data-testid="window"
      data-front={isFront}
      data-full={win.full}
      hidden={!shown && !spot}
      style={{
        ...(win.full ? { left: 0, top: 0, width: area.w, height: area.h } : { left: win.x, top: win.y, width: win.w, height: win.h }),
        ...(spot && { left: spot.x, top: spot.y, transform: `scale(${spot.scale})` }),
        zIndex: order,
      }}
      onPointerDownCapture={() => !spot && change((now) => desk.front(now, win.id))}
      onClick={() => spot && onPick()}
    >
      <header className="win-bar" onPointerDown={move} onDoubleClick={() => change((now) => desk.toggleFull(now, win.id))}>
        <div className="win-lights">
          <button className="light close" aria-label={t.close} title={t.close} onClick={() => away((now) => desk.close(now, win.id))} />
          <button className="light min" aria-label={t.minimise} title={t.minimise} onClick={() => away((now) => desk.minimise(now, win.id))} />
          <button className="light full" aria-label={t.full} title={t.full} onClick={() => change((now) => desk.toggleFull(now, win.id))} />
        </div>
        <div className="win-title ellipsis">{title}</div>
      </header>
      <div className="win-body shell-main">{children}</div>
      {!win.full && <div className="win-size" aria-label={t.resize} onPointerDown={resize} />}
    </section>
  );
}

function Clock() {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const timer = setInterval(() => setNow(new Date()), 15_000);
    return () => clearInterval(timer);
  }, []);
  return <time className="num">{now.toLocaleTimeString("ko-KR", { hour: "2-digit", minute: "2-digit", hour12: false })}</time>;
}

/** The whole screen as a desktop: a menu bar, windows, and a Dock of applications. */
export function Desktop({ onSignedOut }: { onSignedOut: () => void }) {
  const host = useContext(HostContext);
  const { snapshot } = useEvents();
  const outer = useLocation();
  const space = useRef<HTMLDivElement>(null);
  const [area, setArea] = useState<Area | null>(null);
  const [state, setState] = useState<Desk>(() => readPref<Desk>("desk", desk.EMPTY));
  const change = useCallback((how: (now: Desk) => Desk) => setState(how), []);

  useLayoutEffect(() => {
    const element = space.current!;
    const measure = () => setArea({ w: element.clientWidth, h: element.clientHeight });
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(element);
    return () => watch.disconnect();
  }, []);
  const areaWas = useRef<Area | undefined>(undefined);
  useEffect(() => {
    if (!area) return;
    const was = areaWas.current;
    areaWas.current = area;
    change((now) => desk.fit(now, area, was));
  }, [area, change]);

  // The windows are the account's: what the server has replaces what this browser remembers,
  // and every change goes back to it. Without the server the browser's own copy carries on.
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    let over = false;
    api.get<{ desk: Desk | null }>("/api/desk").then(
      (kept) => {
        if (over) return;
        if (kept.desk) setState(kept.desk);
        setLoaded(true);
      },
      () => !over && setLoaded(true),
    );
    return () => {
      over = true;
    };
  }, []);
  const unsaved = useRef<Desk | null>(null);
  useEffect(() => {
    writePref("desk", state);
    if (!loaded) return;
    unsaved.current = state;
    const timer = setTimeout(() => save(false), SAVE_MS);
    return () => clearTimeout(timer);
  }, [state, loaded]);
  useEffect(() => {
    const left = () => save(true);
    window.addEventListener("pagehide", left);
    return () => window.removeEventListener("pagehide", left);
  }, []);
  const save = (leaving: boolean) => {
    const now = unsaved.current;
    if (!now) return;
    unsaved.current = null;
    api.put("/api/desk", { desk: now }, leaving).catch(() => undefined);
  };

  // An address the page is opened at, or sent to by a notice, is a window: the one already
  // there, or a new one.
  const asked = outer.pathname + outer.search;
  const ready = area !== null && loaded;
  useEffect(() => {
    if (!area || !loaded) return;
    change((now) => {
      // The bare address asks for nothing in particular once there are windows, and for the sessions before.
      if (asked === "/" && now.windows.length > 0) return now;
      const wanted = asked === "/" ? HOME.terminal : asked;
      const there = desk.last(now.windows, (win) => win.path === wanted);
      return there ? desk.front(now, there.id) : desk.open(now, wanted, area);
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [outer.key, ready]);

  const top = desk.topmost(state);
  // The address says what is in front, so a reload or a copied link comes back to it.
  const shownPath = top?.path ?? "/";
  useEffect(() => {
    if (ready && location.pathname + location.search !== shownPath) history.replaceState(history.state, "", shownPath);
  }, [shownPath, ready]);

  const waiting = snapshot?.sessions.filter((session) => waitingAgent(session)).length ?? 0;
  const frontApp = top ? appOf(top.path) : null;

  // All windows at once. They slide to their places and back, and only then.
  const [overview, setOverview] = useState(false);
  const [moving, setMoving] = useState(false);
  const showAll = (on: boolean) => {
    setOverview(on);
    setMoving(true);
  };
  useEffect(() => {
    if (!moving) return;
    const timer = setTimeout(() => setMoving(false), DURATION.window + 50);
    return () => clearTimeout(timer);
  }, [moving, overview]);
  useEffect(() => {
    if (!overview) return;
    const key = (event: KeyboardEvent) => event.key === "Escape" && showAll(false);
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [overview]);
  const spots = overview && area ? desk.spread(state.windows, area) : null;

  const [searching, setSearching] = useState(false);
  const [papers, setPapers] = useState<Library["papers"]>([]);
  useEffect(() => {
    if (searching) api.get<Library>("/api/papers").then((library) => setPapers(library.papers), () => undefined);
  }, [searching]);
  /** Brings the window showing `path` forward, or opens one. */
  const show = (path: string) =>
    area &&
    change((now) => {
      const there = desk.last(now.windows, (win) => win.path === path);
      return there ? desk.front(now, there.id) : desk.open(now, path, area);
    });
  const closeSearch = useCallback(() => setSearching(false), []);

  // What the review tools have open: each is in the Dock beside the applications.
  const [reviews, setReviews] = useState<Review[]>([]);
  useEffect(() => {
    let over = false;
    const ask = () => document.visibilityState === "visible" && void api.get<Review[]>("/api/reviews").then((found) => !over && (warm(found.map((review) => review.port)), setReviews(found)), () => undefined);
    ask();
    const timer = setInterval(ask, TOOLS_EVERY_MS);
    return () => {
      over = true;
      clearInterval(timer);
    };
  }, []);
  const docs = reviews
    .flatMap((review) => (review.items.length > 0 ? review.items.map((item) => ({ review, name: item.name, path: item.path })) : [{ review, name: review.title, path: "/" }]))
    .slice(0, TOOLS_MOST)
    .map((doc) => ({ ...doc, to: openPath(doc.review.port, doc.name, doc.path) }));

  /** What the window menu and its keys do, to the window in front. */
  const act = (what: Act) => {
    if (!area) return;
    if (what === "all") return showAll(!overview);
    if (what === "search") return setSearching(true);
    if (what === "new") return change((now) => desk.open(now, HOME[frontApp ?? "terminal"], area));
    if (!top) return;
    const { id } = top;
    const away = (then: (now: Desk) => Desk) => leave(document.querySelector('.win[data-front="true"]'), iconOf(appOf(top.path)), () => change(then));
    if (what === "close") away((now) => desk.close(now, id));
    else if (what === "minimise") away((now) => desk.minimise(now, id));
    else if (what === "full") change((now) => desk.toggleFull(now, id));
    else change((now) => desk.snap(now, id, what, area));
  };
  const acting = useRef(act);
  acting.current = act;
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (!event.ctrlKey || !event.altKey || event.metaKey || event.shiftKey) return;
      const what = (Object.keys(KEYS) as Act[]).find((name) => KEYS[name] === event.code);
      if (!what) return;
      event.preventDefault();
      event.stopPropagation();
      acting.current(what);
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, []);

  // A window has the screen to itself: the Dock waits below the bottom edge. One that fills
  // the screen always does; any other does unless the settings keep the Dock in sight.
  const dockMode = useSyncExternalStore(onLayout, chosenDock);
  const immersed = Boolean(top && (top.full || dockMode === "hide")) && !overview;
  const [peek, setPeek] = useState(false);
  useEffect(() => {
    if (!immersed) return setPeek(false);
    // It comes up for a pointer at the bottom edge and stays while the pointer is on it.
    const near = (event: PointerEvent) => setPeek((now) => innerHeight - event.clientY <= (now ? DOCK_REACH : DOCK_EDGE));
    window.addEventListener("pointermove", near);
    window.addEventListener("pointerdown", near);
    return () => {
      window.removeEventListener("pointermove", near);
      window.removeEventListener("pointerdown", near);
    };
  }, [immersed]);
  // Brought up by its handle, it has no pointer to follow away: left alone, it goes again.
  const onDock = useRef(false);
  useEffect(() => {
    if (!peek) return;
    const timer = setInterval(() => !onDock.current && setPeek(false), DOCK_STAYS_MS);
    return () => clearInterval(timer);
  }, [peek]);

  const [menu, setMenu] = useState("");
  const menuOf = (name: string) => ({ name, open: menu === name, follow: menu !== "" && menu !== name, onOpen: (open: boolean) => setMenu(open ? name : "") });
  const entry = (what: Act, label: string, rule = false): Entry => ({ label, keys: shown(KEYS[what]), run: () => act(what), rule });
  const windowEntries: Entry[] = [
    entry("new", t.newWindow),
    ...(top ? [entry("close", t.closeWindow), entry("minimise", t.minimise, true), entry("full", t.full), entry("left", t.left), entry("right", t.right)] : []),
    entry("all", t.all, true),
    ...state.windows.map((win, index) => ({ label: titleOf(win.path), checked: win === top, rule: index === 0, run: () => change((now) => desk.front(now, win.id)) })),
  ];
  const found: Found[] = searching
    ? [
        ...state.windows.map((win): Found => ({ label: titleOf(win.path), kind: "window", run: () => change((now) => desk.front(now, win.id)) })),
        ...APPS.map((app): Found => ({ label: t.apps[app], kind: "app", run: () => show(HOME[app]) })),
        ...(snapshot?.sessions ?? []).map((session): Found => ({ label: session.name, kind: "session", run: () => show(sessionPath(session.name)) })),
        ...docs.map((doc): Found => ({ label: doc.name, kind: "review", run: () => show(doc.to) })),
        ...papers.map((paper): Found => ({ label: paper.name, kind: "paper", run: () => show(`/papers/view?path=${encodeURIComponent(paper.path)}`) })),
      ]
    : [];

  const tools = useUsage();
  const fullest = Math.max(0, ...tools.flatMap((tool) => tool.windows.map((one) => one.used)));
  const usageEntries: Entry[] = [
    ...tools.map((tool) => ({ label: [tool.name, ...tool.windows.map((one) => `${strings.machine.windows[one.window] ?? one.window} ${Math.round(one.used)}%`)].join(" · ") })),
    {
      label: t.usageOpen,
      rule: true,
      run: () =>
        area &&
        change((now) => {
          const there = desk.last(now.windows, (win) => appOf(win.path) === "machine");
          return there ? desk.front(now, there.id) : desk.open(now, HOME.machine, area);
        }),
    },
  ];

  return (
    <div className="desk" data-immersed={immersed} data-peek={peek}>
      <header className="menubar" aria-label={t.menuBar}>
        <span className="menubar-brand">{strings.appName}</span>
        {top && <span className="menubar-app">{t.apps[appOf(top.path)]}</span>}
        {top && <span className="menubar-title ellipsis">{titleOf(top.path) !== t.apps[appOf(top.path)] && titleOf(top.path)}</span>}
        <Menu {...menuOf(t.windowMenu)} entries={windowEntries} />
        <span className="spacer" />
        {tools.length > 0 && <Menu {...menuOf(t.usage(Math.round(fullest)))} entries={usageEntries} side="right" />}
        {waiting > 0 && (
          <span className="menubar-waiting" title={t.waiting(waiting)} aria-label={t.waiting(waiting)}>
            <i /> {waiting}
          </span>
        )}
        <button className="menu-name bar-icon" aria-label={t.all} title={`${t.all} ${shown(KEYS.all)}`} aria-pressed={overview} onClick={() => act("all")}>
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinejoin="round" aria-hidden="true">
            <rect x="3.5" y="5" width="7.5" height="6" rx="1.2" />
            <rect x="13" y="5" width="7.5" height="6" rx="1.2" />
            <rect x="3.5" y="13" width="7.5" height="6" rx="1.2" />
            <rect x="13" y="13" width="7.5" height="6" rx="1.2" />
          </svg>
        </button>
        <button className="menu-name bar-icon" aria-label={t.search} title={`${t.search} ${shown(KEYS.search)}`} onClick={() => act("search")}>
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden="true">
            <circle cx="10.5" cy="10.5" r="6" />
            <path d="M15 15l5 5" />
          </svg>
        </button>
        {host && <span className="menubar-host ellipsis">{host}</span>}
        <Clock />
      </header>
      <div className="desk-area" ref={space} data-overview={overview} data-moving={moving}>
        {area &&
          loaded &&
          state.windows.map((win, index) => (
            <Frame key={win.id} win={win} order={index + 1} isFront={win === top} area={area} change={change} spot={spots?.get(win.id)} onPick={() => {
              showAll(false);
              change((now) => desk.front(now, win.id));
            }}>
              <Place path={win.path} onPath={(path) => change((now) => desk.moved(now, win.id, path))}>
                <Routes>{screenRoutes(onSignedOut)}</Routes>
              </Place>
            </Frame>
          ))}
      </div>
      {searching && <Search items={found} onClose={closeSearch} />}
      {immersed && !peek && (
        <button className="dock-handle" aria-label={t.showDock} onPointerEnter={() => setPeek(true)} onClick={() => setPeek(true)}>
          <span />
        </button>
      )}
      <nav className="dock" aria-label={t.dock} onPointerEnter={() => (onDock.current = true)} onPointerLeave={() => (onDock.current = false)}>
        {APPS.map((app) => (
          <button
            key={app}
            aria-label={t.apps[app]}
            title={t.apps[app]}
            data-dock={app}
            data-open={state.windows.some((win) => appOf(win.path) === app)}
            data-front={frontApp === app}
            onClick={() => area && change((now) => desk.activate(now, app, HOME[app], area))}
          >
            <Mark app={app} />
            <span className="dock-name">{t.apps[app]}</span>
          </button>
        ))}
        {docs.length > 0 && <span className="dock-rule" aria-hidden="true" />}
        {docs.map((doc) => (
          <button key={doc.to} aria-label={doc.name} title={`${doc.name} · ${doc.review.title}`} data-open={state.windows.some((win) => win.path === doc.to)} onClick={() => show(doc.to)}>
            <span className="app-mark doc-mark" data-kind={doc.review.kind} aria-hidden="true">
              {TOOL_MARKS[doc.review.tool] ?? doc.review.tool.slice(0, 1).toUpperCase()}
            </span>
            <span className="dock-name ellipsis">{doc.name}</span>
          </button>
        ))}
      </nav>
    </div>
  );
}
