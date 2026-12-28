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
      "세션은 서버에 남는 터미널 작업 단위예요. 목록에서 기존 세션을 선택하거나 ‘새 세션’을 누르세요.",
      "이름을 정하세요. ‘시작 폴더’를 비우면 서버의 홈 폴더에서 시작해요. 다른 폴더를 쓰려면 서버의 전체 경로를 입력하세요.",
      "‘만들기’를 누르고 터미널에서 pwd를 입력한 뒤 Enter를 누르면 현재 폴더가 표시돼요.",
    ],
    note: "앱을 닫아도 서버의 tmux 세션은 유지돼요. ‘세션 삭제’는 실행 중인 작업도 끝내요.",
    keywords: "명령 셸 쉘 콘솔 tmux terminal 리눅스 한글 SSH",
  },
  programs: {
    title: "프로그램을 열고 AI 연결하기",
    steps: [
      "‘새 작업 공간’을 열어요. 서버에 설치된 그래픽 프로그램을 보려면 xpra가 필요해요.",
      "작업 공간의 터미널에 실행 명령을 입력하세요. 예를 들어 KLayout이 설치돼 있다면 klayout & 를 실행하고 ‘툴 창’을 확인하세요.",
      "도움이 필요할 때만 ‘에이전트’ 탭이나 ‘AI 연결’에서 서버에 설치된 Codex 또는 Claude를 선택하세요. 처음엔 해당 도구에 로그인이 필요할 수 있어요.",
    ],
    note: "연결한 AI는 이 공간의 화면과 터미널을 조작할 수 있어요. 작업을 저장하기 전에 ‘작업 공간 닫기’를 누르지 마세요.",
    keywords: "프로그램 창 EDA GUI MCP X11 codex 코덱스 클로드 Claude Code AI 선택 교체",
  },
  files: {
    title: "서버 파일 열고 올리기",
    steps: [
      "현재 폴더의 경로를 확인하고 원하는 폴더로 이동하세요. 여기 보이는 파일은 서버에 있어요.",
      "터치로는 한 번, 마우스로는 두 번 눌러 파일을 여세요. 표, 이미지, PDF 등은 바로 볼 수 있어요.",
      "기기에서 서버로 옮기려면 대상 폴더에서 ‘올리기’를 눌러 파일을 고르세요. 같은 이름이 있으면 덮어쓸지 확인하세요.",
    ],
    note: "서버 파일을 편집하고 저장하면 원본이 바뀌어요. PDF에 필기하려면 ‘논문’을 사용하세요.",
    keywords: "파일 올리기 업로드 다운로드 전송 저장 끌어놓기 편집 미리보기 CSV GDS",
  },
  machine: {
    title: "서버 상태와 내 작업 확인하기",
    steps: [
      "‘사용량’에서 CPU와 메모리를 확인하세요. GPU가 있는 서버에서는 GPU 사용률과 메모리도 볼 수 있어요.",
      "‘내 작업’에서 실행 중인 작업을 찾으세요. 다른 기기에서 시작한 작업도 서버에서 확인할 수 있어요.",
      "‘AI 사용량’에는 서버에서 확인할 수 있는 도구의 남은 시간과 사용 한도가 표시돼요.",
    ],
    note: "여기서 보는 수치는 접속한 Linux 서버 기준이에요. 서버 설정에 따라 보이는 항목이 달라져요.",
    keywords: "모니터링 RAM 디스크 저장 공간 라이선스 프로세스 리소스 연산",
  },
  agents: {
    title: "AI 진행 상황 보고 답하기",
    steps: [
      "먼저 서버 터미널이나 프로그램 작업 공간에서 지원하는 AI를 실행하세요.",
      "에이전트 목록에서 세션 이름과 마지막 요청을 확인하세요. ‘답 필요’는 사용자의 응답을 기다린다는 뜻이에요.",
      "‘답하러 가기’로 대화를 열고 내용을 검토하세요. 채팅에서 처리할 수 없는 질문은 해당 터미널에서 직접 답하세요.",
    ],
    note: "승인하기 전에 대상 폴더와 명령을 확인하세요. ‘tmux 밖’에 표시된 작업은 여기서 열 수 없어요.",
    keywords: "Claude Code Codex 클로드 코덱스 채팅 대화 승인 권한 질문 하위 에이전트",
  },
  reviews: {
    title: "HTML과 LaTeX 검토하기",
    steps: [
      "‘페이지’에서 서버에 열린 HTML, TeX 또는 Datadeck 프로젝트를 찾으세요.",
      "프로젝트 이름을 눌러 검토 화면을 열어요. 목록이 비어 있으면 해당 도구에서 프로젝트를 열었는지 확인하세요.",
    ],
    note: "실제 페이지 화면을 열면 서버 설정에 따라 검토 도구가 시작될 수 있어요.",
    keywords: "MCP 웹 문서 리뷰 html-mcp tex-mcp datadeck",
  },
  papers: {
    title: "논문에 필기하고 번역하기",
    steps: [
      "서버의 논문 폴더에 PDF를 두세요. 기본 위치는 ~/papers예요.",
      "목록에서 PDF를 열고 필기해 보세요. 필기는 PDF 옆에 별도 파일로 저장돼요.",
      "번역·요약은 Sunlight에서 사용할 수 있어요. 논문을 보내기 전에 자료 공개 범위와 AI 사용량을 확인하세요.",
    ],
    note: "실제 논문 화면을 열면 서버 설정에 따라 Sunlight가 설치되거나 시작될 수 있어요.",
    keywords: "선라이트 sunlight 번역 요약 주석 PDF",
  },
  settings: {
    title: "화면과 로그인 관리하기",
    steps: [
      "‘화면’에서 테마와 배경을 바꾸세요. 넓은 화면에서는 창을 여러 개 쓰는 ‘데스크톱’과 하나씩 보는 ‘기본’을 고를 수 있어요.",
      "‘터미널’에서 글자 크기를 조절하세요. 이 기기의 설정으로 저장돼요.",
      "‘로그인한 기기’에서 기기 목록을 확인하세요. 공용 기기에서는 사용 후 로그아웃하세요.",
    ],
    note: "SSH로 서버에 접속하는 것과 labdeck 로그인은 별개예요. 비밀번호와 인증 코드는 다른 사람과 공유하지 마세요.",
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
