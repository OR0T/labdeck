import { warm } from "../reviews/warm";
import { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { createPath, MemoryRouter, parsePath, Routes, UNSAFE_LocationContext, UNSAFE_NavigationContext, UNSAFE_RouteContext, useLocation, type To } from "react-router-dom";
import { api, ApiError, keyed } from "../api";
import { useEvents } from "../events-context";
import { fileSize } from "../files/format";
import { HostContext } from "../host";
import { useGuide, Welcome } from "../guide/Welcome";
import { percent, used } from "../machine/format";
import { useLoad, useUsage } from "../machine/usage";
import { readPref, writePref } from "../prefs";
import type { Library } from "../papers/Papers";
import { listed, type Review } from "../reviews/Reviews";
import { screenRoutes } from "../screens/routes";
import { waitingAgent } from "../screens/Sessions";
import { PinMark } from "../session/PinTabs";
import { sessionPath } from "../session/select";
import { strings } from "../strings";
import { Mark } from "./marks";
import { Menu, type Entry } from "./Menu";
import { Dialog } from "../ui/Dialog";
import { chosenDockSide, dockKept, keepDock, onDock, withMouse } from "./dock";
import { BAR_TOUCH_PULL_PX, barKept, FullBar, keepBar, onBarKept } from "./fullBar";
import { useFullScreen } from "./fullScreen";
import { useWide } from "./useWide";
import { arrive, DURATION, leave } from "./motion";
import { Away, Front, Seen } from "./seen";
import { Search, type Found } from "./Search";
import { SpaceBar } from "./SpaceBar";
import { titleOf, useMountedWindows } from "./spacePreview";
import { cardWindowGeometry, dragShiftFor, stripMetrics, type CardWindowGeometry } from "./spaces";
import { SpacesStrip } from "./SpacesStrip";
import { type RowDrag } from "./useRowReorder";
import * as desk from "./windows";
import { chosenWallpaper, onWallpaper, wallpaperVersion } from "./wallpaper";
import { appOf, HOME, type App, type Area, type Desk, type Spot, type Win } from "./windows";
import "../session/session.css";
import "./desktop.css";
import "./glass.css";
import "./shell.css";
import "./spaces.css";

const t = strings.desktop;
const APPS = Object.keys(HOME) as App[];
/** A window let go this close to an edge takes that half of the screen; at the top, all of it. */
/** How far the pointer goes before a window in a zone, or filling the space, is taken out of it:
 *  less is a click, and a double click fills it or gives it back its size. */
const LIFT = 5;
/** How near the Dock's edge the pointer can be last seen as it goes out of the page, for the Dock
 *  to come out: a quick hand is last seen some way before the edge. */
const LEAVE_NEAR = 48;
/** How wide the line between windows put side by side is to take hold of. */
const DIVIDER = 12;
/** What the review tools have open is asked for this often, for search. */
const TOOLS_EVERY_MS = 10_000;
/** Where a window that is not full can be taken to change its size. */
const HANDLES: desk.Handle[] = ["left", "right", "top", "bottom", "top-left", "top-right", "bottom-left", "bottom-right"];
/** The windows go to the server this long after they last changed. */
const SAVE_MS = 400;
const SAVE_AGAIN_MS = 5000;
/** The keys of the window menu, held with Control and Alt: neither a terminal nor the browser uses those. */
const KEYS = { new: "KeyN", close: "KeyW", minimise: "KeyM", full: "KeyF", left: "ArrowLeft", right: "ArrowRight", all: "ArrowUp", search: "KeyK" } as const;
type Act = keyof typeof KEYS;
const shown = (code: string) => `⌃⌥${code.startsWith("Key") ? code.slice(3) : ({ ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑" })[code]}`;

const iconOf = (app: App) => document.querySelector(`.dock [data-dock="${app}"]`);

/** A router of the window's own, so each window is at a place of its own. */
function Place({ path, onPath, onOther, children }: { path: string; onPath: (path: string) => void; onOther: (path: string) => void; children: ReactNode }) {
  const start = useRef(path);
  return (
    // The page's own router is around the desktop; a window starts over inside it.
    <UNSAFE_LocationContext.Provider value={null as never}>
      <UNSAFE_RouteContext.Provider value={{ outlet: null, matches: [], isDataRoute: false }}>
        <MemoryRouter initialEntries={[start.current]}>
          <Told onPath={onPath} />
          <Stays onOther={onOther}>{children}</Stays>
        </MemoryRouter>
      </UNSAFE_RouteContext.Provider>
    </UNSAFE_LocationContext.Provider>
  );
}

/** A window stays with its application: what leads to another one opens beside it, so that what was
 *  being done is still there. */
function Stays({ onOther, children }: { onOther: (path: string) => void; children: ReactNode }) {
  const router = useContext(UNSAFE_NavigationContext);
  const { pathname, search } = useLocation();
  const app = appOf(pathname + search);
  const other = useRef(onOther);
  other.current = onOther;
  const own = useMemo(() => {
    const push = (to: To, ...rest: unknown[]) => {
      const path = createPath(typeof to === "string" ? parsePath(to) : to);
      if (appOf(path) !== app) other.current(path);
      else (router.navigator.push as (to: To, ...rest: unknown[]) => void)(to, ...rest);
    };
    return { ...router, navigator: { ...router.navigator, push } };
  }, [router, app]);
  return <UNSAFE_NavigationContext.Provider value={own}>{children}</UNSAFE_NavigationContext.Provider>;
}

function Told({ onPath }: { onPath: (path: string) => void }) {
  const location = useLocation();
  const path = location.pathname + location.search;
  useEffect(() => onPath(path), [path, onPath]);
  return null;
}

type Wall = { choice: string; version: number };
const wallPicture = (wall: Wall) => (wall.choice === "image" ? { backgroundImage: `url("${keyed(`/api/wallpaper?v=${wall.version}`)}")` } : undefined);
/** The copy of the wallpaper behind a window is drawn this many times smaller, and goes this far past
 *  the desktop's edges, which the blur would else let fade. */
const GLASS_SCALE = 8;
const GLASS_PAST = 80;

interface FrameProps {
  win: Win;
  order: number;
  isFront: boolean;
  area: Area;
  change: (how: (now: Desk) => Desk) => void;
  /** Where it is while all windows are shown at once, and what choosing it there does. */
  spot?: Spot;
  onPick: () => void;
  /** Told the zone the window would go to if it were let go now, while it is dragged. */
  onZone: (zone: desk.Zone | null) => void;
  /** Its handles that lie along a line it shares with the window beside it, which are left out. */
  along: Set<desk.Handle>;
  /** The zone it goes to at an edge, given the other windows. */
  settle: (zone: desk.Zone) => desk.Zone;
  /** On the desktop shown. */
  here: boolean;
  /** Whether this window's content is currently mounted. */
  mounted: boolean;
  /** While overview is open: live preview placement inside another desktop's card. */
  card?: { space: number; geo: CardWindowGeometry; offsetX: number; dragging: boolean; zIndex: number };
  /** While all windows are shown at once: the window dropped on a desktop of the strip, or on its plus. */
  onMoveTo: (space: number | "new") => void;
  /** Wholly under other windows. */
  under: boolean;
  /** The desktop's wallpaper, which shows through a window of glass. */
  wall: Wall;
  /** Told the window that is on its way out, and no longer hides those under it. */
  onLeaving: (id: number | undefined) => void;
  children: ReactNode;
}

function Frame({ win, order, isFront, area, change, spot, onPick, onZone, along, settle, here, mounted, card, onMoveTo, under, wall, onLeaving, children }: FrameProps) {
  const frame = useRef<HTMLElement>(null);
  const barEl = useRef<HTMLElement>(null);
  const app = appOf(win.path);
  const title = titleOf(win.path);
  const shown = !win.min;
  const visible = (shown && here) || Boolean(spot);
  const inCard = Boolean(card && !spot);
  // A window of which nothing shows is not laid out or drawn; what it holds stays as it is. One
  // that still has the keyboard is left alone until the keyboard goes elsewhere, as hiding it
  // would take the keyboard from it.
  const [hide, setHide] = useState(false);
  useEffect(() => {
    const own = frame.current;
    if (!under || !own) return setHide(false);
    let later: ReturnType<typeof setTimeout> | undefined;
    const look = () => setHide(!own.contains(document.activeElement));
    // Where the keyboard went is known only after it has gone.
    const left = () => (later = setTimeout(look));
    look();
    own.addEventListener("focusout", left);
    return () => {
      clearTimeout(later);
      own.removeEventListener("focusout", left);
    };
  }, [under]);
  const unseen = under && hide && !spot && !inCard;
  // A full window hides its title bar until the pointer rests at the top edge, touch reveals it,
  // or a button / menu / drag inside it holds it open. Kept by its pin, it does not hide.
  const kept = useSyncExternalStore(onBarKept, barKept);
  const hides = win.full && !kept && !spot && !inCard;
  const [barShown, setBarShown] = useState(false);
  const pointerOverBar = useRef(false);
  const barPointerDown = useRef(false);
  const fullBar = useRef<FullBar | null>(null);
  if (!fullBar.current) fullBar.current = new FullBar(setBarShown);

  useEffect(() => {
    const ctrl = fullBar.current!;
    if (!hides) {
      ctrl.reset();
      return;
    }
    ctrl.enterFull(pointerOverBar.current);
  }, [hides]);
  useEffect(() => () => fullBar.current?.reset(), []);
  useEffect(() => {
    if (!hides || !barEl.current) return;
    const el = barEl.current;
    const syncMenu = () => fullBar.current?.setMenuOpen(Boolean(el.querySelector('[aria-expanded="true"]')));
    syncMenu();
    const observer = new MutationObserver(syncMenu);
    observer.observe(el, { attributes: true, subtree: true, attributeFilter: ["aria-expanded"] });
    return () => observer.disconnect();
  }, [hides]);

  // Out of its icon when it opens and when it comes back from the Dock.
  useLayoutEffect(() => {
    if (shown && frame.current) arrive(frame.current, iconOf(app));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shown]);

  // A window behind another is worked in as it is, and a press in it brings it forward. A press
  // in a page inside it is that page's own, which the desktop does not hear: the page taking the
  // keyboard from the desktop is what tells it.
  useEffect(() => {
    if (isFront || spot) return;
    const taken = () => frame.current?.contains(document.activeElement) && change((now) => desk.front(now, win.id));
    window.addEventListener("blur", taken);
    return () => window.removeEventListener("blur", taken);
  }, [isFront, spot, win.id, change]);

  /** Follows the pointer from where it went down until it is let go; `each` is told how far it
   *  went and where it is. `end` hears of a pointer let go, and of one taken away as `null`. */
  const drag = (event: ReactPointerEvent, each: (dx: number, dy: number, x: number, y: number) => void, end?: (at: [number, number] | null) => void) => {
    if (event.button !== 0 || (event.target as Element).closest("button")) return;
    event.preventDefault();
    const grip = event.currentTarget as HTMLElement;
    grip.setPointerCapture(event.pointerId);
    const [x0, y0] = [event.clientX, event.clientY];
    const onMove = (moved: PointerEvent) => each(moved.clientX - x0, moved.clientY - y0, moved.clientX, moved.clientY);
    const onEnd = (ended: PointerEvent) => {
      grip.removeEventListener("pointermove", onMove);
      grip.removeEventListener("pointerup", onEnd);
      grip.removeEventListener("pointercancel", onEnd);
      end?.(ended.type === "pointerup" ? [ended.clientX, ended.clientY] : null);
    };
    grip.addEventListener("pointermove", onMove);
    grip.addEventListener("pointerup", onEnd);
    grip.addEventListener("pointercancel", onEnd);
  };
  /** Taken by its title bar, as on Windows: a window in a zone or filling the space comes out
   *  at its own size under the pointer, and let go at an edge it goes to the zone shown there. */
  const move = (event: ReactPointerEvent) => {
    const space = frame.current?.parentElement?.getBoundingClientRect();
    const own = frame.current?.getBoundingClientRect();
    if (!space || !own) return;
    const share = (event.clientX - own.left) / own.width;
    const down = event.clientY - own.top;
    const inSpace = (x: number, y: number): [number, number] => [x - space.left, y - space.top];
    /** Where the window is when the pointer is where it went down; none until it is taken out. */
    let from = desk.liftable(win, area) ? null : { x: win.x, y: win.y };
    let dragged = false;
    /** The zone shown, which is where the window goes when it is let go. */
    let zone: desk.Zone | null = null;
    drag(
      event,
      (dx, dy, x, y) => {
        if (!dragged && Math.hypot(dx, dy) < LIFT) return;
        if (!dragged) fullBar.current?.setDragging(true);
        dragged = true;
        frame.current?.setAttribute("data-dragging", "true");
        const at = inSpace(x, y);
        if (!from) {
          const size = desk.floating(win, area);
          from = { x: Math.round(at[0] - share * size.w) - dx, y: Math.round(at[1] - down) - dy };
          change((now) => desk.lift(now, win.id, at, share, down, area));
          zone = desk.zoneAt(at[0], at[1], area);
          zone = zone && settle(zone);
        } else {
          // Where the pointer takes it, past an edge too, with the place it was taken at under the
          // pointer. The pointer itself at an edge shows the zone there.
          const to = { x: from.x + dx, y: from.y + dy };
          change((now) => desk.place(now, win.id, to, area));
          const found = desk.zoneAt(at[0], at[1], area);
          zone = found && settle(found);
        }
        onZone(zone);
      },
      (end) => {
        frame.current?.removeAttribute("data-dragging");
        fullBar.current?.setDragging(false);
        onZone(null);
        const to = end && zone;
        if (to === "full") pointerOverBar.current = true;
        if (to) change((now) => desk.snap(now, win.id, to, area));
      },
    );
  };
  /** All windows shown at once: a press picks this one, a drag takes it to a desktop of the strip. */
  const carry = (event: ReactPointerEvent) => {
    const section = frame.current;
    if (!spot || !section || event.button !== 0 || (event.target as Element).closest(".spread-close")) return;
    event.preventDefault();
    section.setPointerCapture(event.pointerId);
    const [x0, y0] = [event.clientX, event.clientY];
    let moved = false;
    const onMove = (now: PointerEvent) => {
      const [dx, dy] = [now.clientX - x0, now.clientY - y0];
      if (!moved && Math.hypot(dx, dy) < LIFT) return;
      moved = true;
      section.setAttribute("data-carried", "true");
      section.style.translate = `${dx}px ${dy}px`;
    };
    const onEnd = (ended: PointerEvent) => {
      section.removeEventListener("pointermove", onMove);
      section.removeEventListener("pointerup", onEnd);
      section.removeEventListener("pointercancel", onEnd);
      section.removeAttribute("data-carried");
      section.style.translate = "";
      if (ended.type !== "pointerup") return;
      if (!moved) return onPick();
      const card = document.elementsFromPoint(ended.clientX, ended.clientY).map((element) => element.closest<HTMLElement>("[data-space-card]")).find(Boolean);
      if (card) onMoveTo(card.dataset.spaceCard === "new" ? "new" : Number(card.dataset.spaceCard));
    };
    section.addEventListener("pointermove", onMove);
    section.addEventListener("pointerup", onEnd);
    section.addEventListener("pointercancel", onEnd);
  };
  /** Into its icon in the Dock, and then `then`. */
  const away = (then: (now: Desk) => Desk) => {
    onLeaving(win.id);
    leave(frame.current, iconOf(app), () => {
      onLeaving(undefined);
      change(then);
    });
  };
  const resize = (event: ReactPointerEvent, handle: desk.Handle) => {
    const start = { x: win.x, y: win.y, w: win.w, h: win.h };
    drag(
      event,
      (dx, dy) => {
        frame.current?.setAttribute("data-dragging", "true");
        change((now) => desk.place(now, win.id, desk.stretch(start, handle, dx, dy, area), area));
      },
      () => frame.current?.removeAttribute("data-dragging"),
    );
  };

  const edgeTouchDown = (event: ReactPointerEvent) => {
    if (event.pointerType === "mouse") return;
    const [x0, y0, id] = [event.clientX, event.clientY, event.pointerId];
    const onHandle = (event.target as Element).closest(".win-bar-handle") !== null;
    let pulled = false;
    let movedFar = false;
    const onMove = (moved: PointerEvent) => {
      if (moved.pointerId !== id) return;
      const dx = moved.clientX - x0;
      const dy = moved.clientY - y0;
      if (Math.hypot(dx, dy) >= LIFT) movedFar = true;
      if (dy >= BAR_TOUCH_PULL_PX && dy > Math.abs(dx)) {
        pulled = true;
        fullBar.current?.revealForTouch();
        done();
      }
    };
    const onUp = (ended: PointerEvent) => {
      if (ended.pointerId !== id) return;
      if (!pulled && onHandle && !movedFar) fullBar.current?.revealForTouch();
      done();
    };
    const done = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", done);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", done);
  };

  return (
    <section
      ref={frame}
      className="win"
      role={inCard ? undefined : "dialog"}
      aria-label={inCard ? undefined : title}
      aria-hidden={inCard || undefined}
      data-testid="window"
      data-win-id={win.id}
      data-front={isFront}
      data-full={win.full}
      data-under={under || undefined}
      data-covered={unseen || undefined}
      data-in-card={inCard ? card!.space : undefined}
      data-card-dragging={inCard && card!.dragging ? "true" : undefined}
      data-bar-shown={hides ? barShown : undefined}
      data-bar-kept={(win.full && kept) || undefined}
      hidden={!visible && !inCard}
      style={{
        ...(win.full ? { left: 0, top: 0, width: area.w, height: area.h } : { left: win.x, top: win.y, width: win.w, height: win.h }),
        ...(spot && { left: spot.x, top: spot.y, transform: `scale(${spot.scale})` }),
        ...(inCard && {
          left: card!.geo.left,
          top: card!.geo.top,
          transform: `translate3d(${card!.offsetX}px, 0, 0) scale(${card!.geo.scale})`,
          clipPath: card!.geo.clipPath,
        }),
        zIndex: inCard ? card!.zIndex : order,
      }}
      onPointerDownCapture={() => !spot && !inCard && !isFront && change((now) => desk.front(now, win.id))}
      onPointerDown={carry}
    >
      {!unseen && (
        <div className="win-glass" aria-hidden="true">
          <div
            style={{
              width: (area.w + 2 * GLASS_PAST) / GLASS_SCALE,
              height: (area.h + 2 * GLASS_PAST) / GLASS_SCALE,
              transform: `translate(${-GLASS_PAST - (win.full ? 0 : win.x)}px, ${-GLASS_PAST - (win.full ? 0 : win.y)}px) scale(${GLASS_SCALE})`,
            }}
          >
            <i data-wallpaper={wall.choice} style={wallPicture(wall)} />
          </div>
        </div>
      )}
      {win.full && !kept && !spot && (
        <div
          className="win-bar-edge"
          onPointerEnter={(event) => event.pointerType === "mouse" && fullBar.current?.edgeEnter()}
          onPointerLeave={(event) => event.pointerType === "mouse" && fullBar.current?.edgeLeave()}
          onPointerDown={edgeTouchDown}
        >
          <button
            type="button"
            className="win-bar-handle"
            tabIndex={-1}
            aria-label={t.showTitleBar}
            title={t.showTitleBar}
            onClick={() => fullBar.current?.revealForTouch()}
          />
        </div>
      )}
      <header
        ref={barEl}
        className="win-bar"
        onPointerEnter={(event) => {
          if (event.pointerType !== "mouse") return;
          pointerOverBar.current = true;
          if (hides) fullBar.current?.barEnter();
        }}
        onPointerLeave={(event) => {
          if (event.pointerType !== "mouse") return;
          pointerOverBar.current = false;
          if (hides) fullBar.current?.barLeave(event.relatedTarget instanceof HTMLIFrameElement);
        }}
        onPointerDownCapture={() => {
          barPointerDown.current = true;
          setTimeout(() => (barPointerDown.current = false), 0);
        }}
        onFocus={(event) => {
          if (!hides) return;
          const keyboard = !barPointerDown.current || (event.target instanceof Element && event.target.matches(":focus-visible"));
          if (keyboard) fullBar.current?.setFocused(true);
        }}
        onBlur={(event) => {
          if (!barEl.current?.contains(event.relatedTarget as Node | null)) fullBar.current?.setFocused(false);
        }}
        onPointerDown={move}
        onDoubleClick={() => change((now) => desk.toggleFull(now, win.id))}
      >
        {/* Close, put away and fill, at the left of the bar as on a Mac. */}
        <div className="win-lights" onDoubleClick={(event) => event.stopPropagation()}>
          {/* Each sign drawn on the middle of its light: a typed ×, − or + sits by its font's
              lines, a little above the middle. */}
          <button className="close" aria-label={t.closeWindow} title={t.closeWindow} onClick={() => away((now) => desk.close(now, win.id))}>
            <svg viewBox="0 0 8 8" aria-hidden="true">
              <path d="M2 2l4 4M6 2L2 6" />
            </svg>
          </button>
          <button className="min" aria-label={t.minimise} title={t.minimise} onClick={() => away((now) => desk.minimise(now, win.id))}>
            <svg viewBox="0 0 8 8" aria-hidden="true">
              <path d="M1.5 4h5" />
            </svg>
          </button>
          <button className="full" aria-label={t.full} title={t.full} onClick={() => change((now) => desk.toggleFull(now, win.id))}>
            <svg viewBox="0 0 8 8" aria-hidden="true">
              <path className="fill" d="M2 2h2.6L2 4.6zM6 6H3.4L6 3.4z" />
            </svg>
          </button>
        </div>
        <div className="win-title ellipsis">{title}</div>
        {win.full && !spot && (
          <button type="button" className="win-pin" aria-pressed={kept} aria-label={t.keepTitleBar} title={t.keepTitleBar} onClick={() => keepBar(!kept)} onDoubleClick={(event) => event.stopPropagation()}>
            <PinMark pinned={kept} />
          </button>
        )}
      </header>
      <div
        className="win-body shell-main"
        // On its way from the bar to a tab under it, the pointer keeps both where they are.
        onPointerOver={(event) => {
          if (event.pointerType === "mouse" && hides && fullBar.current?.shown && (event.target as Element).closest(".session-tabs")) fullBar.current.barEnter();
        }}
        onPointerOut={(event) => {
          const tabs = (event.target as Element).closest(".session-tabs");
          if (event.pointerType === "mouse" && hides && tabs && !tabs.contains(event.relatedTarget as Node | null)) fullBar.current?.barLeave();
        }}
      >
        <Away.Provider value={!visible && !inCard}>
          <Front.Provider value={isFront && shown && here && !spot}>
            <Seen.Provider value={(visible || inCard) && !unseen}>{(visible || mounted) && children}</Seen.Provider>
          </Front.Provider>
        </Away.Provider>
      </div>
      {spot && (
        // Its name under it and a cross over its corner, at their own size whatever its scale.
        <>
          <div className="spread-title ellipsis" style={{ fontSize: 13 / spot.scale, marginTop: 8 / spot.scale }}>
            {title}
          </div>
          <button
            className="spread-close"
            aria-label={t.closeOne(title)}
            title={t.closeOne(title)}
            style={{ left: -12 / spot.scale, top: -12 / spot.scale, transform: `scale(${1 / spot.scale})` }}
            onClick={() => change((now) => desk.close(now, win.id))}
          >
            ×
          </button>
        </>
      )}
      {!win.full &&
        HANDLES.filter((handle) => !along.has(handle)).map((handle) => (
          // A finger is as wide as the bar and the edge over it together, so on that edge it has the bar: it moves the
          // window. The edge lies over the top of the bar, and a double click there fills the space as on the rest of it.
          <div
            key={handle}
            className={`win-size ${handle}`}
            aria-label={`${t.resize}: ${t.sides[handle]}`}
            onPointerDown={(event) => (handle === "top" && event.pointerType === "touch" ? move(event) : resize(event, handle))}
            onDoubleClick={handle === "top" ? () => change((now) => desk.toggleFull(now, win.id)) : undefined}
          />
        ))}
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

/** The windows wholly under others, from a moment after they came to be: a window on its way in
 *  leaves them in view until it is there, and one that is uncovered is drawn at once. */
export function useCovered(state: Desk, area: Area | null, overview: boolean, leaving: number | undefined): (id: number) => boolean {
  const now = area && !overview ? [...desk.covered(state, area, leaving)] : [];
  const key = now.join();
  const [settled, setSettled] = useState("");
  useEffect(() => {
    // One uncovered for a moment waits again, so it is drawn while anything still moves over it.
    setSettled((before) => before.split(",").filter((id) => key.split(",").includes(id)).join());
    const timer = setTimeout(() => setSettled(key), DURATION.window + 50);
    return () => clearTimeout(timer);
  }, [key]);
  const were = settled.split(",");
  return (id) => now.includes(id) && were.includes(String(id));
}

/** What was not saved yet when the page was left. The page that comes next in this tab, after a
 *  reload, asks the server for the windows before the last save has reached it, if it does at all. */
const LEFT = "labdeck.desk-left";
const LEFT_MS = 10_000;
function keepLeft(state: Desk) {
  try {
    sessionStorage.setItem(LEFT, JSON.stringify({ at: Date.now(), desk: state }));
  } catch {
    // The server's stands.
  }
}
function takeLeft(): Desk | null {
  try {
    const left = JSON.parse(sessionStorage.getItem(LEFT) ?? "null") as { at: number; desk: Desk } | null;
    sessionStorage.removeItem(LEFT);
    return left && Math.abs(Date.now() - left.at) < LEFT_MS ? left.desk : null;
  } catch {
    return null;
  }
}

/** The whole screen as a desktop: a menu bar, windows, and a Dock of applications. */
export function Desktop({ onSignedOut }: { onSignedOut: () => void }) {
  const host = useContext(HostContext);
  const guide = useGuide();
  const guideMenu = useRef<HTMLButtonElement>(null);
  const { snapshot } = useEvents();
  const outer = useLocation();
  const space = useRef<HTMLDivElement>(null);
  const [area, setArea] = useState<Area | null>(null);
  const [state, setState] = useState<Desk>(() => readPref<Desk>("desk", desk.EMPTY));
  const change = useCallback((how: (now: Desk) => Desk) => setState(how), []);

  useLayoutEffect(() => {
    const element = space.current!;
    let settled = 0;
    const measure = () => {
      setArea({ w: element.clientWidth, h: element.clientHeight });
      // The windows follow their space at once, as it grows or shrinks: they slide only when it
      // is they that are moved. The mark stays until the windows fitted to this size are drawn.
      element.setAttribute("data-fitting", "true");
      cancelAnimationFrame(settled);
      settled = requestAnimationFrame(() => (settled = requestAnimationFrame(() => element.removeAttribute("data-fitting"))));
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(element);
    return () => {
      watch.disconnect();
      cancelAnimationFrame(settled);
    };
  }, []);

  // The windows are the account's: what the server has replaces what this browser remembers,
  // and every change goes back to it. Without the server the browser's own copy carries on.
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    let over = false;
    api.get<{ desk: Desk | null }>("/api/desk").then(
      (kept) => {
        if (over) return;
        const last = takeLeft() ?? kept.desk;
        if (last) setState(last);
        setLoaded(true);
      },
      () => !over && setLoaded(true),
    );
    return () => {
      over = true;
    };
  }, []);
  // What comes from the server may have been left on a screen of another size.
  useEffect(() => {
    if (area) change((now) => desk.fit(now, area));
  }, [area, loaded, change]);
  const unsaved = useRef<Desk | null>(null);
  /** On its way to the server; leaving the page stops it. */
  const sending = useRef<Desk | null>(null);
  /** The last one sent: an older one that failed must not go over it. */
  const newest = useRef<Desk | null>(null);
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
    const now = unsaved.current ?? (leaving ? sending.current : null);
    if (!now) return;
    unsaved.current = null;
    sending.current = now;
    newest.current = now;
    if (leaving) keepLeft(now);
    const over = () => {
      if (sending.current === now) sending.current = null;
    };
    api.put("/api/desk", { desk: now }, leaving).then(over, (error: unknown) => {
      over();
      // Tried again while the server is not there, unless a later state is on its way already.
      if (leaving || unsaved.current || newest.current !== now || !(error instanceof ApiError) || error.status !== 0) return;
      unsaved.current = now;
      setTimeout(() => save(false), SAVE_AGAIN_MS);
    });
  };

  // An address the page is opened at, or sent to by a notice, is a window: the one already
  // there, or a new one.
  const asked = outer.pathname + outer.search;
  const ready = area !== null && loaded;
  useEffect(() => {
    if (!area || !loaded) return;
    change((now) => {
      // The bare address asks for nothing: the desktop is its wallpaper and what was left open.
      if (asked === "/") return now;
      const wanted = asked;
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
  const [spaceDrag, setSpaceDrag] = useState<RowDrag | null>(null);
  const [stripScroll, setStripScroll] = useState(0);
  const [announcement, setAnnouncement] = useState("");
  const showAll = (on: boolean) => {
    setOverview(on);
    if (!on) {
      setSpaceDrag(null);
      setStripScroll(0);
    }
    setMoving(true);
  };
  useEffect(() => {
    if (!moving) return;
    const timer = setTimeout(() => setMoving(false), DURATION.window + 50);
    return () => clearTimeout(timer);
  }, [moving, overview]);
  useEffect(() => {
    if (!overview) return;
    const key = (event: KeyboardEvent) => event.key === "Escape" && !event.defaultPrevented && showAll(false);
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [overview]);
  const current = desk.shownSpace(state);
  const spaces = desk.spacesOf(state);
  const mountedIds = useMountedWindows(state.windows, current, overview);
  const [leaving, setLeaving] = useState<number>();
  const under = useCovered(state, area, overview, leaving);
  /** What a desktop is called: the name it was given, else its number. */
  const spaceName = (index: number) => spaces[index] || t.space(index + 1);
  const moveSpace = (from: number, to: number) => {
    if (from === to || from < 0 || from >= spaces.length || to < 0 || to >= spaces.length) return;
    const label = spaceName(from);
    change((now) => desk.moveSpace(now, from, to));
    setAnnouncement(t.spaceMoved(label, to + 1, spaces.length));
  };
  const moveSpaceRef = useRef(moveSpace);
  moveSpaceRef.current = moveSpace;
  const currentRef = useRef(current);
  currentRef.current = current;
  const metrics = overview && area ? stripMetrics(area, spaces.length) : null;
  /** All windows shown at once: those of the desktop shown, under the strip of desktops. */
  const spots = overview && area && metrics ? new Map([...desk.spread(state.windows.filter((win) => desk.spaceOf(win) === current), { w: area.w, h: area.h - metrics.stripH }, area)].map(([id, spot]) => [id, { ...spot, y: spot.y + metrics.stripH }])) : null;
  /** The desktop whose name is being changed. */
  const [naming, setNaming] = useState<{ space: number; name: string } | null>(null);
  /** The application whose windows are listed over its icon by a press of a finger, which has no
   *  hover, or by a right click. */
  const [listing, setListing] = useState<App | null>(null);
  /** Whether the press on a Dock icon now going on is a finger's. */
  const byFinger = useRef(false);
  const screen = useFullScreen();
  useEffect(() => {
    if (!listing) return;
    const away = (event: PointerEvent) => !(event.target as Element).closest?.(".dock-item") && setListing(null);
    document.addEventListener("pointerdown", away, true);
    return () => document.removeEventListener("pointerdown", away, true);
  }, [listing]);
  /** Where the window being dragged would go if it were let go now. */
  const [zone, setZone] = useState<desk.Zone | null>(null);
  const [wallpaper, setWallpaper] = useState(() => ({ choice: chosenWallpaper(), version: wallpaperVersion() }));
  useEffect(() => onWallpaper(() => setWallpaper({ choice: chosenWallpaper(), version: wallpaperVersion() })), []);
  const dockSide = useSyncExternalStore(onDock, chosenDockSide);
  // The Dock has no strip of its own: the windows have all the room, and it waits past its edge.
  // With a mouse the pointer at that edge calls it out, and so does the pointer going out of the
  // page across it, as in a browser's window the pointer does not stop at the page's edge. It stays
  // while the pointer is on it or outside the page, and goes when the pointer comes back over the
  // windows. Only a screen used with a mouse has that edge: an iPad's trackpad is a pointer too,
  // but its screen is a touch screen. The name in the menu bar keeps the Dock out over the windows,
  // wherever the pointer goes and whatever is pressed, until the name is pressed again; each device
  // remembers which.
  const mouse = useSyncExternalStore(onDock, withMouse);
  const kept = useSyncExternalStore(onDock, dockKept);
  const wide = useWide();
  const [called, setCalled] = useState(false);
  const dockOut = kept || called;
  useEffect(() => {
    const ours = (target: EventTarget | null) => target instanceof Element && target.closest(".dock, .dock-edge") !== null;
    const over = (event: PointerEvent) => event.pointerType === "mouse" && setCalled(mouse && ours(event.target));
    const out = (event: PointerEvent) => {
      if (!mouse || event.pointerType !== "mouse" || event.relatedTarget !== null) return;
      const { clientX: x, clientY: y } = event;
      setCalled(dockSide === "bottom" ? y >= window.innerHeight - LEAVE_NEAR : dockSide === "left" ? x <= LEAVE_NEAR : x >= window.innerWidth - LEAVE_NEAR);
    };
    document.addEventListener("pointerover", over);
    document.addEventListener("pointerout", out);
    return () => {
      document.removeEventListener("pointerover", over);
      document.removeEventListener("pointerout", out);
    };
  }, [dockSide, mouse]);
  const lines = area ? desk.dividers(state, area) : [];
  /** The highest of the windows in zones, which the lines between them go just over. */
  const zoneTop = Math.max(0, ...state.windows.map((win, index) => (win.zone && desk.onScreen(state, win) ? index + 1 : 0)));
  /** The line between windows put side by side, dragged: every window in a zone follows it. */
  const divideBy = (event: ReactPointerEvent, axis: keyof desk.Split) => {
    if (event.button !== 0 || !area || !space.current) return;
    event.preventDefault();
    const grip = event.currentTarget as HTMLElement;
    grip.setPointerCapture(event.pointerId);
    const room = space.current;
    const box = room.getBoundingClientRect();
    room.setAttribute("data-dividing", "true");
    const onMove = (moved: PointerEvent) => change((now) => desk.divide(now, axis, axis === "x" ? moved.clientX - box.left : moved.clientY - box.top, area));
    const onEnd = () => {
      room.removeAttribute("data-dividing");
      grip.removeEventListener("pointermove", onMove);
      grip.removeEventListener("pointerup", onEnd);
      grip.removeEventListener("pointercancel", onEnd);
    };
    grip.addEventListener("pointermove", onMove);
    grip.addEventListener("pointerup", onEnd);
    grip.addEventListener("pointercancel", onEnd);
  };

  const [searching, setSearching] = useState(false);
  const [papers, setPapers] = useState<Library["papers"]>([]);
  useEffect(() => {
    if (searching) api.get<Library>("/api/papers").then((library) => setPapers(library.papers), () => undefined);
  }, [searching]);
  /** Brings the window showing `path` forward, or opens one. */
  const show = (path: string) =>
    area &&
    change((now) => {
      // A session is shown by its window whichever way that shows it.
      const there = desk.last(now.windows, (win) => win.path === path) ?? (path.startsWith("/s/") ? desk.last(now.windows, (win) => win.path.split("?")[0] === path) : undefined);
      return there ? desk.front(now, there.id) : desk.open(now, path, area);
    });
  const closeSearch = useCallback(() => setSearching(false), []);

  // What the review tools have open: each is in the Dock beside the applications.
  const [reviews, setReviews] = useState<Review[]>([]);
  const lastReviews = useRef("");
  useEffect(() => {
    let over = false;
    const ask = () =>
      document.visibilityState === "visible" &&
      void api.get<Review[]>("/api/reviews").then(
        (found) => {
          if (over) return;
          warm(listed(found).map(({ review }) => review.port));
          const serialized = JSON.stringify(found);
          if (serialized !== lastReviews.current) {
            lastReviews.current = serialized;
            setReviews(found);
          }
        },
        () => undefined,
      );
    ask();
    const timer = setInterval(ask, TOOLS_EVERY_MS);
    return () => {
      over = true;
      clearInterval(timer);
    };
  }, []);
  // The reader is no part of this: it is opened from the papers.
  const docs = listed(reviews);

  /** What the window menu and its keys do, to the window in front. */
  const act = (what: Act) => {
    if (!area) return;
    if (what === "all") return showAll(!overview);
    if (what === "search") return setSearching(true);
    if (what === "new") return change((now) => desk.open(now, HOME[frontApp ?? "terminal"], area));
    if (!top) return;
    const { id } = top;
    const away = (then: (now: Desk) => Desk) => {
      setLeaving(id);
      leave(document.querySelector('.win[data-front="true"]'), iconOf(appOf(top.path)), () => {
        setLeaving(undefined);
        change(then);
      });
    };
    if (what === "close") away((now) => desk.close(now, id));
    else if (what === "minimise") away((now) => desk.minimise(now, id));
    else if (what === "full") change((now) => desk.toggleFull(now, id));
    else change((now) => desk.snap(now, id, what, area));
  };
  const acting = useRef(act);
  acting.current = act;
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (!event.ctrlKey || !event.altKey || event.metaKey) return;
      if (event.target instanceof Element && event.target.closest("dialog")) return;
      if (event.shiftKey) {
        if (event.code === "ArrowLeft" || event.code === "ArrowRight") {
          event.preventDefault();
          event.stopPropagation();
          moveSpaceRef.current(currentRef.current, currentRef.current + (event.code === "ArrowLeft" ? -1 : 1));
        }
        return;
      }
      // A number shows that desktop.
      const number = /^Digit([1-9])$/.exec(event.code);
      if (number) {
        event.preventDefault();
        event.stopPropagation();
        change((now) => desk.showSpace(now, Number(number[1]) - 1));
        return;
      }
      const what = (Object.keys(KEYS) as Act[]).find((name) => KEYS[name] === event.code);
      if (!what) return;
      event.preventDefault();
      event.stopPropagation();
      acting.current(what);
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, []);

  const [menu, setMenu] = useState("");
  const menuOf = (name: string) => ({ name, open: menu === name, follow: menu !== "" && menu !== name, onOpen: (open: boolean) => setMenu(open ? name : "") });
  const entry = (what: Act, label: string, rule = false): Entry => ({ label, keys: shown(KEYS[what]), run: () => act(what), rule });
  const windowEntries: Entry[] = [
    entry("new", t.newWindow),
    ...(top ? [entry("close", t.closeWindow), entry("minimise", t.minimise, true), entry("full", t.full), entry("left", t.left), entry("right", t.right)] : []),
    entry("all", t.all, true),
    // The desktops: another, a name, reordering, taking this one away, and where the window in front goes.
    { label: t.addSpace, rule: true, run: () => change(desk.addSpace) },
    { label: `${t.nameSpace}…`, run: () => setNaming({ space: current, name: spaces[current] }) },
    ...(current > 0 ? [{ label: t.moveSpaceLeft, keys: "⌃⌥⇧←", run: () => moveSpace(current, current - 1) }] : []),
    ...(current < spaces.length - 1 ? [{ label: t.moveSpaceRight, keys: "⌃⌥⇧→", run: () => moveSpace(current, current + 1) }] : []),
    ...(spaces.length > 1 ? [{ label: t.removeSpace, run: () => change((now) => desk.removeSpace(now, current)) }] : []),
    ...(top && spaces.length > 1
      ? [
          { label: t.moveTo, rule: true },
          ...spaces.flatMap((_, index) => (index === current ? [] : [{ label: spaceName(index), run: () => change((now) => desk.moveToSpace(now, top.id, index)) }])),
        ]
      : []),
    ...state.windows.map((win, index) => ({
      label: spaces.length > 1 ? `${titleOf(win.path)} · ${spaceName(desk.spaceOf(win))}` : titleOf(win.path),
      checked: win === top,
      rule: index === 0,
      run: () => change((now) => desk.front(now, win.id)),
    })),
  ];
  const found: Found[] = searching
    ? [
        ...state.windows.map((win): Found => ({ label: titleOf(win.path), kind: "window", run: () => change((now) => desk.front(now, win.id)) })),
        ...APPS.map((app): Found => ({ label: t.apps[app], alias: app === "terminal" ? strings.nav.sessions : undefined, kind: "app", run: () => show(HOME[app]) })),
        { label: strings.guide.label, alias: "도움말 튜토리얼", kind: "app", run: () => guide.open("index") },
        ...(snapshot?.sessions ?? []).map((session): Found => ({ label: session.name, kind: "session", run: () => show(sessionPath(session.name)) })),
        ...docs.map((doc): Found => ({ label: `${doc.name} · ${doc.mark}`, kind: "review", run: () => show(doc.to) })),
        ...papers.map((paper): Found => ({ label: paper.name, kind: "paper", run: () => show(`/papers/view?path=${encodeURIComponent(paper.path)}`) })),
      ]
    : [];

  const load = useLoad();
  const openMachine = () =>
    area &&
    change((now) => {
      const there = desk.last(now.windows, (win) => appOf(win.path) === "machine");
      return there ? desk.front(now, there.id) : desk.open(now, HOME.machine, area);
    });
  const memoryUsed = load ? used(load.memory.total, load.memory.available) : null;
  const gpuBusy = load && load.gpus.length > 0 ? Math.max(...load.gpus.map((gpu) => gpu.busy ?? 0)) : null;
  // A bar too narrow for all of it tells the CPU alone; the rest is in the list under it.
  const loadName = [`CPU ${percent(load?.cpu.busy ?? null)}`, ...(wide ? [`${strings.machine.memory} ${percent(memoryUsed)}`, ...(gpuBusy === null ? [] : [`GPU ${percent(gpuBusy)}`])] : [])].join(" · ");
  const loadEntries: Entry[] = load
    ? [
        { label: `CPU ${percent(load.cpu.busy)} · ${strings.machine.cpuDetail(load.cpu.cores, load.cpu.load[0].toFixed(2))}` },
        { label: `${strings.machine.memory} ${percent(memoryUsed)} · ${fileSize(load.memory.total - load.memory.available)} / ${fileSize(load.memory.total)}` },
        ...load.gpus.map((gpu) => ({ label: `GPU ${gpu.index} ${percent(gpu.busy)} · ${fileSize(gpu.memory_used)} / ${fileSize(gpu.memory_total)}` })),
        ...load.disks.map((disk, index) => ({ label: `${disk.path} ${percent(used(disk.total, disk.available))} · ${strings.machine.left(fileSize(disk.available))}`, rule: index === 0 })),
        { label: t.usageOpen, rule: true, run: openMachine },
      ]
    : [];

  const tools = useUsage();
  const fullest = Math.max(0, ...tools.flatMap((tool) => tool.windows.map((one) => one.used)));
  const usageEntries: Entry[] = [
    ...tools.map((tool) => ({ label: [tool.name, ...tool.windows.map((one) => `${strings.machine.windows[one.window] ?? one.window} ${Math.round(one.used)}%`)].join(" · ") })),
    {
      label: t.usageOpen,
      rule: true,
      run: openMachine,
    },
  ];

  // A line of its own along the top of the screen, as on a Mac.
  const bar = (
  <header className="menubar" role="banner" aria-label={t.menuBar} onClick={(event) => event.stopPropagation()} onDoubleClick={(event) => event.stopPropagation()}>
    {/* The name keeps the Dock out, or lets it hide by itself again. */}
    <button className="menu-name menubar-brand" aria-pressed={kept} title={kept ? t.dockAutoHide : t.dockKeep} onClick={() => keepDock(!kept)}>
      {strings.appName}
    </button>
    <Menu {...menuOf(t.windowMenu)} entries={windowEntries} />
    <button ref={guideMenu} className="menu-name guide-menu" onClick={() => { showAll(false); guide.open("index"); }}>{strings.guide.label}</button>
    <SpaceBar
      spaces={spaces}
      current={current}
      spaceName={spaceName}
      onSelect={(index) => change((now) => desk.showSpace(now, index))}
      onRename={(index) => setNaming({ space: index, name: spaces[index] })}
      onAdd={() => change(desk.addSpace)}
      onMove={moveSpace}
    />
    <span className="spacer" />
    {load && <Menu {...menuOf(loadName)} entries={loadEntries} side="right" />}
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
    {screen && (
      <button className="menu-name bar-icon" aria-label={t.screen} title={t.screen} aria-pressed={screen.on} onClick={() => void screen.toggle()}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d={screen.on ? "M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5" : "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"} />
        </svg>
      </button>
    )}
    {host && wide && <span className="menubar-host ellipsis">{host}</span>}
    <Clock />
  </header>
  );

  return (
    <div className="desk" data-dock={dockSide} data-dock-out={dockOut}>
      {bar}
      {/* The wallpaper, behind the windows and the Dock's strip. */}
      <div className="desk-wall" aria-hidden="true" data-wallpaper={wallpaper.choice} style={wallPicture(wallpaper)} />
      <div
        className="desk-area"
        ref={space}
        data-overview={overview}
        data-moving={moving}
        // With all windows shown, a press on the wallpaper puts them back.
        onClick={(event) => overview && event.target === event.currentTarget && showAll(false)}
      >
        {ready && !overview && asked === "/" && state.windows.length === 0 && <Welcome desktop after={guideMenu} />}
        {area &&
          loaded &&
          // Always in the order they were opened: a window moved in the page while it is being
          // pressed loses the click. Which is over which is told by `order` alone.
          [...state.windows].sort((one, other) => one.id - other.id).map((win) => {
            const order = state.windows.indexOf(win) + 1;
            const winSpace = desk.spaceOf(win);
            const mounted = mountedIds.has(win.id);
            const inCard = Boolean(overview && metrics && !win.min && winSpace !== current && mounted);
            const draggingCard = inCard && spaceDrag?.from === winSpace;
            const cardOffset = inCard && spaceDrag ? (draggingCard ? spaceDrag.dx : dragShiftFor(winSpace, spaceDrag.from, spaceDrag.to, spaceDrag.step)) : 0;
            const card = inCard
              ? {
                  space: winSpace,
                  geo: cardWindowGeometry(win, winSpace, area, metrics!, 0, stripScroll),
                  offsetX: cardOffset,
                  dragging: draggingCard,
                  zIndex: (draggingCard ? state.windows.length + 500 : state.windows.length + 10) + order,
                }
              : undefined;
            return (
              <Frame key={win.id} win={win} order={order} isFront={win === top} area={area} change={change} spot={spots?.get(win.id)} onZone={setZone} along={desk.alongLines(win, lines)} settle={(zone) => desk.zoneFor(state, win.id, zone)} here={winSpace === current} mounted={mounted} card={card} under={under(win.id)} wall={wallpaper} onLeaving={setLeaving} onMoveTo={(to) => change((now) => {
                const there = to === "new" ? desk.addSpace(now, false) : now;
                return desk.moveToSpace(there, win.id, to === "new" ? desk.spacesOf(there).length - 1 : to);
              })} onPick={() => {
                showAll(false);
                change((now) => desk.front(now, win.id));
              }}>
                <Place path={win.path} onPath={(path) => change((now) => desk.moved(now, win.id, path))} onOther={show}>
                  <Routes>{screenRoutes(onSignedOut)}</Routes>
                </Place>
              </Frame>
            );
          })}
        {spots && area && metrics && (
          <SpacesStrip
            spaces={spaces}
            windows={state.windows}
            current={current}
            area={area}
            metrics={metrics}
            mountedIds={mountedIds}
            wallpaper={wallpaper}
            spaceName={spaceName}
            onSelect={(index) => {
              change((now) => desk.showSpace(now, index));
              showAll(false);
            }}
            onRename={(index) => setNaming({ space: index, name: spaces[index] })}
            onRemove={(index) => change((now) => desk.removeSpace(now, index))}
            onAdd={() => change((now) => desk.addSpace(now, false))}
            onMove={moveSpace}
            onDragChange={setSpaceDrag}
            onScrollChange={setStripScroll}
          />
        )}
        {zone && area && (
          // Over the other windows and under the one being dragged, which is in front.
          <div className="snap-zone" data-zone={zone} aria-hidden="true" style={(({ x, y, w, h }) => ({ left: x, top: y, width: w, height: h, zIndex: state.windows.length - 1 }))(desk.zoneRect(zone, area, state.split))} />
        )}
        {area &&
          !spots &&
          lines.map(({ axis, at, from, to }) => (
            <div
              key={axis}
              className="snap-divider"
              data-axis={axis}
              role="separator"
              aria-orientation={axis === "x" ? "vertical" : "horizontal"}
              aria-label={t.divider}
              // Over the windows put side by side, under any window in front of them.
              style={{ ...(axis === "x" ? { left: at - DIVIDER / 2, top: from, width: DIVIDER, height: to - from } : { top: at - DIVIDER / 2, left: from, height: DIVIDER, width: to - from }), zIndex: zoneTop }}
              onPointerDown={(event) => divideBy(event, axis)}
            />
          ))}
      </div>
      {searching && <Search items={found} onClose={closeSearch} />}
      {/* With a mouse, the line at the Dock's edge, which calls it out. */}
      {mouse && !kept && <div className="dock-edge" onMouseDown={(event) => event.preventDefault()} aria-hidden="true" />}
      <nav className="dock" aria-label={t.dock}>
        {APPS.map((app) => {
          const mine = state.windows.filter((win) => appOf(win.path) === app);
          return (
            <div key={app} className="dock-item" data-listed={listing === app}>
              {/* An icon opens another window of its application. Under a finger, which cannot see
                  the windows there are by resting on it, it lists them first and opens at the next press. */}
              <button
                className="dock-app"
                aria-label={t.apps[app]}
                title={t.apps[app]}
                data-dock={app}
                data-open={mine.length > 0}
                data-front={frontApp === app}
                onPointerDown={(event) => (byFinger.current = event.pointerType !== "mouse")}
                onClick={() => {
                  const finger = byFinger.current;
                  byFinger.current = false;
                  if (!area) return;
                  if (finger && mine.length > 0 && listing !== app) return setListing(app);
                  setListing(null);
                  change((now) => desk.open(now, HOME[app], area));
                }}
                onContextMenu={(event) => {
                  event.preventDefault();
                  setListing(listing === app ? null : app);
                }}
              >
                <Mark app={app} />
                <span className="dock-name">{t.apps[app]}</span>
              </button>
              {/* Its windows, over it while the pointer is on it: one brought forward, or closed. */}
              {mine.length > 0 && (
                <div className="dock-list" role="menu" aria-label={t.windowsOf(t.apps[app])}>
                  {mine.map((win) => (
                    <div key={win.id} className="dock-window" data-front={win === top}>
                      <button role="menuitem" className="dock-window-name" onClick={() => (setListing(null), change((now) => desk.front(now, win.id)))}>
                        <span className="ellipsis">{titleOf(win.path)}</span>
                        {(spaces.length > 1 || win.min) && <span className="dock-window-where">{[spaces.length > 1 ? spaceName(desk.spaceOf(win)) : "", win.min ? t.putAway : ""].filter(Boolean).join(" · ")}</span>}
                      </button>
                      <button role="menuitem" className="dock-window-close" aria-label={t.closeOne(titleOf(win.path))} title={t.closeOne(titleOf(win.path))} onClick={() => change((now) => desk.close(now, win.id))}>
                        ×
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          );
        })}
      </nav>
      <div className="sr-only" role="status" aria-live="polite" aria-atomic="true">
        {announcement}
      </div>
      {naming && (
        <Dialog title={t.nameSpace} onClose={() => setNaming(null)}>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              change((now) => desk.nameSpace(now, naming.space, naming.name));
              setNaming(null);
            }}
          >
            <label className="field">
              <span>{t.spaceName}</span>
              <input autoFocus value={naming.name} placeholder={t.space(naming.space + 1)} maxLength={40} onChange={(event) => setNaming({ ...naming, name: event.target.value })} />
            </label>
            <div className="actions">
              <button type="button" className="btn" onClick={() => setNaming(null)}>
                {strings.common.cancel}
              </button>
              <button className="btn primary">{strings.common.save}</button>
            </div>
          </form>
        </Dialog>
      )}
    </div>
  );
}
