import type { App } from "../shell/windows";

interface Topic {
  title: string;
  steps: string[];
  note: string;
  keywords: string;
}

// The examples and the longer, searchable copy live in the on-demand guide chunk.
export const topics: Record<App, Topic> = {
  terminal: {
    title: "터미널에서 작업 이어가기",
    steps: [
      "목록에서 세션을 고르세요. 처음이라면 ‘새 세션’을 누르세요.",
      "이름과 시작 폴더를 정하고 ‘만들기’를 누르세요. 폴더를 비우면 서버의 홈 폴더에서 시작합니다.",
      "현재 폴더는 `pwd`로 확인하세요. 서버에 Codex가 설치돼 있다면 `codex`를 입력하고 Enter를 누르세요.",
    ],
    note: "앱을 닫아도 서버에 tmux 세션이 남습니다. ‘세션 삭제’는 실행 중인 작업도 끝냅니다.",
    keywords: "명령 셸 쉘 콘솔 tmux terminal 리눅스 한글 SSH 코덱스",
  },
  programs: {
    title: "프로그램을 열고 AI 연결하기",
    steps: [
      "‘새 작업 공간’의 터미널에서 프로그램을 실행하세요. KLayout이 설치돼 있다면 `klayout &`를 입력하세요.",
      "‘툴 창’에서 화면을 확인하세요. 그래픽 화면에는 서버의 xpra가 필요합니다.",
      "‘에이전트’에서 서버에 설치된 Codex나 Claude를 선택하세요. 처음에는 로그인이 필요할 수 있습니다.",
    ],
    note: "AI는 이 공간의 화면과 터미널을 조작할 수 있습니다. ‘작업 공간 닫기’ 전에 작업을 저장하세요.",
    keywords: "프로그램 창 EDA GUI MCP X11 KLayout codex 코덱스 클로드 Claude Code agy AI 선택 교체",
  },
  files: {
    title: "서버 파일 열고 올리기",
    steps: [
      "서버에서 원하는 폴더로 이동하세요.",
      "파일을 터치로 한 번, 마우스로 두 번 눌러 여세요.",
      "이 기기의 파일을 서버에 복사하려면 대상 폴더에서 ‘올리기’를 누르세요. 같은 이름이 있으면 덮어쓸지 확인하세요.",
    ],
    note: "편집 후 저장하면 서버의 원본이 바뀝니다. PDF 필기는 ‘논문’에서 할 수 있습니다.",
    keywords: "파일 올리기 업로드 다운로드 전송 저장 끌어놓기 편집 미리보기 CSV GDS",
  },
  machine: {
    title: "서버 상태와 내 작업 확인하기",
    steps: [
      "‘사용량’에서 CPU와 메모리, GPU 사용률을 확인하세요.",
      "‘내 작업’에서 실행 중인 작업을 찾으세요. 다른 기기에서 시작한 작업도 표시됩니다.",
      "‘AI 사용량’에서 도구별 사용 한도를 확인하세요.",
    ],
    note: "접속한 Linux 서버의 수치입니다. 서버 환경에 따라 일부 항목은 표시되지 않습니다.",
    keywords: "모니터링 RAM 디스크 저장 공간 라이선스 프로세스 리소스 연산",
  },
  agents: {
    title: "AI 진행 상황 보고 답하기",
    steps: [
      "서버 터미널이나 프로그램 작업 공간에서 AI를 실행하세요.",
      "‘답 필요’ 목록에서 세션과 마지막 요청을 확인하세요.",
      "‘답하러 가기’로 대화를 여세요. 채팅에서 선택할 수 없는 항목은 해당 터미널에서 답하세요.",
    ],
    note: "승인 전에 폴더와 명령을 확인하세요. ‘tmux 밖’의 작업은 여기서 열 수 없습니다.",
    keywords: "Claude Code Codex 클로드 코덱스 채팅 대화 승인 권한 질문 하위 에이전트",
  },
  reviews: {
    title: "HTML과 LaTeX 검토하기",
    steps: [
      "‘페이지’에서 서버에 열린 HTML, TeX 또는 Datadeck 프로젝트를 찾으세요.",
      "이름을 눌러 검토하세요. 목록이 비어 있으면 해당 도구에서 프로젝트를 먼저 여세요.",
    ],
    note: "‘페이지 열기’를 누르면 서버에서 검토 도구가 시작될 수 있습니다.",
    keywords: "MCP 웹 문서 리뷰 html-mcp tex-mcp datadeck",
  },
  papers: {
    title: "논문에 필기하고 번역하기",
    steps: [
      "서버의 논문 폴더에 PDF를 두세요. 기본 위치는 ~/papers입니다.",
      "목록에서 PDF를 열고 필기하세요. 필기는 PDF 옆에 별도 파일로 저장됩니다.",
      "번역과 요약은 Sunlight에서 합니다. 전송 전에 자료 공개 범위와 AI 사용량을 확인하세요.",
    ],
    note: "‘논문 열기’를 누르면 서버 설정에 따라 Sunlight가 설치되거나 실행될 수 있습니다.",
    keywords: "선라이트 sunlight 번역 요약 주석 PDF",
  },
  settings: {
    title: "화면과 로그인 관리하기",
    steps: [
      "‘화면’에서 테마와 배경을 고르세요. 넓은 화면에서는 ‘데스크톱’으로 여러 창을 열 수 있습니다.",
      "‘터미널’에서 이 기기의 글자 크기를 조절하세요.",
      "‘로그인한 기기’에서 목록을 확인하세요. 공용 기기에서는 사용 후 로그아웃하세요.",
    ],
    note: "SSH 접속과 labdeck 로그인은 별개입니다. 비밀번호와 인증 코드는 공유하지 마세요.",
    keywords: "도움말 설정 코드 로그인 로그아웃 암호 인증 보안 테마 Dock 단축키",
  },
};

const apps = Object.keys(topics) as App[];
const index = apps.map((app) => {
  const { title, keywords, steps, note } = topics[app];
  return { app, text: [title, keywords, ...steps, note].join(" ").toLowerCase().replace(/\s+/g, "") };
});

export function matching(query: string, names: Record<App, string>): App[] {
  const words = query.trim().normalize("NFC").toLowerCase().split(/\s+/);
  return index.filter(({ app, text }) => words.every((word) => names[app].includes(word) || text.includes(word))).map(({ app }) => app);
}
