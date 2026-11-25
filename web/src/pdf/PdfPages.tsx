import { useEffect, useRef, useState } from "react";
import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.mjs?url";
import { drawScale } from "../ink/model";
import { strings } from "../strings";
import "./pdf.css";

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

type Doc = Awaited<ReturnType<typeof pdfjs.getDocument>["promise"]>;
/** Puts something over a page that is near the screen; the answer takes it away again. */
export type Overlay = (host: HTMLElement, page: number) => () => void;

/** A4 until the page itself says. */
const USUAL_ASPECT = 1.414;
export const ZOOMS = [1, 1.5, 2, 3];

function PdfPage({ doc, number, overlay }: { doc: Doc; number: number; overlay?: Overlay }) {
  const holder = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [near, setNear] = useState(false);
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
  // canvas memory than a phone or tablet allows.
  useEffect(() => {
    if (!near) {
      const target = canvas.current!;
      target.width = 0;
      target.height = 0;
      target.removeAttribute("data-drawn");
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
      const target = canvas.current!;
      target.width = Math.round(viewport.width);
      target.height = Math.round(viewport.height);
      task = page.render({ canvasContext: target.getContext("2d")!, viewport });
      task.promise.then(
        () => {
          if (!over) target.setAttribute("data-drawn", "true");
          page.cleanup();
        },
        () => undefined, // cancelled by a newer drawing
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
    <div className="pdf-page" data-testid="page" ref={holder} style={{ aspectRatio: `1 / ${aspect}` }} aria-label={strings.papers.page(number)}>
      <canvas ref={canvas} />
    </div>
  );
}

/** Every page of a PDF, one under the other, drawn as it comes near the screen. */
export default function PdfPages({ url, zoom, overlay, onError }: { url: string; zoom: number; overlay?: Overlay; onError?: () => void }) {
  const [doc, setDoc] = useState<Doc | null>(null);
  const failed = useRef(onError);
  failed.current = onError;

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
    <div className="pdf-pages">
      <div className="pdf-sheet" style={{ width: `${ZOOMS[zoom] * 100}%` }}>
        {doc && Array.from({ length: doc.numPages }, (_, n) => <PdfPage key={n + 1} doc={doc} number={n + 1} overlay={overlay} />)}
      </div>
    </div>
  );
}

export function ZoomButtons({ zoom, onZoom }: { zoom: number; onZoom: (zoom: number) => void }) {
  const t = strings.papers;
  return (
    <span className="pdf-zoom">
      <button className="btn icon" aria-label={t.smaller} disabled={zoom === 0} onClick={() => onZoom(zoom - 1)}>
        −
      </button>
      <span className="num">{Math.round(ZOOMS[zoom] * 100)}%</span>
      <button className="btn icon" aria-label={t.larger} disabled={zoom === ZOOMS.length - 1} onClick={() => onZoom(zoom + 1)}>
        +
      </button>
    </span>
  );
}
