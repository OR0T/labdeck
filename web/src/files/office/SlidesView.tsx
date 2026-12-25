// A presentation: the slides in a list, one large, its notes under it.

import { useCallback, useEffect, useRef, useState } from "react";
import { strings } from "../../strings";
import { Icon } from "../icons";
import SlideDrawing from "./SlideDrawing";
import type { Slide, SlidesModel } from "./types";

const t = strings.office;
const THUMB = 132;

/** The width and height of an element, as they change. */
function useSize() {
  const [size, setSize] = useState({ w: 0, h: 0 });
  const observer = useRef<ResizeObserver | null>(null);
  const ref = useCallback((el: HTMLElement | null) => {
    observer.current?.disconnect();
    if (!el || typeof ResizeObserver === "undefined") return;
    observer.current = new ResizeObserver(([entry]) => setSize({ w: entry.contentRect.width, h: entry.contentRect.height }));
    observer.current.observe(el);
  }, []);
  return [size, ref] as const;
}

/** A slide of the list, drawn only once it has come near the screen. */
function Thumb({ slide, width, height }: { slide: Slide; width: number; height: number }) {
  const [near, setNear] = useState(typeof IntersectionObserver === "undefined");
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (near || !ref.current) return;
    const seen = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && setNear(true), { rootMargin: "300px" });
    seen.observe(ref.current);
    return () => seen.disconnect();
  }, [near]);
  const scale = THUMB / width;
  return (
    <span ref={ref} className="slides-thumb" style={{ width: THUMB, height: height * scale }} aria-hidden="true" inert>
      {near && (
        <span style={{ transform: `scale(${scale})`, width, height }}>
          <SlideDrawing slide={slide} width={width} height={height} />
        </span>
      )}
    </span>
  );
}

export default function SlidesView({ model }: { model: SlidesModel }) {
  const { slides, width, height } = model;
  const [at, setAt] = useState(0);
  const [size, stage] = useSize();
  const list = useRef<HTMLOListElement>(null);
  const go = useCallback((next: number) => setAt(Math.max(0, Math.min(slides.length - 1, next))), [slides.length]);

  useEffect(() => {
    list.current?.querySelector('[aria-current="true"]')?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [at]);

  if (!slides.length) return <p className="empty-note">{t.noSlides}</p>;
  const slide = slides[Math.min(at, slides.length - 1)];
  const scale = size.w ? Math.min(size.w / width, size.h / height) : 0;

  return (
    <div
      className="slides"
      onKeyDown={(e) => {
        const step = e.key === "ArrowRight" || e.key === "ArrowDown" || e.key === "PageDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" || e.key === "PageUp" ? -1 : 0;
        const to = e.key === "Home" ? 0 : e.key === "End" ? slides.length - 1 : step ? at + step : null;
        if (to === null) return;
        e.preventDefault();
        go(to);
      }}
    >
      <ol ref={list} className="slides-list" aria-label={t.slides}>
        {slides.map((s, i) => (
          <li key={i}>
            <button type="button" aria-label={s.hidden ? `${t.slide(i + 1)} (${t.hiddenSlide})` : t.slide(i + 1)} aria-current={i === at} className={s.hidden ? "hidden" : undefined} onClick={() => go(i)}>
              <span className="num">{i + 1}</span>
              <Thumb slide={s} width={width} height={height} />
            </button>
          </li>
        ))}
      </ol>
      <div className="slides-main">
        <div ref={stage} className="slides-stage" tabIndex={0} role="group" aria-label={t.slide(at + 1)} style={{ aspectRatio: `${width} / ${height}` }}>
          <div style={{ width: width * scale, height: height * scale }}>
            <div style={{ width, height, transform: `scale(${scale})`, transformOrigin: "0 0" }}>
              <SlideDrawing key={at} slide={slide} width={width} height={height} />
            </div>
          </div>
        </div>
        <div className="slides-bar">
          <button type="button" className="btn icon" aria-label={t.previous} disabled={at === 0} onClick={() => go(at - 1)}>
            <Icon.chevronLeft />
          </button>
          <span className="num" aria-live="polite">
            {at + 1} / {slides.length}
          </span>
          <button type="button" className="btn icon" aria-label={t.next} disabled={at === slides.length - 1} onClick={() => go(at + 1)}>
            <Icon.chevronRight />
          </button>
          {slide.hidden && <span className="slides-hidden">{t.hiddenSlide}</span>}
        </div>
        {slide.notes && (
          <section className="slides-notes" aria-label={t.notes}>
            <h2>{t.notes}</h2>
            <p>{slide.notes}</p>
          </section>
        )}
      </div>
    </div>
  );
}
