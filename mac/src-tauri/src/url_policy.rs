use tauri::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationDecision {
    AllowInWebview,
    OpenExternalBrowser,
    /// The page that is shown stays.
    Stay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewWindowDecision {
    AllowPopup,
    OpenExternalBrowser,
    Ignore,
}

fn is_local_labdeck_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host == "127.0.0.1"
        || host == "[::1]"
        || host
            .to_ascii_lowercase()
            .ends_with(".localhost")
}

/// Whether the address is the app's own screen, the one that asks for a server.
fn is_connection_screen(url: &Url) -> bool {
    url.scheme() == "tauri"
        || (url.scheme() == "http"
            && url.host_str().is_some_and(|h| h.eq_ignore_ascii_case("tauri.localhost")))
}

/// Top-level navigation policy for the main labdeck WebView. `labdeck_shown` says that labdeck's
/// page has been loaded: the connection screen before it in the history is then not gone back to,
/// whether by Backspace, a swipe or a mouse button, in labdeck's page or in a tool inside it.
/// The app forgets the page before it shows that screen itself.
pub fn decide_navigation(url: &Url, active_port: Option<u16>, labdeck_shown: bool) -> NavigationDecision {
    if labdeck_shown && is_connection_screen(url) {
        return NavigationDecision::Stay;
    }
    match url.scheme() {
        "tauri" | "about" | "blob" | "data" => NavigationDecision::AllowInWebview,
        "http" => {
            let Some(host) = url.host_str() else {
                return NavigationDecision::OpenExternalBrowser;
            };
            if host.eq_ignore_ascii_case("tauri.localhost") {
                return NavigationDecision::AllowInWebview;
            }
            if is_local_labdeck_host(host) {
                let port = url.port_or_known_default();
                if active_port.is_none() || port == active_port {
                    return NavigationDecision::AllowInWebview;
                }
            }
            NavigationDecision::OpenExternalBrowser
        }
        "https" | "mailto" => NavigationDecision::OpenExternalBrowser,
        #[cfg(windows)]
        _ => NavigationDecision::Stay,
        #[cfg(not(windows))]
        _ => NavigationDecision::AllowInWebview,
    }
}

/// Policy for `window.open()` / `<a target="_blank">` in the main labdeck WebView.
pub fn decide_new_window(url: &Url, active_port: Option<u16>) -> NewWindowDecision {
    match url.scheme() {
        "about" => NewWindowDecision::Ignore,
        // A copy of a file the page made to show in a tab of its own (a PDF).
        "blob" => NewWindowDecision::AllowPopup,
        "http" => {
            let Some(host) = url.host_str() else {
                return NewWindowDecision::OpenExternalBrowser;
            };
            // Before the tunnel is up no local address is known to be labdeck's. Nothing is
            // opened: in another browser it would only be kept in that browser's history.
            let Some(active_port) = active_port else {
                return if is_local_labdeck_host(host) {
                    NewWindowDecision::Ignore
                } else {
                    NewWindowDecision::OpenExternalBrowser
                };
            };
            // Same-origin labdeck links stay inside the app so they share the WKWebView session
            // cookie and the page's storage; relayed tools (`p<port>-<pass>.labdeck.localhost`)
            // carry their own pass in the hostname and open cleanly in the default browser.
            let is_primary_host = host.eq_ignore_ascii_case("localhost")
                || host == "127.0.0.1"
                || host.eq_ignore_ascii_case("labdeck.localhost");
            if is_primary_host && url.port_or_known_default() == Some(active_port) {
                NewWindowDecision::AllowPopup
            } else {
                NewWindowDecision::OpenExternalBrowser
            }
        }
        "https" | "mailto" => NewWindowDecision::OpenExternalBrowser,
        _ => NewWindowDecision::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_local_labdeck_and_relay_origins() {
        let u1 = Url::parse("http://localhost:8770/sessions").unwrap();
        assert_eq!(decide_navigation(&u1, Some(8770), false), NavigationDecision::AllowInWebview);

        let u2 = Url::parse("http://p8785-abcdef.labdeck.localhost:8770/").unwrap();
        assert_eq!(decide_navigation(&u2, Some(8770), false), NavigationDecision::AllowInWebview);

        let u3 = Url::parse("tauri://localhost/index.html").unwrap();
        assert_eq!(decide_navigation(&u3, Some(8770), false), NavigationDecision::AllowInWebview);
    }

    #[test]
    fn labdecks_page_is_not_left_for_the_connection_screen() {
        for url in ["tauri://localhost/index.html", "tauri://localhost", "http://tauri.localhost/index.html"] {
            let url = Url::parse(url).unwrap();
            assert_eq!(decide_navigation(&url, Some(8770), true), NavigationDecision::Stay, "{url}");
            // Also while the tunnel is being made again.
            assert_eq!(decide_navigation(&url, None, true), NavigationDecision::Stay, "{url}");
            assert_eq!(decide_navigation(&url, None, false), NavigationDecision::AllowInWebview, "{url}");
        }
        let page = Url::parse("http://localhost:8770/files").unwrap();
        assert_eq!(decide_navigation(&page, Some(8770), true), NavigationDecision::AllowInWebview);
    }

    #[test]
    fn opens_external_sites_in_default_browser() {
        let ext = Url::parse("https://github.com/OR0T/labdeck").unwrap();
        assert_eq!(
            decide_navigation(&ext, Some(8770), false),
            NavigationDecision::OpenExternalBrowser
        );

        let other_local = Url::parse("http://localhost:3000/").unwrap();
        assert_eq!(
            decide_navigation(&other_local, Some(8770), false),
            NavigationDecision::OpenExternalBrowser
        );
    }

    #[test]
    fn new_window_policy_handles_blank_relay_and_external() {
        assert_eq!(
            decide_new_window(&Url::parse("about:blank").unwrap(), Some(8770)),
            NewWindowDecision::Ignore
        );
        assert_eq!(
            decide_new_window(
                &Url::parse("http://localhost:8770/api/files/paper.pdf").unwrap(),
                Some(8770)
            ),
            NewWindowDecision::AllowPopup
        );
        assert_eq!(
            decide_new_window(
                &Url::parse("http://p8785-abc.labdeck.localhost:8770/").unwrap(),
                Some(8770)
            ),
            NewWindowDecision::OpenExternalBrowser
        );
        assert_eq!(
            decide_new_window(&Url::parse("https://arxiv.org/abs/1234.5678").unwrap(), Some(8770)),
            NewWindowDecision::OpenExternalBrowser
        );
    }

    #[test]
    fn new_window_keeps_labdecks_own_pages_in_the_app() {
        // The app under the name that makes it one site with its tools is labdeck's own too.
        assert_eq!(
            decide_new_window(
                &Url::parse("http://labdeck.localhost:8770/files").unwrap(),
                Some(8770)
            ),
            NewWindowDecision::AllowPopup
        );
        // A file the page opens in a tab of its own is a copy the page made.
        assert_eq!(
            decide_new_window(
                &Url::parse("blob:http://localhost:8770/0b6f5a1e").unwrap(),
                Some(8770)
            ),
            NewWindowDecision::AllowPopup
        );
        // Before the tunnel is up no local address is known to be labdeck's: none is opened,
        // in the app or in another browser, where it would only be kept in the history.
        for url in [
            "http://localhost:8770/api/files/content?path=%2Fa",
            "http://labdeck.localhost:8770/",
            "http://p8785-abc.labdeck.localhost:8770/",
        ] {
            let decided = decide_new_window(&Url::parse(url).unwrap(), None);
            assert_eq!(decided, NewWindowDecision::Ignore, "{url}");
        }
        assert_eq!(
            decide_new_window(&Url::parse("https://arxiv.org/abs/1234.5678").unwrap(), None),
            NewWindowDecision::OpenExternalBrowser
        );
    }
}
