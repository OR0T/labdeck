import { useLayoutEffect, useRef, useState } from "react";
import { Mark } from "../shell/marks";
import { useWide } from "../shell/useWide";
import type { App } from "../shell/windows";
import { strings } from "../strings";
import { matching, topics } from "./topics";
import "./guide.css";

const t = strings.guide;
const tour = [
  {
    app: "machine", action: strings.nav.machine, title: "서버 사용량 확인하기",
    hint: "‘서버’를 눌러 CPU와 메모리 사용량을 확인하세요.",
    result: "이 예시에서는 서버 메모리의 절반 정도를 쓰고 있습니다. 실제 수치는 ‘서버 → 사용량’에서 확인하세요.",
  },
  {
    app: "terminal", action: strings.sessions.create, title: "터미널에 이름 붙이기",
    hint: "‘새 세션’을 눌러 작업 이름과 시작 폴더를 살펴보세요.",
    result: "앱을 닫아도 서버에 세션이 남습니다. 다음에 ‘study’를 열면 같은 터미널에서 이어서 작업할 수 있습니다.",
  },
  {
    app: "programs", action: strings.programs.newWorkspace, title: "프로그램 실행하기",
    hint: "‘새 작업 공간’을 눌러 터미널에서 프로그램을 여는 예시를 보세요.",
    result: "터미널에서 실행한 프로그램은 ‘툴 창’에 나타납니다. 필요할 때 ‘에이전트’에서 Codex나 Claude를 연결하세요.",
  },
] as const;

interface Props {
  start: "tour" | "index";
  desktop: boolean;
  onClose: () => void;
  onOpen: (app: App) => void;
}

export default function Guide({ start, desktop, onClose, onOpen }: Props) {
  const wide = useWide();
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const next = useRef<HTMLButtonElement>(null);
  const [step, setStep] = useState<number | null>(start === "tour" ? 0 : null);
  const [topic, setTopic] = useState<App | null>(null);
  const [query, setQuery] = useState("");
  const [done, setDone] = useState(false);
  const names = { ...strings.desktop.apps, terminal: desktop ? strings.desktop.apps.terminal : strings.nav.sessions };
  const nav = desktop
    ? "왼쪽 위 labdeck을 누르면 앱 목록(Dock)이 고정됩니다."
    : wide
    ? "왼쪽 메뉴가 접혀 있으면 왼쪽 위의 버튼을 누르세요."
    : "화면 아래 메뉴에서 다른 기능으로 이동할 수 있습니다.";

  // The native modal owns focus, even over a terminal, and returns it to the opener on close.
  useLayoutEffect(() => {
    const node = dialog.current!;
    node.showModal();
    return () => node.close();
  }, []);
  useLayoutEffect(() => {
    title.current?.focus({ preventScroll: true });
    dialog.current!.scrollTop = 0;
  }, [step, topic]);
  useLayoutEffect(() => {
    if (done) next.current?.focus();
  }, [done]);

  function showStep(next: number | null) {
    setDone(false);
    setStep(next);
  }
  const lesson = step === null ? null : tour[step];
  const found = !lesson && !topic ? matching(query, names) : [];
  return (
    <dialog className="guide" ref={dialog} aria-label={t.label}
      onCancel={(event) => { event.preventDefault(); onClose(); }}
      onKeyDown={(event) => event.stopPropagation()}>
      <header>
        {topic || lesson ? (
          <button onClick={() => { setTopic(null); showStep(null); }}>‹ {t.index}</button>
        ) : <h2 tabIndex={-1} ref={title}>{t.label}</h2>}
        <button onClick={onClose} aria-label="사용 안내 닫기">닫기</button>
      </header>
      {lesson && step !== null ? (
        <section>
          <div className="guide-progress">
            <span>{step + 1} / {tour.length} · {names[lesson.app]}</span>
            {tour.map(({ app }, i) => <i key={app} data-active={i <= step} />)}
          </div>
          <h2 tabIndex={-1} ref={title}>{lesson.title}</h2>
          <p className="guide-result" role="status">{done ? lesson.result : lesson.hint}</p>
          <div className="guide-demo">
            <small>연습용 예시 · 서버에서 실행되지 않습니다</small>
            <div className="guide-stage">
              {!done ? (
                <button className="guide-target" onClick={() => setDone(true)}>
                  <Mark app={lesson.app} />{lesson.action}
                </button>
              ) : lesson.app === "machine" ? (
                <div className="guide-stats">
                  <span>CPU</span><meter min="0" max="100" value="28" aria-label="CPU" />28%
                  <span>메모리</span><meter min="0" max="100" value="54" aria-label="메모리" />54%
                </div>
              ) : lesson.app === "terminal" ? (
                <div className="guide-example"><span>이름</span><code>study</code><span>시작 폴더</span><code>/home/me</code></div>
              ) : (
                <div className="guide-example"><span>터미널</span><code>klayout &amp;</code><span>툴 창</span><strong>KLayout</strong></div>
              )}
            </div>
          </div>
          <footer>
            <button className="btn plain" onClick={() => step === 0 ? showStep(null) : showStep(step - 1)}>
              {step === 0 ? t.skip : "이전"}
            </button>
            <button ref={next} className="btn primary" disabled={!done} onClick={() => showStep(step + 1 < tour.length ? step + 1 : null)}>
              {step + 1 === tour.length ? "기능 선택하기" : "다음"}
            </button>
          </footer>
        </section>
      ) : topic ? (
        <section>
          <div className="guide-name"><Mark app={topic} />{names[topic]}</div>
          <h2 tabIndex={-1} ref={title}>{topics[topic].title}</h2>
          {topic === "programs" && <p>Codex만 쓰려면 ‘{names.terminal}’에서 <code>codex</code>를 실행하세요.</p>}
          <ol>
            {topics[topic].steps.map((step) => (
              <li key={step}><span>{step.split("`").map((part, i) => i % 2 ? <code key={i}>{part}</code> : part)}</span></li>
            ))}
          </ol>
          <p className="guide-note">{topics[topic].note}</p>
          <button className="btn primary wide" onClick={() => onOpen(topic)}>{names[topic]} 열기</button>
        </section>
      ) : (
        <section className="guide-index">
          <input type="search" aria-label="도움말 검색" placeholder="세션, 파일 올리기, Codex…" value={query} onChange={(event) => setQuery(event.target.value)} />
          {!query && <button className="guide-tour" onClick={() => showStep(0)}>{t.tour} <span aria-hidden="true">›</span></button>}
          <div className="guide-list">
            {found.map((app) => (
              <button key={app} onClick={() => setTopic(app)}>
                <Mark app={app} /><span><strong>{names[app]}</strong>{topics[app].title}</span><span aria-hidden="true">›</span>
              </button>
            ))}
          </div>
          {found.length === 0 && (
            <div role="status">
              <p>일치하는 안내가 없습니다. 기능 이름이나 짧은 단어로 검색하세요.</p>
              <button className="btn" onClick={() => setQuery("")}>전체 보기</button>
            </div>
          )}
          <p>{nav}</p>
        </section>
      )}
    </dialog>
  );
}
