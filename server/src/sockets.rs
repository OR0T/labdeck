//! Who holds a listening TCP port on this machine, asked at the moment it matters.
//!
//! labdeck sends a tool's secret to the tool's port. Between the moment the tool was found
//! and the moment a request goes out, the tool may have ended and another account's program
//! may listen on the same port, so the owner is asked again right before each secret is sent.
//! The kernel answers through sock_diag for the listening sockets of one port, which costs
//! little however many connections the machine has; `/proc/net/tcp` lists every socket and
//! takes milliseconds on a busy host, so it is read only where sock_diag cannot be asked (a
//! made-up `/proc` in the tests, or a kernel that refuses).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listening {
    pub address: IpAddr,
    pub port: u16,
    pub uid: u32,
}

/// TCP_LISTEN, as `/proc/net/tcp` writes it and as a bit of sock_diag's states.
const LISTEN: u32 = 10;
const NETLINK_SOCK_DIAG: libc::c_int = 4;
const SOCK_DIAG_BY_FAMILY: u16 = 20;
const NLM_F_REQUEST: u16 = 1;
const NLM_F_DUMP: u16 = 0x300;
const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const HEADER: usize = 16;

/// An address as `/proc/net/tcp` or `tcp6` writes it: 32-bit words in the machine's order.
fn proc_address(hex: &str) -> Option<IpAddr> {
    let words: Option<Vec<[u8; 4]>> = (0..hex.len() / 8).map(|n| Some(u32::from_str_radix(hex.get(n * 8..n * 8 + 8)?, 16).ok()?.to_ne_bytes())).collect();
    let bytes: Vec<u8> = words?.concat();
    match (hex.len(), <[u8; 4]>::try_from(bytes.as_slice()), <[u8; 16]>::try_from(bytes.as_slice())) {
        (8, Ok(v4), _) => Some(IpAddr::V4(Ipv4Addr::from(v4))),
        (32, _, Ok(v6)) => Some(IpAddr::V6(Ipv6Addr::from(v6))),
        _ => None,
    }
}

/// The listening sockets in the text of `/proc/net/tcp` or `/proc/net/tcp6`.
pub fn parse(text: &str) -> Vec<Listening> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if u32::from_str_radix(f.get(3)?, 16).ok()? != LISTEN {
                return None;
            }
            let (address, port) = f.get(1)?.split_once(':')?;
            Some(Listening { address: proc_address(address)?, port: u16::from_str_radix(port, 16).ok()?, uid: f.get(7)?.parse().ok()? })
        })
        .collect()
}

/// The listening sockets of one family on `port`, from the kernel. None when it cannot be asked.
fn diag(family: u8, port: u16) -> Option<Vec<Listening>> {
    // SAFETY: socket takes no pointers; a valid descriptor is owned from here on.
    let fd = unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, NETLINK_SOCK_DIAG) };
    if fd < 0 {
        return None;
    }
    // SAFETY: fd was just made and nothing else holds it.
    let socket = unsafe { OwnedFd::from_raw_fd(fd) };
    let wait = libc::timeval { tv_sec: 1, tv_usec: 0 };
    // SAFETY: the option value points at a timeval of the size given.
    let set = unsafe { libc::setsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_RCVTIMEO, (&wait as *const libc::timeval).cast(), std::mem::size_of::<libc::timeval>() as libc::socklen_t) };
    if set != 0 {
        return None;
    }

    // nlmsghdr, then inet_diag_req_v2: family, protocol, ext, pad, states, then the socket id
    // whose source port the kernel matches listening sockets against.
    let mut request = Vec::with_capacity(HEADER + 56);
    request.extend_from_slice(&((HEADER + 56) as u32).to_ne_bytes());
    request.extend_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
    request.extend_from_slice(&(NLM_F_REQUEST | NLM_F_DUMP).to_ne_bytes());
    request.extend_from_slice(&1u32.to_ne_bytes());
    request.extend_from_slice(&0u32.to_ne_bytes());
    request.extend_from_slice(&[family, libc::IPPROTO_TCP as u8, 0, 0]);
    request.extend_from_slice(&(1u32 << LISTEN).to_ne_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    request.resize(HEADER + 56, 0);
    // SAFETY: an all-zero sockaddr_nl is valid; the kernel is port id 0.
    let mut kernel: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    kernel.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    // SAFETY: the buffer and the address are valid for the lengths given.
    let sent = unsafe {
        libc::sendto(socket.as_raw_fd(), request.as_ptr().cast(), request.len(), 0, (&kernel as *const libc::sockaddr_nl).cast(), std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t)
    };
    if sent != request.len() as isize {
        return None;
    }

    let mut found = Vec::new();
    let mut buffer = vec![0u8; 32 * 1024];
    loop {
        // SAFETY: the buffer is valid for its length.
        let got = unsafe { libc::recv(socket.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len(), 0) };
        let mut rest = buffer.get(..usize::try_from(got).ok()?)?;
        if rest.is_empty() {
            return None;
        }
        while rest.len() >= HEADER {
            let word = |at: usize| Some(u32::from_ne_bytes(rest.get(at..at + 4)?.try_into().ok()?));
            let length = word(0)? as usize;
            let kind = u16::from_ne_bytes(rest.get(4..6)?.try_into().ok()?);
            let message = rest.get(HEADER..length)?;
            match kind {
                NLMSG_DONE => return Some(found),
                NLMSG_ERROR => return None,
                SOCK_DIAG_BY_FAMILY => {
                    // inet_diag_msg: family, state, timer, retrans, then the socket id (source
                    // port, destination port, source address, ...), and the uid at 64.
                    let from = message.get(4..6)?;
                    let address = match message.first()? {
                        &f if f == libc::AF_INET as u8 => IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(message.get(8..12)?).ok()?)),
                        _ => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(message.get(8..24)?).ok()?)),
                    };
                    let uid = u32::from_ne_bytes(message.get(64..68)?.try_into().ok()?);
                    found.push(Listening { address, port: u16::from_be_bytes(from.try_into().ok()?), uid });
                }
                _ => {}
            }
            rest = rest.get(length.next_multiple_of(4).min(rest.len())..)?;
        }
    }
}

/// The listening sockets on `port`, IPv4 then IPv6, from the kernel. None when it cannot be asked.
pub fn kernel(port: u16) -> Option<Vec<Listening>> {
    let mut found = diag(libc::AF_INET as u8, port)?;
    found.extend(diag(libc::AF_INET6 as u8, port)?);
    Some(found)
}

/// The listening sockets on `port` that `proc_dir/net/tcp` and `tcp6` list.
fn listed(proc_dir: &Path, port: u16) -> Vec<Listening> {
    ["net/tcp", "net/tcp6"]
        .iter()
        .flat_map(|name| parse(&std::fs::read_to_string(proc_dir.join(name)).unwrap_or_default()))
        .filter(|listening| listening.port == port)
        .collect()
}

/// Whether a connection to 127.0.0.1 or ::1 may land on a socket listening there.
fn reaches_loopback(address: IpAddr) -> bool {
    let address = match address {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    address == IpAddr::V4(Ipv4Addr::LOCALHOST) || address == IpAddr::V6(Ipv6Addr::LOCALHOST) || address.is_unspecified()
}

/// Who holds a port where loopback connections land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// Nothing listens there.
    Nobody,
    /// Every socket listening there is the account's.
    Mine,
    /// At least one is another account's.
    Other,
}

/// Who holds `port` now, for `uid`: nobody listens there on loopback or on every address, or
/// every such socket is `uid`'s, or one is not. Asked of the kernel when `proc_dir` is the real
/// `/proc`, and read from `proc_dir` otherwise.
pub fn held(proc_dir: &Path, port: u16, uid: u32) -> Held {
    let found = if proc_dir == Path::new("/proc") { kernel(port) } else { None }.unwrap_or_else(|| listed(proc_dir, port));
    let reaching: Vec<&Listening> = found.iter().filter(|listening| listening.port == port && reaches_loopback(listening.address)).collect();
    if reaching.is_empty() {
        Held::Nobody
    } else if reaching.iter().all(|listening| listening.uid == uid) {
        Held::Mine
    } else {
        Held::Other
    }
}

/// Whether `port` is held by `uid` now: something listens there, and all of it is `uid`'s.
pub fn mine(proc_dir: &Path, port: u16, uid: u32) -> bool {
    held(proc_dir, port, uid) == Held::Mine
}
