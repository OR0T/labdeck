//! Outside, a tool has a port of the server's own name.
//!
//! With `tool_ports` set, whatever brings `public_host` here brings those ports of it too, and
//! a tool opened from outside is shown at one of them instead of through a tunnel (`doors`). A
//! port is another origin than the app and than the other tools. The address is no secret, so
//! the device is given the tool's relay name in a cookie for that port, and the pass in the
//! name is what lets a request through. A browser sends the cookie to every port of the host:
//! the relay hands no cookie of labdeck's on to a tool.

use std::collections::HashMap;
use std::sync::Mutex;

use axum::http::HeaderMap;

use crate::auth;
use crate::config::Config;

struct Held {
    /// The relay name of the tool that is shown there.
    name: String,
    /// Grows with every use; the least is the longest unused.
    used: u64,
}

/// The uses counted so far, and what is held for each device and port.
type Kept = (u64, HashMap<(i64, u16), Held>);

/// Which tool each device has at which port.
#[derive(Default)]
pub struct Ports(Mutex<Kept>);

fn cookie_name(port: u16) -> String {
    format!("labdeck_tool_{port}")
}

/// The cookie that lets a device in at the port.
pub fn cookie(port: u16, name: &str) -> String {
    format!("{}={name}; HttpOnly; Secure; SameSite=Strict; Path=/", cookie_name(port))
}

/// The relay names the request carries for the port.
pub fn names(headers: &HeaderMap, port: u16) -> Vec<String> {
    auth::cookies_named(headers, &cookie_name(port)).map(str::to_string).collect()
}

/// The port for tools the request came to, if it came to one.
pub fn asked(config: &Config, host: Option<&str>) -> Option<u16> {
    let port = host?.strip_prefix(config.public_host.as_deref()?)?.strip_prefix(':')?;
    config.tool_ports.iter().copied().find(|own| own.to_string() == port)
}

/// The addresses tools have from outside.
pub fn origins(config: &Config) -> Vec<String> {
    config.public_host.iter().flat_map(|name| config.tool_ports.iter().map(move |port| format!("https://{name}:{port}"))).collect()
}

impl Ports {
    /// The port at which the device is shown the tool: the one it has, else a free one, else the
    /// one it has not used for the longest. `carried` is what its cookies say it has, which is
    /// all that is known after a restart. None where no port is set aside.
    pub fn give(&self, device: i64, ports: &[u16], carried: &[(u16, String)], name: &str) -> Option<u16> {
        let mut kept = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (turn, held) = &mut *kept;
        for (port, name) in carried {
            held.entry((device, *port)).or_insert_with(|| Held { name: name.clone(), used: 0 });
        }
        let has = |port: &&u16| held.get(&(device, **port)).is_some_and(|held| held.name == name);
        let port = *ports.iter().find(has).or_else(|| ports.iter().min_by_key(|port| held.get(&(device, **port)).map(|held| held.used + 1)))?;
        *turn += 1;
        held.insert((device, port), Held { name: name.to_string(), used: *turn });
        Some(port)
    }

    /// Notes that the device uses the tool it has at the port.
    pub fn used(&self, device: i64, port: u16, name: &str) {
        let mut kept = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (turn, held) = &mut *kept;
        if let Some(held) = held.get_mut(&(device, port)).filter(|held| held.name == name) {
            *turn += 1;
            held.used = *turn;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_port_unused_for_the_longest_is_given_away() {
        let ports = Ports::default();
        let give = |device, name| ports.give(device, &[8443, 8444], &[], name).unwrap();
        assert_eq!((give(1, "a"), give(1, "b"), give(1, "a")), (8443, 8444, 8443));
        // Another device has ports of its own.
        assert_eq!(give(2, "c"), 8443);
        // "b" was opened after "a", but "a" was asked for since, and then "b" is in use again.
        ports.used(1, 8444, "b");
        assert_eq!((give(1, "c"), give(1, "b"), give(1, "a")), (8443, 8444, 8443));
        assert_eq!(ports.give(1, &[], &[], "a"), None);
    }

    #[test]
    fn after_a_restart_the_cookies_say_what_is_open() {
        let ports = Ports::default();
        let carried = [(8443, "a".to_string())];
        assert_eq!(ports.give(1, &[8443, 8444], &carried, "b"), Some(8444));
        assert_eq!(ports.give(1, &[8443, 8444], &carried, "a"), Some(8443));
    }
}
