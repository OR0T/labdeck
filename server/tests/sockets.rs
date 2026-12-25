use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use labdeck::sockets::{self, Listening};

fn me() -> u32 {
    unsafe { libc::getuid() }
}

#[test]
fn listening_lines_of_tcp_and_tcp6_are_read_with_their_address_and_uid() {
    let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0100007F:1CD4 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1003        0 522335797 1 0000000000000000 100 0 0 10 0\n\
   1: 00000000:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 31337 1 0000000000000000 100 0 0 10 0\n\
   2: 0100007F:1CD4 0100007F:A2B0 01 00000000:00000000 00:00000000 00000000  1003        0 522335798 1 0000000000000000 20 4 30 10 -1\n\
   3: garbage\n";
    assert_eq!(
        sockets::parse(tcp),
        [
            Listening { address: IpAddr::V4(Ipv4Addr::LOCALHOST), port: 7380, uid: 1003 },
            Listening { address: IpAddr::V4(Ipv4Addr::UNSPECIFIED), port: 22, uid: 0 },
        ]
    );
    let tcp6 = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 00000000000000000000000001000000:1CD4 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1004        0 1 1 0000000000000000 100 0 0 10 0\n\
   1: 00000000000000000000000000000000:177F 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1003        0 2 1 0000000000000000 100 0 0 10 0\n\
   2: 0000000000000000FFFF00000100007F:1CD5 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1005        0 3 1 0000000000000000 100 0 0 10 0\n";
    assert_eq!(
        sockets::parse(tcp6),
        [
            Listening { address: IpAddr::V6(Ipv6Addr::LOCALHOST), port: 7380, uid: 1004 },
            Listening { address: IpAddr::V6(Ipv6Addr::UNSPECIFIED), port: 6015, uid: 1003 },
            Listening { address: IpAddr::V6(Ipv4Addr::LOCALHOST.to_ipv6_mapped()), port: 7381, uid: 1005 },
        ]
    );
}

#[test]
fn the_kernel_and_proc_agree_on_who_holds_a_real_port() {
    let v4 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let v4_port = v4.local_addr().unwrap().port();
    let text = std::fs::read_to_string("/proc/net/tcp").unwrap();
    assert!(sockets::parse(&text).contains(&Listening { address: IpAddr::V4(Ipv4Addr::LOCALHOST), port: v4_port, uid: me() }));
    assert_eq!(sockets::kernel(v4_port), Some(vec![Listening { address: IpAddr::V4(Ipv4Addr::LOCALHOST), port: v4_port, uid: me() }]));
    assert!(sockets::mine(std::path::Path::new("/proc"), v4_port, me()));
    assert!(!sockets::mine(std::path::Path::new("/proc"), v4_port, me() + 1));

    // A host without IPv6 on loopback skips this half.
    if let Ok(v6) = std::net::TcpListener::bind("[::1]:0") {
        let v6_port = v6.local_addr().unwrap().port();
        let text = std::fs::read_to_string("/proc/net/tcp6").unwrap();
        assert!(sockets::parse(&text).contains(&Listening { address: IpAddr::V6(Ipv6Addr::LOCALHOST), port: v6_port, uid: me() }));
        assert_eq!(sockets::kernel(v6_port), Some(vec![Listening { address: IpAddr::V6(Ipv6Addr::LOCALHOST), port: v6_port, uid: me() }]));
        assert!(sockets::mine(std::path::Path::new("/proc"), v6_port, me()));
    }

    // Nothing listens there any more.
    drop(v4);
    assert_eq!(sockets::kernel(v4_port), Some(vec![]));
    assert!(!sockets::mine(std::path::Path::new("/proc"), v4_port, me()));
}

#[test]
fn a_port_is_mine_only_when_every_listener_that_reaches_loopback_is_mine() {
    let proc_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(proc_dir.path().join("net")).unwrap();
    let line = |address: &str, port: u16, uid: u32| format!("   0: {address}:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  {uid}        0 1 1 0000000000000000 100 0 0 10 0\n");
    let line6 = |address: &str, port: u16, uid: u32| format!("   0: {address}:{port:04X} 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  {uid}        0 1 1 0000000000000000 100 0 0 10 0\n");
    let write = |tcp: String, tcp6: String| {
        std::fs::write(proc_dir.path().join("net/tcp"), format!("head\n{tcp}")).unwrap();
        std::fs::write(proc_dir.path().join("net/tcp6"), format!("head\n{tcp6}")).unwrap();
    };
    let mine = |port: u16| sockets::mine(proc_dir.path(), port, 1003);
    write(line("0100007F", 9000, 1003) + &line("00000000", 9001, 1003) + &line("0100007F", 9002, 1004) + &line("0A000001", 9003, 1004) + &line("0100007F", 9003, 1003), line6("00000000000000000000000001000000", 9004, 1003) + &line6("00000000000000000000000000000000", 9000, 1004));
    // Another account's listener on every address takes loopback connections too.
    assert!(!mine(9000));
    assert!(mine(9001));
    assert!(!mine(9002));
    // One on another address of the machine does not.
    assert!(mine(9003));
    assert!(mine(9004));
    assert!(!mine(9005), "nobody listens");
    // Which of the cases it is.
    let held = |port: u16| sockets::held(proc_dir.path(), port, 1003);
    assert_eq!((held(9005), held(9000), held(9002), held(9001)), (sockets::Held::Nobody, sockets::Held::Other, sockets::Held::Other, sockets::Held::Mine));
    // Without tcp6 the tcp lines still answer.
    std::fs::remove_file(proc_dir.path().join("net/tcp6")).unwrap();
    assert!(mine(9001));
}
