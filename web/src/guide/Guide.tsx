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
    app: "machine", action: strings.nav.machine, title: "서버가 얼마나 바쁠까요?",
    hint: "아래 예시에서 ‘서버’를 눌러 보세요.",
    result: "CPU와 메모리는 접속한 서버가 쓰는 자원이에요. 실제 수치는 ‘서버’의 사용량에서 확인하세요.",
  },
  {
    app: "terminal", action: strings.sessions.create, title: "다음에 이어 할 작업을 만들어요",
    hint: "세션은 이름이 있는 터미널이에요. ‘새 세션’을 눌러 예시를 확인하세요.",
    result: "이름을 정하고 ‘만들기’를 눌러요. 시작 폴더를 비우면 서버의 홈 폴더에서 시작해요. 앱을 닫아도 같은 세션에서 이어 할 수 있어요.",
  },
  {
    app: "programs", action: strings.programs.newWorkspace, title: "프로그램부터 열어 보세요",
    hint: "‘새 작업 공간’을 누르면 어디서 프로그램을 시작할지 알 수 있어요.",
    result: "작업 공간의 터미널에서 프로그램을 실행하세요. AI가 필요할 때만 에이전트 탭에서 Codex나 Claude를 골라 연결해요.",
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
    ? "왼쪽 위 labdeck을 눌러 앱 목록(Dock)을 고정할 수 있어요. 창 메뉴에서 열린 창을 찾아보세요."
    : wide
    ? "왼쪽 메뉴로 이동하세요. 메뉴가 접혀 있다면 화면 왼쪽 위의 버튼을 누르세요."
    : "아래 메뉴로 이동하세요. 작업 중 메뉴가 안 보이면 키보드를 접고 목록으로 돌아가세요.";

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
  const found = matching(query, names);
  return (
    <dialog className="guide" ref={dialog} aria-label={t.label}
      onCancel={(event) => { event.preventDefault(); onClose(); }}
      onKeyDown={(event) => event.stopPropagation()}>
      <header>
        {topic || lesson ? (
          <button onClick={() => { setTopic(null); showStep(null); }}>‹ {t.index}</button>
        ) : <strong>{t.label}</strong>}
        <button onClick={onClose} aria-label="사용 안내 닫기">닫기</button>
      </header>
      {lesson && step !== null ? (
        <section>
          <div className="guide-progress">
            <span>{step + 1} / {tour.length} · {names[lesson.app]}</span>
            {tour.map(({ app }, i) => <i key={app} data-active={i <= step} />)}
          </div>
          <h2 tabIndex={-1} ref={title}>{lesson.title}</h2>
          {!done && <p>{lesson.hint}</p>}
          <div className="guide-demo">
            <small>연습 화면 · 서버에 영향을 주지 않아요</small>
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
          <p className="guide-result" role="status">{done && lesson.result}</p>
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
          <ol>{topics[topic].steps.map((s) => <li key={s}>{s}</li>)}</ol>
          <p className="guide-note">{topics[topic].note}</p>
          <button className="btn primary wide" onClick={() => onOpen(topic)}>{names[topic]} 열기</button>
        </section>
      ) : (
        <section>
          <h2 tabIndex={-1} ref={title}>무엇을 해 볼까요?</h2>
          <p>{nav}</p>
          <button className="guide-tour" onClick={() => showStep(0)}>{t.tour} <span aria-hidden="true">›</span></button>
          <input type="search" aria-label="도움말 검색" placeholder="세션, 파일 올리기, Codex…" value={query} onChange={(event) => setQuery(event.target.value)} />
          <div className="guide-list">
            {found.map((app) => (
              <button key={app} onClick={() => setTopic(app)}>
                <Mark app={app} /><span><strong>{names[app]}</strong>{topics[app].title}</span><span aria-hidden="true">›</span>
              </button>
            ))}
          </div>
          {found.length === 0 && (
            <div role="status">
              <p>일치하는 안내가 없어요. 기능 이름이나 짧은 단어로 찾아보세요.</p>
              <button className="btn" onClick={() => setQuery("")}>전체 보기</button>
            </div>
          )}
        </section>
      )}
    </dialog>
  );
}
