//! The Windows part of the tunnel. Never adopt another process's SSH session.
use std::io;
use std::mem::{offset_of, size_of};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::process::Stdio;
use std::ptr::null;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
        MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    },
    Networking::WinSock::{AF_INET, AF_INET6, WSAEADDRNOTAVAIL, WSAEAFNOSUPPORT},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        Threading::CREATE_NO_WINDOW,
    },
};

pub fn ipv6_port_free(port: u16) -> bool {
    ipv6_listener(port).is_ok()
}

fn ipv6_listener(port: u16) -> io::Result<Option<TcpListener>> {
    match TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
        Ok(listener) => Ok(Some(listener)),
        Err(e) if matches!(e.raw_os_error(), Some(WSAEAFNOSUPPORT | WSAEADDRNOTAVAIL)) => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn validate_target(host: &str, port: u16) -> Result<(), String> {
    // Never accept a pasted SSH command, URL, password or an option as a host.
    let mut parts = host.split('@');
    let valid = |s: &str| {
        !s.is_empty()
            && !s.starts_with('-')
            && s.chars().all(|c| c.is_alphanumeric() || "._-+".contains(c))
    };
    let first = parts.next().unwrap_or_default();
    let hostname = parts.next().unwrap_or(first);
    if parts.next().is_some()
        || (host.contains('@') && !valid(first))
        || !(valid(hostname) || hostname.parse::<Ipv6Addr>().is_ok())
    {
        return Err(
            "SSH 별칭 또는 user@host만 입력하세요. SSH 포트는 .ssh/config에 설정하세요.".into(),
        );
    }
    if port == 0 {
        return Err("서버 포트는 1부터 65535까지의 정수로 입력하세요.".into());
    }
    Ok(())
}

fn ssh() -> Command {
    // A file next to the app or in the working directory must not shadow OpenSSH.
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let mut cmd = Command::new(root.join(r"System32\OpenSSH\ssh.exe"));
    cmd.creation_flags(CREATE_NO_WINDOW).args([
        "-o",
        "RemoteCommand=none",
        "-o",
        "PermitLocalCommand=no",
        "-o",
        "ControlMaster=no",
        "-o",
        "ControlPath=none",
    ]);
    cmd
}

pub fn command(local: u16, remote: u16, behind_proxy: bool) -> Command {
    let mut cmd = ssh();
    // The proxy only uses IPv4 upstream. The page itself uses localhost.
    let bind = if behind_proxy {
        "127.0.0.1"
    } else {
        "localhost"
    };
    cmd.args(["-N", "-L"])
        .arg(format!("{bind}:{local}:127.0.0.1:{remote}"))
        .args(["-o", "ExitOnForwardFailure=yes", "-o", "GatewayPorts=no"]);
    cmd
}

pub fn requires_action(detail: &str) -> bool {
    [
        "Host key verification failed",
        "REMOTE HOST IDENTIFICATION HAS CHANGED",
        "Permission denied",
        "Bad configuration option",
        "Bad owner or permissions",
        "Could not request local forwarding",
        "cannot listen to port",
        "Bad local forwarding",
    ]
    .iter()
    .any(|cause| detail.contains(cause))
}

pub fn explain_error(detail: String) -> String {
    if detail.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        "기존 서버 키와 다릅니다. 접속을 중단했습니다. 서버 관리자에게 키 변경 여부를 확인하세요."
            .into()
    } else if detail.contains("Host key verification failed") {
        format!("터미널에서 먼저 SSH 접속 후 서버의 호스트 키를 확인해 주세요.\n{detail}")
    } else if detail.contains("Permission denied") {
        format!(
            "비밀번호 입력 없이 접속할 수 있도록 SSH 키 또는 ssh-agent를 확인해 주세요.\n{detail}"
        )
    } else if detail.contains("cannot listen to port")
        || detail.contains("Could not request local forwarding")
    {
        format!("SSH 설정의 LocalForward 또는 다른 앱에서 같은 포트를 사용하는지 확인해 주세요.\n{detail}")
    } else if detail.contains("Could not resolve hostname") {
        "SSH 별칭이나 주소를 찾지 못했습니다. .ssh/config와 네트워크를 확인하세요.".into()
    } else if detail.contains("timed out") || detail.contains("Connection refused") {
        "SSH 서버에 닿지 않습니다. 네트워크와 .ssh/config의 SSH 포트를 확인하세요.".into()
    } else {
        detail
    }
}

// An explicit, optional check. Never run a remote command during normal
// connection or auto-reconnect. No host text is interpolated into shell code.
fn status_command(port: u16) -> String {
    // A server started with --port need not use the setting in config.toml.
    // The only substituted value is a Rust u16, never user-provided shell text.
    format!(
        r#"sh -c 'if command -v labdeck >/dev/null 2>&1; then bin=labdeck; elif [ -x "$HOME/.local/bin/labdeck" ]; then bin="$HOME/.local/bin/labdeck"; else exit 127; fi; "$bin" status --port {port} || "$bin" status'"#
    )
}

fn status_port(output: &str, code: Option<i32>) -> Result<u16, String> {
    // status can include a private outside URL on the second line. Never
    // forward raw stdout, banners, or stderr to a webview.
    for line in output.lines() {
        if let Some(raw) = line.strip_prefix("running on port ") {
            if let Some(port) = raw
                .split_whitespace()
                .next()
                .and_then(|p| p.parse::<u16>().ok())
            {
                if code == Some(0) && port > 0 {
                    return Ok(port);
                }
            }
        }
        if line.starts_with("not running on port ") && code == Some(1) {
            return Err("SSH 접속 성공. 서버 설정에 지정된 포트에서 내 계정의 labdeck을 찾지 못했습니다. 서버에서 labdeck status와 실행 포트를 확인하세요.".into());
        }
    }
    Err(match code {
        Some(127) => "SSH 접속 성공. 이 계정에서 labdeck 명령을 찾지 못했습니다. 도움말에서 서버 설치 방법을 확인하세요.",
        Some(255) => "SSH 접속 실패. PowerShell에서 같은 별칭으로 접속해 키와 네트워크를 확인하세요.",
        _ => "실행 상태를 확인하지 못했습니다. 서버 터미널에서 labdeck status를 실행해 보세요.",
    }.into())
}

#[tauri::command]
pub async fn check_windows_server(
    window: tauri::WebviewWindow,
    host: String,
    remote_port: u16,
) -> Result<u16, String> {
    let url = window.url().map_err(|_| "연결 화면을 다시 열어 주세요.")?;
    if !matches!(window.label(), "main" | "settings")
        || url.origin().ascii_serialization() != "http://tauri.localhost"
    {
        return Err("연결 화면에서만 서버를 확인할 수 있습니다.".into());
    }
    validate_target(&host, remote_port)?;
    let mut cmd = ssh();
    cmd.args([
        "-T",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=8",
        "--",
        &host,
        &status_command(remote_port),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    let (mut child, _job) = spawn(&mut cmd).map_err(|e| e.to_string())?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or("SSH 응답을 읽을 수 없습니다.")?
        .take(16385);
    tokio::time::timeout(Duration::from_secs(13), async {
        let mut bytes = Vec::new();
        let n = stdout
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| "SSH 응답을 읽을 수 없습니다.")?;
        if n > 16384 {
            return Err("서버의 응답이 너무 깁니다.".into());
        }
        let code = child
            .wait()
            .await
            .map_err(|_| "SSH가 중단되었습니다.")?
            .code();
        status_port(&String::from_utf8_lossy(&bytes), code)
    })
    .await
    .map_err(|_| "서버 확인 시간이 지났습니다. 네트워크 상태를 확인하세요.")?
}

/// The supervisor can outlive the event loop. The last job handle closing, even on
/// process exit during an update, terminates our SSH and any attached jump process.
pub fn spawn(cmd: &mut Command) -> io::Result<(Child, OwnedHandle)> {
    // SAFETY: no name, default security and a handle not inherited by the child.
    let raw = unsafe { CreateJobObjectW(null(), null()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the new, non-null job belongs exclusively to this handle.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the job is live and the structure and length match the information class.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let child = cmd.kill_on_drop(true).spawn().map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            io::Error::new(
                e.kind(),
                "Windows 선택적 기능에서 OpenSSH 클라이언트를 설치해 주세요.",
            )
        } else {
            e
        }
    })?;
    let handle = child
        .raw_handle()
        .ok_or_else(|| io::Error::other("SSH exited"))?;
    // SAFETY: the job and this newly spawned child both outlive this call.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), handle) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((child, job))
}

// A port can be taken between the preliminary bind and SSH startup. In particular
// proxy.rs may be listening on 127.0.0.1 while an unrelated process owns ::1.
// Check the owners before allowing the webview to navigate to that port.
pub fn owns_forward(child: Option<u32>, ssh: u16, local: u16) -> bool {
    let Some(child) = child else { return false };
    let front = if ssh == local {
        child
    } else {
        std::process::id()
    };
    let Some(v4) = listeners(AF_INET) else {
        return false;
    };
    // SAFETY: GetExtendedTcpTable with AF_INET returns this DWORD-aligned table.
    let rows = unsafe {
        table_rows::<MIB_TCPROW_OWNER_PID>(&v4, offset_of!(MIB_TCPTABLE_OWNER_PID, table))
    };
    let Some(rows) = rows else { return false };
    let v4 = rows.iter().map(|row| {
        (
            IpAddr::V4(Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes())),
            row.dwLocalPort,
            row.dwOwningPid,
        )
    });
    if !owned(v4.clone(), ssh, child) || (ssh != local && !owned(v4, local, front)) {
        return false;
    }
    // Never leave ::1 unclaimed where localhost can resolve to it later.
    match ipv6_listener(local) {
        Ok(None) => return true, // No IPv6 loopback on this machine.
        Ok(Some(_)) => return false,
        Err(_) => {}
    }
    let Some(v6) = listeners(AF_INET6) else {
        return false;
    };
    // SAFETY: the same table class with AF_INET6 uses IPv6 rows.
    let rows = unsafe {
        table_rows::<MIB_TCP6ROW_OWNER_PID>(&v6, offset_of!(MIB_TCP6TABLE_OWNER_PID, table))
    };
    let Some(rows) = rows else { return false };
    let v6 = rows.iter().map(|row| {
        (
            IpAddr::V6(Ipv6Addr::from(row.ucLocalAddr)),
            row.dwLocalPort,
            row.dwOwningPid,
        )
    });
    owned(v6, local, front)
}

fn owned(rows: impl Iterator<Item = (IpAddr, u32, u32)>, port: u16, owner: u32) -> bool {
    let mut found = false;
    for (addr, raw_port, pid) in rows {
        if u16::from_be(raw_port as u16) != port {
            continue;
        }
        if addr.is_unspecified() {
            return false;
        }
        if addr == Ipv4Addr::LOCALHOST || addr == Ipv6Addr::LOCALHOST {
            if pid != owner {
                return false;
            }
            found = true;
        }
    }
    found
}

fn listeners(family: u16) -> Option<Vec<u32>> {
    let mut buffer = vec![0u32; 1024];
    for _ in 0..3 {
        let mut bytes = (buffer.len() * size_of::<u32>()) as u32;
        // SAFETY: the writable, DWORD-aligned buffer is exactly bytes long.
        let result = unsafe {
            GetExtendedTcpTable(
                buffer.as_mut_ptr().cast(),
                &mut bytes,
                0,
                family.into(),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        match result {
            ERROR_SUCCESS => return Some(buffer),
            ERROR_INSUFFICIENT_BUFFER => buffer.resize((bytes as usize).div_ceil(4), 0),
            _ => return None,
        }
    }
    None
}

/// The table is a count followed by a variable number of rows. T must be the
/// corresponding native TCP row type and offset the start of its table field.
unsafe fn table_rows<T>(buffer: &[u32], offset: usize) -> Option<&[T]> {
    let count = *buffer.first()? as usize;
    if count > std::mem::size_of_val(buffer).checked_sub(offset)? / size_of::<T>() {
        return None;
    }
    // SAFETY: bounds checked above. The caller provides the native layout.
    Some(unsafe { std::slice::from_raw_parts(buffer.as_ptr().byte_add(offset).cast(), count) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_to_loopback_and_stops_on_bind_errors() {
        for (proxy, bind) in [(false, "localhost"), (true, "127.0.0.1")] {
            let cmd = command(12345, 8770, proxy);
            let path = std::path::Path::new(cmd.as_std().get_program());
            assert!(path.is_absolute() && path.ends_with(r"System32\OpenSSH\ssh.exe"));
            let args: Vec<_> = cmd
                .as_std()
                .get_args()
                .map(|s| s.to_str().unwrap())
                .collect();
            let i = args.iter().position(|v| *v == "-L").unwrap();
            assert_eq!(args[i + 1], format!("{bind}:12345:127.0.0.1:8770"));
            assert!(args.contains(&"RemoteCommand=none"));
            assert!(!args.contains(&"ClearAllForwardings=yes"));
            assert!(args.contains(&"ExitOnForwardFailure=yes"));
        }
    }

    #[test]
    fn status_only_returns_a_confirmed_port() {
        assert!(status_command(9001).contains("status --port 9001"));
        assert!(status_command(9001).starts_with("sh -c '"));
        assert_eq!(status_command(9001).matches('\'').count(), 2);
        assert_eq!(
            status_port("not running on port 9001\nrunning on port 8770\n", Some(0)),
            Ok(8770)
        );
        assert_eq!(
            status_port(
                "Welcome\r\nrunning on port 9001 (pid 27)\noutside  private",
                Some(0)
            ),
            Ok(9001)
        );
        for (output, code) in [
            ("not running on port 9001", 1),
            ("running on port 9001", 255),
            ("running on port 65536", 0),
            ("running on port 0", 0),
            ("", 0),
            ("", 127),
        ] {
            let err = status_port(&format!("{output}\noutside  private"), Some(code)).unwrap_err();
            assert!(!err.contains("private"));
        }
    }

    #[test]
    fn only_accepts_ssh_destinations() {
        for bad in [
            "",
            "host:22",
            "-v",
            "ssh host",
            "user:secret@host",
            "a@b@c",
            "https://host",
            "a\nb",
            "-oProxyCommand=x",
        ] {
            assert!(validate_target(bad, 8770).is_err(), "{bad}");
        }
        for good in ["lab-alias", "u.name@host", "user@127.0.0.1", "user@::1"] {
            assert!(validate_target(good, 9001).is_ok());
        }
        assert!(validate_target("example", 0).is_err());
        assert!(requires_action("Permission denied (publickey)"));
        assert!(!requires_action("Connection timed out"));
    }

    #[test]
    fn explains_batch_mode_errors_and_preserves_diagnostics() {
        for (detail, hint) in [
            ("Host key verification failed.", "호스트 키"),
            ("Permission denied (publickey).", "ssh-agent"),
            ("cannot listen to port: 8770", "LocalForward"),
        ] {
            let message = explain_error(detail.to_owned());
            assert!(message.contains(hint));
            assert!(message.ends_with(detail));
        }
    }

    #[test]
    fn refuses_unknown_or_ambiguous_listener_owners() {
        let port = u32::from(8770u16.to_be());
        for addr in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ] {
            let ours = (addr, port, 31);
            let other = (addr, port, 42);
            let wildcard = (IpAddr::V4(Ipv4Addr::UNSPECIFIED), port, 31);
            assert!(owned([ours].into_iter(), 8770, 31));
            assert!(!owned([ours].into_iter(), 8771, 31));
            assert!(!owned([ours, other].into_iter(), 8770, 31));
            assert!(!owned([ours, wildcard].into_iter(), 8770, 31));
            assert!(!owned([].into_iter(), 8770, 31));
        }
    }

    #[test]
    fn verifies_owners_on_loopback_before_navigation() {
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = v4.local_addr().unwrap().port();
        let _v6 = ipv6_listener(port).unwrap();
        assert!(owns_forward(Some(std::process::id()), port, port));
        assert!(!owns_forward(Some(0), port, port));
        assert!(!owns_forward(None, port, port));
        let upstream = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let ssh = upstream.local_addr().unwrap().port();
        assert!(owns_forward(Some(std::process::id()), ssh, port));
        assert!(!owns_forward(Some(0), ssh, port));
        if _v6.is_some() {
            drop(_v6);
            assert!(!owns_forward(Some(std::process::id()), port, port));
        }
    }

    #[tokio::test]
    async fn closing_job_stops_only_the_app_child() {
        const FLAG: &str = "LABDECK_TEST_SSH_JOB_CHILD";
        if std::env::var_os(FLAG).is_some() {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            return;
        }
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.arg("closing_job_stops_only_the_app_child")
            .env(FLAG, "1");
        let (mut child, job) = spawn(&mut cmd).unwrap();
        assert!(child.try_wait().unwrap().is_none());
        drop(job);
        // Closing the job can supply exit code zero. Our child would otherwise
        // sleep for 15 seconds, so require termination well before then.
        tokio::time::timeout(std::time::Duration::from_secs(5), child.wait())
            .await
            .unwrap()
            .unwrap();
    }
}
