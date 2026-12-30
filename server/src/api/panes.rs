use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::files::safety::normalize_lexical;
use crate::api::tmux::tmux_error;
use crate::app::AppState;
use crate::auth::Authed;
use crate::claude::menu::{At, Menu};
use crate::claude::{self, transcript, Info};
use crate::error::{ApiError, Body};
use crate::tmux::ids::PaneId;
use crate::tmux::ops;

const MAX_MESSAGE_CHARS: usize = 100_000;
/// The most names looked up at once: a line of a terminal holds fewer.
const MAX_NAMES: usize = 64;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/panes/{pane}/conversation", get(conversation))
        .route("/api/panes/{pane}/conversation/image", get(image))
        .route("/api/panes/{pane}/message", post(message))
        .route("/api/panes/{pane}/keys", post(keys))
        .route("/api/panes/{pane}/menu", get(menu).post(answer))
        .route("/api/panes/{pane}/mode", get(mode))
        .route("/api/panes/{pane}/commands", get(commands))
        .route("/api/panes/{pane}/files", post(files))
}

#[derive(Deserialize)]
struct PageQuery {
    session_id: Option<String>,
    before: Option<u64>,
    limit: Option<usize>,
}

async fn conversation(
    State(state): State<AppState>,
    Authed(device): Authed,
    Path(pane): Path<PaneId>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    let Some(info) = claude::inspect(&state, &pane).await else {
        return Ok(Json(json!({"available": false, "state": null, "items": [], "before": null})));
    };
    if query.session_id.as_deref().is_some_and(|id| id != info.located.session_id) {
        return Err(moved());
    }
    if info.located.transcript.as_os_str().is_empty() {
        return Ok(Json(json!({"available": true, "state": info.state.as_str(), "items": [], "before": null})));
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let path = info.located.transcript.clone();
    let page = tokio::task::spawn_blocking(move || transcript::read_tail(&path, query.before, limit))
        .await
        .map_err(|_| ApiError::internal("대화 기록을 읽지 못했습니다."))?
        .map_err(|error| {
            tracing::warn!(%error, "cannot read a transcript");
            ApiError::internal("대화 기록을 읽지 못했습니다.")
        })?;
    if query.before.is_none() {
        state.claude.has_read(device.id, &pane, info.located.transcript, page.end);
    }
    Ok(Json(json!({"available": true, "state": info.state.as_str(), "items": page.items, "before": page.before})))
}

#[derive(Deserialize)]
struct ImageQuery {
    session_id: Option<String>,
    at: u64,
    block: usize,
    part: Option<usize>,
}

/// One picture of the conversation, from the place an item named.
async fn image(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>, Query(query): Query<ImageQuery>) -> Result<Response, ApiError> {
    let gone = || ApiError::not_found("그림을 찾을 수 없습니다.");
    let info = claude::inspect(&state, &pane).await.ok_or_else(gone)?;
    if query.session_id.as_deref().is_some_and(|id| id != info.located.session_id) {
        return Err(gone());
    }
    let path = info.located.transcript.clone();
    let (kind, bytes) = tokio::task::spawn_blocking(move || transcript::image(&path, query.at, query.block, query.part))
        .await
        .ok()
        .flatten()
        .ok_or_else(gone)?;
    Ok(([(header::CONTENT_TYPE, kind), (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()), (header::CACHE_CONTROL, "private, max-age=3600".into())], bytes).into_response())
}

/// The session in the pane, or the reason nothing may be sent to it.
async fn agent(state: &AppState, pane: &PaneId) -> Result<Info, ApiError> {
    let (info, tty) = claude::inspect_with_tty(state, pane)
        .await
        .ok_or_else(|| ApiError::conflict("agent_gone", "이 터미널의 AI 연결이 끝났습니다. 터미널로 확인해 주세요."))?;
    // A Claude session file can outlive focus. The shell may already have the
    // keyboard even though the conversation is still available to read.
    if info.kind() == "claude" {
        #[cfg(target_os = "linux")]
        let start = info.located.pid.and_then(|pid| crate::tmux::control::foreground_start(&state.config.proc_dir, pid, &tty));
        #[cfg(not(target_os = "linux"))]
        let start: Option<u64> = None;
        if start.is_none() || start != info.located.proc_start {
            return Err(ApiError::conflict("needs_terminal", "터미널에서 Claude Code가 입력을 받을 수 있는지 확인하세요."));
        }
    }
    Ok(info)
}

/// Old pages only knew Claude. They cannot address a new provider implicitly.
#[derive(Deserialize)]
struct Target {
    kind: Option<String>,
    session_id: Option<String>,
    // A restarted Codex can resume the very same thread in the same pane.
    process_id: Option<String>,
}

impl Target {
    fn check(&self, info: &Info) -> Result<(), ApiError> {
        if info.kind() == "codex" && self.kind.as_deref() == Some("codex") && self.process_id.is_none() {
            return Err(ApiError::conflict("agent_gone", "Codex 실행 정보를 다시 받아야 합니다. 새로고침 후 대화를 확인하세요."));
        }
        if self.kind.as_deref().unwrap_or("claude") != info.kind()
            || self.session_id.as_ref().is_some_and(|id| *id != info.located.session_id)
            || self.process_id != info.located.process_id
            || (info.kind() == "codex" && self.session_id.is_none())
        {
            return Err(ApiError::conflict("agent_gone", "대화가 바뀌었습니다. 새 대화를 확인한 뒤 다시 보내세요."));
        }
        Ok(())
    }
}

/// Read the cursor and the pane in one tmux command queue. Copy mode, a
/// missing cursor, or a screen we cannot account for stays in the terminal.
async fn codex_input(state: &AppState, pane: &PaneId, pasted: Option<(&Info, &str)>) -> Result<bool, ApiError> {
    // A fresh Codex TUI can still be drawing its welcome screen 150 ms after
    // the paste. Only a known empty prompt warrants another look, never a second paste.
    for delay in [0, 60, 100, 180, 300, 450] {
        if delay > 0 { tokio::time::sleep(Duration::from_millis(delay)).await; }
        // Looking up the process and reading its transcript can take time. Keep
        // the final check of the visible input after that work, on every retry.
        if let Some((original, _)) = pasted {
            let current = agent(state, pane).await?;
            if !same_agent(original, &current) || current.state.needs_terminal() {
                return Ok(false);
            }
        }
        let snapshot = state.tmux.run(&[
            "display-message", "-p", "-t", pane.as_str(), "#{cursor_x} #{cursor_y} #{pane_in_mode}",
            ";", "capture-pane", "-pe", "-t", pane.as_str(),
        ]).await.map_err(tmux_error)?;
        let Some((cursor, screen)) = snapshot.split_once('\n') else { return Ok(false) };
        let Some(position) = cursor.strip_suffix(" 0") else { return Ok(false) };
        let Some((_, text)) = pasted else { return Ok(claude::codex::empty_input(screen, position)) };
        if !claude::codex::empty_input(screen, position) {
            return Ok(claude::codex::pasted_input(screen, position, text));
        }
    }
    Ok(false)
}

/// Whether the Claude pane's screen shows something that waits for a choice.
async fn asks(state: &AppState, pane: &PaneId) -> Result<bool, ApiError> {
    let screen = state.tmux.run(&["capture-pane", "-p", "-t", pane.as_str()]).await.map_err(tmux_error)?;
    let screen = claude::menu::under_box(&screen);
    Ok(claude::status::has_menu(&screen) || claude::menu::has_dialog(&screen))
}

/// Refuses when the agent is waiting for a choice. The transcript shows a permission
/// prompt only after it has been quiet for a while, so the screen is read every time.
async fn typeable(state: &AppState, pane: &PaneId, target: &Target) -> Result<Info, ApiError> {
    let info = agent(state, pane).await?;
    target.check(&info)?;
    if info.kind() == "codex" {
        if !codex_input(state, pane, None).await? {
            return Err(ApiError::conflict("needs_terminal", "터미널에 작성 중인 글이 있거나 입력창이 준비되지 않았습니다. 터미널을 확인하세요."));
        }
        return Ok(info);
    }
    if info.state.needs_terminal() || asks(state, pane).await? {
        return Err(ApiError::conflict("needs_terminal", "지금은 채팅을 보낼 수 없습니다. 터미널에서 선택지나 입력 상태를 확인하세요."));
    }
    Ok(info)
}

#[derive(Deserialize)]
struct Message {
    #[serde(flatten)]
    target: Target,
    text: String,
}

async fn message(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(pane): Path<PaneId>,
    Body(body): Body<Message>,
) -> Result<StatusCode, ApiError> {
    if body.text.trim().is_empty() {
        return Err(ApiError::bad_request("empty", "보낼 글이 없습니다."));
    }
    if body.text.chars().count() > MAX_MESSAGE_CHARS {
        return Err(ApiError::bad_request("too_long", "글이 너무 깁니다. 10만 자 아래로 줄여 주세요."));
    }
    // On a task of its own: a page that goes away must not leave the paste without its Enter.
    tokio::spawn(async move { submit(&state, &pane, &body).await })
        .await
        .map_err(|_| ApiError::internal("글을 보내지 못했습니다."))??;
    Ok(StatusCode::NO_CONTENT)
}

/// One message at a time, in the order they came, so that two never share an Enter.
async fn submit(state: &AppState, pane: &PaneId, body: &Message) -> Result<(), ApiError> {
    let _one = state.answering.take(pane.as_str()).await;
    // Checked again right here: what the app last saw may be seconds old, and text pasted
    // into a menu or a bare shell would be taken as an answer or a command.
    let input = state.answering.input_count(pane.as_str());
    let original = typeable(state, pane, &body.target).await?;
    let edited = || original.kind() == "codex" && state.answering.input_count(pane.as_str()) != input;
    if edited() {
        return Err(ApiError::conflict("needs_terminal", "터미널에서 입력 중입니다. 입력칸을 확인해 주세요."));
    }
    ops::paste(&state.tmux, pane, &body.text).await.map_err(tmux_error)?;
    // Claude Code takes a moment to absorb a paste; an Enter sent with it can be swallowed.
    tokio::time::sleep(Duration::from_millis(150)).await;
    // A prompt that came up meanwhile would take the Enter as a yes.
    // Claude Code may go on with another session here, after a /clear sent just before this.
    let ready = if original.kind() == "codex" {
        codex_input(state, pane, Some((&original, &body.text))).await?
    } else {
        let current = agent(state, pane).await?;
        same_process(&original, &current) && !current.state.needs_terminal() && !asks(state, pane).await?
    };
    if !ready || edited() {
        return Err(ApiError::conflict("needs_terminal", "보내는 사이에 화면이 바뀌어 중단했습니다. 글이 터미널의 입력칸에 남아 있을 수 있습니다."));
    }
    ops::send_key(&state.tmux, pane, "Enter").await.map_err(tmux_error)
}

#[derive(Deserialize)]
struct Key {
    #[serde(flatten)]
    target: Target,
    key: String,
}

async fn keys(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(pane): Path<PaneId>,
    Body(body): Body<Key>,
) -> Result<StatusCode, ApiError> {
    let key = match body.key.as_str() {
        "escape" => "Escape",
        "shift-tab" => "BTab",
        _ => return Err(ApiError::bad_request("bad_key", "보낼 수 없는 키입니다.")),
    };
    // Shift-Tab inside a permission menu picks "allow for the session".
    let _one = state.answering.take(pane.as_str()).await;
    if key == "Escape" {
        let info = agent(&state, &pane).await?;
        body.target.check(&info)?;
        // Stop is for a running turn. Dismissing a prompt requires the snapshot
        // checked by take_codex, even when a delayed Stop would send the same key.
        if info.kind() == "codex" && (info.state != claude::status::State::Working
            || screen_menu(&state, &pane, &info).await?.is_some()) {
            return Err(moved());
        }
    } else {
        let info = typeable(&state, &pane, &body.target).await?;
        if info.kind() == "codex" {
            return Err(ApiError::bad_request("bad_key", "Codex 모드는 터미널에서 변경하세요."));
        }
    }
    ops::send_key(&state.tmux, &pane, key).await.map_err(tmux_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn screen_menu(state: &AppState, pane: &PaneId, info: &Info) -> Result<Option<Menu>, ApiError> {
    let screen = state.tmux.run(&["capture-pane", "-p", "-t", pane.as_str()]).await.map_err(tmux_error)?;
    if info.kind() == "codex" {
        return Ok(claude::codex::menu(&screen));
    }
    let mut menu = claude::menu::parse(&screen);
    // Which of several questions is shown is said by colour alone.
    if let Some(menu) = menu.as_mut().filter(|menu| menu.ask.is_none() && menu.context.first().is_some_and(|head| claude::menu::asks(head))) {
        let styled = state.tmux.run(&["capture-pane", "-p", "-e", "-t", pane.as_str()]).await.map_err(tmux_error)?;
        claude::menu::place(menu, &styled);
    }
    Ok(menu)
}

/// The menu the current agent waits on in this pane, or null when there is none.
async fn menu(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>) -> Result<Json<Value>, ApiError> {
    let Some(info) = claude::inspect(&state, &pane).await else {
        return Ok(Json(json!({"menu": null})));
    };
    Ok(Json(json!({"menu": screen_menu(&state, &pane, &info).await?})))
}

#[derive(Deserialize)]
struct Answer {
    #[serde(flatten)]
    target: Target,
    /// The title and context of the menu the app showed, which the answer is for.
    title: String,
    context: Vec<String>,
    /// Codex echoes the complete ordered choices from GET, including any visible hints.
    choices: Option<Value>,
    number: Option<u32>,
    label: Option<String>,
    /// The answer to "Type something else".
    text: Option<String>,
    #[serde(default)]
    next: bool,
    /// Escape, which the menu says cancels it.
    #[serde(default)]
    close: bool,
    /// To another question of several.
    go: Option<Go>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Go {
    Back,
    Forward,
    /// Forward from a question that has no answer, which so stays without one.
    Skip,
}

/// Whether two looks show the same menu; a question's tab gets its mark once an answer is in.
fn same_menu(a: &Menu, b: &Menu) -> bool {
    let unmarked = |menu: &Menu| {
        let mut context = menu.context.clone();
        if let Some(head) = context.first_mut().filter(|head| claude::menu::asks(head)) {
            *head = head.replace(" ✔", "");
        }
        context
    };
    a.title == b.title && unmarked(a) == unmarked(b)
}

/// The most characters of a typed answer.
const MAX_ANSWER_CHARS: usize = 10_000;
/// The most arrow keys sent to bring the pointer somewhere: a typed answer has a stop on each line.
const MAX_STEPS: usize = 60;

fn moved() -> ApiError {
    ApiError::conflict("needs_terminal", "화면의 선택지가 바뀌었습니다. 터미널에서 확인해 주세요.")
}

fn same_process(original: &Info, current: &Info) -> bool {
    original.located.pid == current.located.pid && original.located.proc_start == current.located.proc_start
        && original.located.process_id == current.located.process_id
}

fn same_agent(original: &Info, current: &Info) -> bool {
    original.located.session_id == current.located.session_id && same_process(original, current)
}

/// Brings the pointer of the menu on screen to `to`, looking at the screen after each arrow key.
async fn point(state: &AppState, pane: &PaneId, info: &Info, mut shown: Menu, to: At) -> Result<Menu, ApiError> {
    for _ in 0..MAX_STEPS {
        if shown.at == to {
            return Ok(shown);
        }
        let key = if shown.at < to { "Down" } else { "Up" };
        ops::send_key(&state.tmux, pane, key).await.map_err(tmux_error)?;
        tokio::time::sleep(Duration::from_millis(100)).await;
        if !same_agent(info, &agent(state, pane).await?) {
            return Err(moved());
        }
        let now = screen_menu(state, pane, info).await?.ok_or_else(moved)?;
        if now.title != shown.title || now.context != shown.context {
            return Err(moved());
        }
        if info.kind() == "codex" {
            // A missed redraw or a concurrent key must not start a string of blind arrows.
            let At::Choice(from) = shown.at else { return Err(moved()) };
            let expected = if shown.at < to { from + 1 } else { from - 1 };
            if now.at != At::Choice(expected) || now.choices != shown.choices { return Err(moved()); }
        }
        shown = now;
    }
    Err(moved())
}

/// Whether the field for an own answer holds a text: of a question it is the last choice.
fn written(menu: &Menu) -> bool {
    let question = menu.ask.is_some_and(|ask| ask.at <= ask.of);
    let pointed = menu.field && menu.choices.iter().any(|c| menu.at == At::Choice(c.number) && !c.typed);
    pointed || (question && menu.choices.last().is_some_and(|c| !c.typed))
}

/// Refuses when any question of the menu holds an own answer, looking at each in turn: Escape
/// would put the text into Claude Code's message box, ahead of what is sent next.
async fn closable(state: &AppState, pane: &PaneId, info: &Info, mut shown: Menu) -> Result<(), ApiError> {
    let refuse = || ApiError::conflict("own_answer", "직접 쓴 답이 있어 여기서는 닫지 않습니다. 닫으면 그 글이 터미널의 입력칸에 남습니다.");
    let Some(ask) = shown.ask.filter(|ask| ask.of > 1) else {
        return if written(&shown) { Err(refuse()) } else { Ok(()) };
    };
    // This one, then back to the first, then on to the last.
    let mut steps = (1..ask.at).map(|_| "Left").chain((1..ask.of).map(|_| "Right"));
    let mut at = ask.at;
    loop {
        if written(&shown) {
            return Err(refuse());
        }
        let Some(key) = steps.next() else { return Ok(()) };
        at = if key == "Left" { at - 1 } else { at + 1 };
        if !shown.switch {
            shown = point(state, pane, info, shown, At::Choice(1)).await?;
        }
        if !shown.switch {
            return Err(moved());
        }
        ops::send_key(&state.tmux, pane, key).await.map_err(tmux_error)?;
        tokio::time::sleep(Duration::from_millis(100)).await;
        if !same_agent(info, &agent(state, pane).await?) {
            return Err(moved());
        }
        shown = screen_menu(state, pane, info).await?.filter(|menu| menu.ask.is_some_and(|ask| ask.at == at)).ok_or_else(moved)?;
    }
}

/// Takes a choice of the menu on screen: its number, sent only while the menu is still the one
/// the app showed and that number carries the same label, so a tap made on an older screen never
/// lands on another choice or allows another command; for "Type something else", with the text; or, with `next`, the line under the
/// choices of a check-box question; with `close`, Escape; with `go`, an arrow to another question.
/// Gives the menu after it.
async fn answer(
    State(state): State<AppState>,
    Authed(_): Authed,
    Path(pane): Path<PaneId>,
    Body(body): Body<Answer>,
) -> Result<Json<Value>, ApiError> {
    agent(&state, &pane).await?;
    if body.text.as_ref().is_some_and(|text| text.chars().count() > MAX_ANSWER_CHARS) {
        return Err(ApiError::bad_request("too_long", "답이 너무 깁니다. 1만 자 아래로 줄여 주세요."));
    }
    // On a task of its own: a page that goes away must not leave the answer half given.
    tokio::spawn(async move { take(&state, &pane, &body).await })
        .await
        .map_err(|_| ApiError::internal("답을 보내지 못했습니다."))?
}

async fn take(state: &AppState, pane: &PaneId, body: &Answer) -> Result<Json<Value>, ApiError> {
    let _one = state.answering.take(pane.as_str()).await;
    let info = agent(state, pane).await?;
    body.target.check(&info)?;
    let shown = screen_menu(state, pane, &info).await?.filter(|menu| menu.title == body.title && menu.context == body.context).ok_or_else(moved)?;
    if info.kind() == "codex" {
        return take_codex(state, pane, &info, body, shown).await;
    }
    let key = if body.close {
        closable(state, pane, &info, shown).await?;
        "Escape".to_string()
    } else if let Some(go) = body.go {
        let ask = shown.ask.filter(|ask| ask.of > 1).ok_or_else(moved)?;
        let there = match go {
            Go::Back => ask.at > 1,
            Go::Forward => ask.at <= ask.of,
            Go::Skip => ask.at <= ask.of && !ask.answered && !shown.choices.iter().any(|c| c.chosen || c.checked == Some(true)),
        };
        if !there {
            return Err(moved());
        }
        // In the field and under the choices the arrows mean something else.
        let mut shown = shown;
        if !shown.switch {
            shown = point(state, pane, &info, shown, At::Choice(1)).await?;
        }
        if !shown.switch {
            return Err(moved());
        }
        if matches!(go, Go::Back) { "Left" } else { "Right" }.to_string()
    } else if body.next {
        if !shown.next {
            return Err(moved());
        }
        point(state, pane, &info, shown, At::Under).await?;
        "Enter".to_string()
    } else {
        let (Some(number), Some(label)) = (body.number, body.label.as_deref()) else {
            return Err(ApiError::bad_request("bad_choice", "고를 번호와 이름이 없습니다."));
        };
        let same = |menu: &Menu| menu.choices.iter().find(|c| c.number == number && c.label == label).map(|c| c.typed);
        let typed = same(&shown).ok_or_else(moved)?;
        match body.text.as_deref().map(str::trim) {
            Some(text) if typed && !text.is_empty() => {
                let open = point(state, pane, &info, shown, At::Choice(number)).await?;
                if !open.field || same(&open) != Some(true) {
                    return Err(moved());
                }
                ops::paste(&state.tmux, pane, text).await.map_err(tmux_error)?;
                tokio::time::sleep(Duration::from_millis(150)).await;
                let now = screen_menu(state, pane, &info).await?;
                if !now.is_some_and(|now| now.field && now.at == open.at && same_menu(&now, &open)) {
                    return Err(moved());
                }
                "Enter".to_string()
            }
            None if !typed && number <= 9 => {
                // A digit is typed into an open field, and does nothing on the line under the choices.
                if shown.field || shown.at == At::Under {
                    point(state, pane, &info, shown, At::Choice(1)).await?;
                }
                number.to_string()
            }
            _ => return Err(ApiError::conflict("needs_terminal", "이 선택지는 터미널에서 답해 주세요.")),
        }
    };
    if !same_agent(&info, &agent(state, pane).await?) {
        return Err(moved());
    }
    ops::send_key(&state.tmux, pane, &key).await.map_err(tmux_error)?;
    // Claude Code redraws a moment after the key.
    tokio::time::sleep(Duration::from_millis(300)).await;
    Ok(Json(json!({"menu": screen_menu(state, pane, &info).await?})))
}

/// Codex numbers need not be hotkeys. Move to an explicit choice and check
/// the entire prompt and the target again immediately before pressing Enter.
async fn take_codex(state: &AppState, pane: &PaneId, info: &Info, body: &Answer, shown: Menu) -> Result<Json<Value>, ApiError> {
    if body.choices.as_ref() != Some(&json!(shown.choices)) || body.go.is_some() || body.next || body.text.is_some() {
        return Err(moved());
    }
    let key = if body.close {
        if body.number.is_some() || body.label.is_some() { return Err(moved()); }
        "Escape"
    } else {
        let number = body.number.ok_or_else(moved)?;
        let choice = shown.choices.iter().find(|c| c.number == number).ok_or_else(moved)?;
        if body.label.as_ref() != Some(&choice.label) { return Err(moved()); }
        let at = At::Choice(number);
        point(state, pane, info, shown.clone(), at).await?;
        "Enter"
    };
    let latest = agent(state, pane).await?;
    body.target.check(&latest)?;
    if !same_agent(info, &latest) { return Err(moved()); }
    let current = screen_menu(state, pane, &latest).await?.ok_or_else(moved)?;
    if current.title != shown.title || current.context != shown.context || current.choices != shown.choices
        || (!body.close && Some(current.at) != body.number.map(At::Choice)) {
        return Err(moved());
    }
    ops::send_key(&state.tmux, pane, key).await.map_err(tmux_error)?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    Ok(Json(json!({"menu": screen_menu(state, pane, &latest).await?})))
}

/// The mode Claude Code shows under its input box; none where no Claude Code runs.
async fn mode(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>) -> Json<Value> {
    if claude::inspect(&state, &pane).await.is_none() {
        return Json(json!({"mode": null}));
    }
    let screen = state.tmux.run(&["capture-pane", "-p", "-t", pane.as_str()]).await.unwrap_or_default();
    Json(json!({"mode": claude::status::mode(&screen)}))
}

/// The folder the program in the pane is in.
async fn folder(state: &AppState, pane: &PaneId) -> Option<PathBuf> {
    let out = state.tmux.run(&["display-message", "-p", "-t", pane.as_str(), "#{pane_current_path}"]).await.ok()?;
    Some(PathBuf::from(out.trim_end_matches('\n'))).filter(|path| path.is_absolute())
}

#[derive(Deserialize)]
struct Names {
    names: Vec<String>,
}

/// Which of the names on the pane's screen are files, as a program in it would find them: whole
/// paths, those from `~`, and those from the pane's folder. The others are left out.
async fn files(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>, Body(asked): Body<Names>) -> Json<Value> {
    let folder = folder(&state, &pane).await;
    let home = state.config.home.clone();
    let found = tokio::task::spawn_blocking(move || {
        let mut found = Vec::new();
        for name in asked.names.into_iter().take(MAX_NAMES) {
            let path = match name.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None if name.starts_with('/') => PathBuf::from(&name),
                None => match &folder {
                    Some(folder) => folder.join(&name),
                    None => continue,
                },
            };
            let path = normalize_lexical(&path);
            // One the page cannot name back is one it cannot open.
            let (Ok(meta), Some(shown)) = (std::fs::metadata(&path), path.to_str()) else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |at| at.as_millis() as u64);
            found.push(json!({"name": name, "path": shown, "size": meta.len(), "modified": modified}));
        }
        found
    });
    Json(json!(found.await.unwrap_or_default()))
}

/// What can follow a slash in a message to the session in this pane.
async fn commands(State(state): State<AppState>, Authed(_): Authed, Path(pane): Path<PaneId>) -> Json<Value> {
    if claude::inspect(&state, &pane).await.is_some_and(|info| info.kind() == "codex") {
        return Json(json!(claude::codex::commands()));
    }
    let folder = folder(&state, &pane).await;
    let claude_dir = state.config.claude_dir.clone();
    let found = tokio::task::spawn_blocking(move || claude::commands::find(&claude_dir, folder.as_deref())).await.unwrap_or_default();
    Json(json!(found))
}
