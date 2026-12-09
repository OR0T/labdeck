use tauri::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationDecision {
    AllowInWebview,
    OpenExternalBrowser,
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

/// Top-level navigation policy for the main labdeck WebView.
pub fn decide_navigation(url: &Url, active_port: Option<u16>) -> NavigationDecision {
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
        _ => NavigationDecision::AllowInWebview,
    }
}

/// Policy for `window.open()` / `<a target="_blank">` in the main labdeck WebView.
pub fn decide_new_window(url: &Url, active_port: Option<u16>) -> NewWindowDecision {
    match url.scheme() {
        "about" => NewWindowDecision::Ignore,
        "http" => {
            let Some(host) = url.host_str() else {
                return NewWindowDecision::OpenExternalBrowser;
            };
            // Same-origin labdeck links (e.g. authenticated PDF view) stay inside the app
            // so they share the WKWebView session cookie; relayed tools (`*.labdeck.localhost`)
            // carry their own pass in the hostname and open cleanly in the default browser.
            let is_primary_host =
                host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1";
            if is_primary_host && url.port_or_known_default() == active_port {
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
        assert_eq!(decide_navigation(&u1, Some(8770)), NavigationDecision::AllowInWebview);

        let u2 = Url::parse("http://p8785-abcdef.labdeck.localhost:8770/").unwrap();
        assert_eq!(decide_navigation(&u2, Some(8770)), NavigationDecision::AllowInWebview);

        let u3 = Url::parse("tauri://localhost/index.html").unwrap();
        assert_eq!(decide_navigation(&u3, Some(8770)), NavigationDecision::AllowInWebview);
    }

    #[test]
    fn opens_external_sites_in_default_browser() {
        let ext = Url::parse("https://github.com/OR0T/labdeck").unwrap();
        assert_eq!(
            decide_navigation(&ext, Some(8770)),
            NavigationDecision::OpenExternalBrowser
        );

        let other_local = Url::parse("http://localhost:3000/").unwrap();
        assert_eq!(
            decide_navigation(&other_local, Some(8770)),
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
}
