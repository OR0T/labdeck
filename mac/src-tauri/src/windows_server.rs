//! Windows connection screen only. Normal tunnels never run a setup command.
use crate::windows_ssh;
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

const SCRIPT: &str = include_str!("windows-server.sh");
const RECHECK: &str = "서버 상태가 바뀌었습니다. ‘서버 확인’을 다시 눌러 주세요.";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Operation {
    Check,
    Install,
    Start,
}

impl Operation {
    fn command(self, port: u16, uid: u32) -> String {
        let verb = match self {
            Self::Check => "check",
            Self::Install => "install",
            Self::Start => "start",
        };
        format!("sh -s -- {verb} {port} {uid}")
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Status {
    Running {
        port: u16,
    },
    Available {
        action: Operation,
        account: String,
        #[serde(skip)]
        uid: u32,
    },
}

// One outstanding offer across both setup windows. Recheck everything remotely
// before writing. A Start action can never turn into an Install after a race.
struct Offer {
    created: Instant,
    label: String,
    host: String,
    port: u16,
    action: Operation,
    uid: u32,
}

impl Offer {
    fn matches(&self, label: &str, host: &str, port: u16, action: Operation) -> bool {
        self.created.elapsed() < Duration::from_secs(300)
            && self.label == label
            && self.host == host
            && self.port == port
            && self.action == action
    }
}

static OFFER: Mutex<Option<Offer>> = Mutex::const_new(None);

fn parse(output: &str, code: Option<i32>) -> Result<Status, String> {
    if code == Some(255) {
        return Err("SSH 접속 실패. 서버 키, SSH 키 인증과 네트워크를 확인하세요.".into());
    }
    // Never send banners, private outside URLs, logs or SSH errors to the webview.
    let last = output.trim_end().lines().next_back().unwrap_or_default();
    let reply = last
        .strip_prefix("LABDECK ")
        .filter(|_| code == Some(0))
        .unwrap_or_default();
    let parts: Vec<_> = reply.split_whitespace().collect();
    match parts.as_slice() {
        ["running", raw] => {
            if let Ok(port @ 1..) = raw.parse::<u16>() {
                return Ok(Status::Running { port });
            }
        }
        [verb @ ("install" | "start"), raw, name] => {
            if let Ok(uid @ 1..) = raw.parse::<u32>() {
                if name.len() <= 128
                    && name
                        .chars()
                        .all(|c| c.is_alphanumeric() || "_-.$@\\".contains(c))
                {
                    return Ok(Status::Available {
                        action: if *verb == "install" {
                            Operation::Install
                        } else {
                            Operation::Start
                        },
                        account: name.to_string(),
                        uid,
                    });
                }
            }
        }
        _ => {}
    }
    Err(match reply {
        "ACTIVE" => "내 계정에서 이미 실행 중인 프로세스가 있습니다. 이전에 사용한 서버 포트를 입력하고 다시 확인하세요.",
        "BUSY" => "이 서버 포트는 사용 중입니다. 다른 프로그램을 중지하지 않고 사용할 수 있는 서버 포트를 입력하세요.",
        "PORT" => "서버의 포트 사용 여부를 확인하지 못했습니다. 서버 관리자에게 문의하세요.",
        "OS" => "앱에서 새로 설치할 수 있는 서버는 Linux x86-64입니다. 다른 환경은 도움말의 직접 설치 안내를 확인하세요.",
        "ROOT" => "일반 사용자 계정으로 접속해야 앱에서 서버를 설치하거나 시작할 수 있습니다.",
        "TMUX" => "서버에 tmux 3.2 이상이 필요합니다. 설치 여부와 SSH 계정의 PATH를 확인하세요.",
        "TOOLS" => "서버에서 setsid와 nohup을 사용할 수 있어야 합니다.",
        "DOWNLOAD_TOOLS" => "서버에서 curl과 sha256sum을 사용할 수 있어야 설치할 수 있습니다.",
        "FETCH" => "서버가 GitHub에서 공식 실행 파일을 받지 못했습니다. 서버의 인터넷 연결을 확인하세요.",
        "HASH" => "공식 파일과 체크섬이 다릅니다. 내려받은 파일을 실행하지 않았습니다.",
        "WRITE" => "서버의 ~/.local/bin에 설치할 수 없습니다. 기존 파일과 쓰기 권한을 확인하세요.",
        "EXEC" => "서버가 실행 파일을 시작할 수 없습니다. 홈 폴더의 실행 권한을 확인하세요.",
        "START" => "시작을 확인하지 못했습니다. 다시 확인하거나 서버의 ~/.local/state/labdeck/labdeck.log를 확인하세요.",
        "CHANGED" => RECHECK,
        "UNKNOWN" => "기존 labdeck의 상태를 확인할 수 없습니다. 서버에서 labdeck status를 확인하세요.",
        _ => "서버의 응답을 확인하지 못했습니다. SSH 명령 실행 권한과 서버 환경을 확인하세요.",
    }.into())
}

async fn run(host: &str, port: u16, op: Operation, uid: u32) -> Result<Status, String> {
    let mut cmd = windows_ssh::ssh();
    cmd.args([
        "-T",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "BatchMode=yes",
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "ConnectTimeout=8",
        "--",
        host,
        &op.command(port, uid),
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    let (mut child, _job) = windows_ssh::spawn(&mut cmd).map_err(|e| e.to_string())?;
    let mut input = child.stdin.take().ok_or("SSH 입력을 열 수 없습니다.")?;
    let mut output = child
        .stdout
        .take()
        .ok_or("SSH 응답을 읽을 수 없습니다.")?
        .take(16385);
    let seconds = match op {
        Operation::Check => 20,
        Operation::Start => 40,
        Operation::Install => 140,
    };
    tokio::time::timeout(Duration::from_secs(seconds), async {
        let mut bytes = Vec::new();
        let (sent, received) = tokio::join!(
            async move {
                let script = SCRIPT.replace("\r\n", "\n");
                input.write_all(script.as_bytes()).await?;
                input.shutdown().await
            },
            output.read_to_end(&mut bytes)
        );
        let n = received.map_err(|_| "SSH 응답을 읽을 수 없습니다.")?;
        if n > 16384 {
            return Err("서버의 응답이 너무 깁니다.".into());
        }
        let code = child
            .wait()
            .await
            .map_err(|_| "SSH가 중단되었습니다.")?
            .code();
        if code == Some(0) && sent.is_err() {
            return Err("서버에 요청을 보내지 못했습니다.".into());
        }
        parse(&String::from_utf8_lossy(&bytes), code)
    })
    .await
    .map_err(|_| "요청 시간이 지났습니다. ‘서버 확인’으로 실행 상태를 다시 확인하세요.")?
}

#[tauri::command]
pub async fn check_windows_server(
    window: tauri::WebviewWindow,
    host: String,
    remote_port: u16,
    operation: Option<Operation>,
) -> Result<Status, String> {
    let url = window.url().map_err(|_| "연결 화면을 다시 열어 주세요.")?;
    let label = window.label();
    if !matches!(label, "main" | "settings")
        || url.origin().ascii_serialization() != "http://tauri.localhost"
        || !matches!(url.path(), "/" | "/index.html")
    {
        return Err("연결 화면에서만 서버를 확인할 수 있습니다.".into());
    }
    windows_ssh::validate_target(&host, remote_port)?;
    let op = operation.unwrap_or(Operation::Check);
    let mut pending = OFFER
        .try_lock()
        .map_err(|_| "다른 창에서 서버를 확인하고 있습니다.")?;
    let last = pending.take();
    let uid = if op == Operation::Check {
        0
    } else {
        last.filter(|o| o.matches(label, &host, remote_port, op))
            .ok_or(RECHECK)?
            .uid
    };
    let result = run(&host, remote_port, op, uid).await?;
    if let Status::Available { action, uid, .. } = result {
        if op != Operation::Check {
            return Err(RECHECK.into());
        }
        *pending = Some(Offer {
            created: Instant::now(),
            label: label.to_owned(),
            host,
            port: remote_port,
            action,
            uid,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_accepts_only_framed_results_without_private_output() {
        assert_eq!(
            parse("Welcome\r\nLABDECK running 9021\r\n", Some(0)),
            Ok(Status::Running { port: 9021 })
        );
        for (verb, action) in [("install", Operation::Install), ("start", Operation::Start)] {
            let reply = parse(&format!("LABDECK {verb} 1001 reader"), Some(0)).unwrap();
            assert_eq!(
                reply,
                Status::Available {
                    action,
                    account: "reader".into(),
                    uid: 1001
                }
            );
            assert!(!serde_json::to_string(&reply).unwrap().contains("1001"));
        }
        for (raw, code) in [
            ("LABDECK running 9001", 255),
            ("LABDECK running 0", 0),
            ("LABDECK running 65536", 0),
            ("LABDECK install 0 root", 0),
            ("LABDECK install 2 --bad args", 0),
            ("LABDECK running 8770\noutside  private", 0),
            ("running on port 9001", 0),
            ("", 0),
        ] {
            assert!(!parse(&format!("private\n{raw}"), Some(code))
                .unwrap_err()
                .contains("private"));
        }
    }

    #[test]
    fn setup_is_bound_to_the_checked_target_and_operation() {
        let mut offer = Offer {
            label: "main".into(),
            host: "lab".into(),
            port: 9010,
            uid: 1001,
            action: Operation::Start,
            created: Instant::now(),
        };
        assert!(offer.matches("main", "lab", 9010, Operation::Start));
        assert!(!offer.matches("main", "lab", 9010, Operation::Install));
        assert!(!offer.matches("settings", "lab", 9010, Operation::Start));
        assert!(!offer.matches("main", "lab2", 9010, Operation::Start));
        assert!(!offer.matches("main", "lab", 9011, Operation::Start));
        offer.created -= Duration::from_secs(301);
        assert!(!offer.matches("main", "lab", 9010, Operation::Start));
        assert_eq!(
            Operation::Start.command(9010, 1001),
            "sh -s -- start 9010 1001"
        );
    }
}
