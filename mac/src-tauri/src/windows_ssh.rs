//! The Windows part of the tunnel. Never adopt another process's SSH session.
use std::io;
use std::mem::{offset_of, size_of};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::null;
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

pub(super) fn ssh() -> Command {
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
