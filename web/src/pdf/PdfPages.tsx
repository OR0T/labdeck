import { useEffect, useLayoutEffect, useRef, useState } from "react";
import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";
import { drawScale } from "../ink/model";
import { keepInPlace, pinch, type Focus } from "./pinch";
import { useRests } from "../shell/seen";
import { strings } from "../strings";
import "./pdf.css";

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

type Doc = Awaited<ReturnType<typeof pdfjs.getDocument>["promise"]>;
/** Puts something over a page that is near the screen; the answer takes it away again. */
export type Overlay = (host: HTMLElement, page: number) => () => void;

/** A4 until the page itself says. */
const USUAL_ASPECT = 1.414;
/** The zooms the buttons step through; a pinch may stop anywhere between the first and the last.
 *  The width of the screen is 100%, so on a wide screen a whole page fits only well under half. */
export const ZOOMS = [0.25, 0.33, 0.5, 0.75, 1, 1.5, 2, 3, 4];
const LEAST = ZOOMS[0];
const MOST = ZOOMS[ZOOMS.length - 1];

/** Gives a canvas's bitmap back at once; a phone allows little canvas memory in all. */
function letGo(canvas: HTMLCanvasElement) {
  canvas.width = 0;
  canvas.height = 0;
}

function PdfPage({ doc, number, rests, overlay }: { doc: Doc; number: number; rests: boolean; overlay?: Overlay }) {
  const holder = useRef<HTMLDivElement>(null);
  /** The drawing on screen. It is made here rather than by React, so that a new drawing,
   *  made aside, can take its place whole. */
  const canvas = useRef<HTMLCanvasElement | null>(null);
  const [close, setNear] = useState(false);
  const near = close && !rests;
  const [aspect, setAspect] = useState(USUAL_ASPECT);
  const [width, setWidth] = useState(0);

  useEffect(() => {
    const element = holder.current!;
    const seen = new IntersectionObserver((entries) => setNear(entries.some((entry) => entry.isIntersecting)), { rootMargin: "600px 0px" });
    const sized = new ResizeObserver(() => setWidth(Math.round(element.clientWidth)));
    seen.observe(element);
    sized.observe(element);
    return () => {
      seen.disconnect();
      sized.disconnect();
    };
  }, []);

  // The page is drawn when it comes near the screen, and again when its size changes.
  // Far from the screen it gives its bitmap back: a long paper would otherwise hold more
  // canvas memory than a phone or tablet allows. So it does once the whole page is hidden for a while.
  useEffect(() => {
    if (!near) {
      const shown = canvas.current;
      if (shown) {
        letGo(shown);
        shown.removeAttribute("data-drawn");
      }
      return;
    }
    if (width === 0) return;
    let over = false;
    let task: { cancel: () => void; promise: Promise<unknown> } | null = null;
    doc.getPage(number).then((page) => {
      if (over) return;
      const base = page.getViewport({ scale: 1 });
      setAspect(base.height / base.width);
      const viewport = page.getViewport({ scale: drawScale(width, window.devicePixelRatio, base.width, base.height) });
      // Drawn aside and put in its place once done, as pdf.js's own viewer does: until then the
      // page keeps its last drawing, stretched to its new size, instead of going blank for as
      // long as the drawing takes.
      const aside = document.createElement("canvas");
      aside.width = Math.round(viewport.width);
      aside.height = Math.round(viewport.height);
      task = page.render({ canvasContext: aside.getContext("2d")!, viewport });
      task.promise.then(
        () => {
          page.cleanup();
          if (over) return letGo(aside);
          aside.setAttribute("data-drawn", "true");
          const before = canvas.current;
          if (before) {
            before.replaceWith(aside);
            letGo(before);
          } else holder.current!.prepend(aside);
          canvas.current = aside;
        },
        () => letGo(aside), // cancelled by a newer drawing
      );
    });
    return () => {
      over = true;
      task?.cancel();
    };
  }, [doc, number, near, width]);

  // What lies over the page (handwriting) holds canvases too, so it comes and goes with it.
  useEffect(() => {
    if (!near || !overlay) return;
    return overlay(holder.current!, number);
  }, [near, overlay, number]);

  return (
    <div className="pdf-page" data-testid="page" ref={holder} style={{ aspectRatio: `1 / ${aspect}` }} aria-label={strings.papers.page(number)} />
  );
}

/** Every page of a PDF, one under the other, drawn as it comes near the screen. */
export default function PdfPages({ url, zoom, onZoom, overlay, onError }: { url: string; zoom: number; onZoom: (zoom: number) => void; overlay?: Overlay; onError?: () => void }) {
  const [doc, setDoc] = useState<Doc | null>(null);
  const rests = useRests();
  const failed = useRef(onError);
  failed.current = onError;
  const scroller = useRef<HTMLDivElement>(null);
  const sheet = useRef<HTMLDivElement>(null);
  const now = useRef({ zoom, onZoom });
  now.current = { zoom, onZoom };
  /** Where to scroll once the sheet has the size a pinch gave it. */
  const focus = useRef<Focus | null>(null);

  useEffect(
    () =>
      pinch(scroller.current!, sheet.current!, () => now.current.zoom, (next, at) => {
        focus.current = at;
        now.current.onZoom(next);
      }, LEAST, MOST),
    [],
  );
  useLayoutEffect(() => {
    if (focus.current) keepInPlace(scroller.current!, sheet.current!, focus.current);
    focus.current = null;
  }, [zoom]);

  useEffect(() => {
    let over = false;
    const task = pdfjs.getDocument({ url, isEvalSupported: false });
    task.promise.then(
      (opened) => !over && setDoc(opened),
      () => !over && failed.current?.(),
    );
    return () => {
      over = true;
      setDoc(null);
      void task.destroy();
    };
  }, [url]);

  return (
    <div className="pdf-pages" ref={scroller}>
      <div className="pdf-sheet" ref={sheet} style={{ width: `${zoom * 100}%` }}>
        {doc && Array.from({ length: doc.numPages }, (_, n) => <PdfPage key={n + 1} doc={doc} number={n + 1} rests={rests} overlay={overlay} />)}
      </div>
    </div>
  );
}

export function ZoomButtons({ zoom, onZoom }: { zoom: number; onZoom: (zoom: number) => void }) {
  const t = strings.papers;
  return (
    <span className="pdf-zoom">
      <button className="btn icon" aria-label={t.smaller} disabled={zoom <= LEAST} onClick={() => onZoom([...ZOOMS].reverse().find((step) => step < zoom - 0.01) ?? LEAST)}>
        −
      </button>
      <span className="num">{Math.round(zoom * 100)}%</span>
      <button className="btn icon" aria-label={t.larger} disabled={zoom >= MOST} onClick={() => onZoom(ZOOMS.find((step) => step > zoom + 0.01) ?? MOST)}>
        +
      </button>
    </span>
  );
}
