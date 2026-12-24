//! The start link `wireterm://open`, with which WireCloud opens the app.
//!
//! Any website can call it, so it can do very little: bring the window to the
//! front and name the WireCloud company whose workspace should be shown
//! (`?org=…`). It never opens a connection and carries no credentials.
//!
//! The company waits in [`Pending`] until the UI fetches it: at a cold start
//! the link is there long before the workspaces are.

use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, State, Url};
use tauri_plugin_deep_link::DeepLinkExt;

/// Tells the UI that a company is waiting in [`Pending`].
const EVENT: &str = "link:open";

#[derive(Default)]
pub struct Pending(Mutex<Option<String>>);

/// The company named by the link; `None` if there is none or the link is not
/// one of ours.
fn company(url: &Url) -> Option<String> {
    let ours = url.scheme() == "wireterm"
        && url.host_str() == Some("open")
        && matches!(url.path(), "" | "/");
    if !ours {
        return None;
    }
    let (_, id) = url.query_pairs().find(|(name, _)| name == "org")?;
    let valid = (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    valid.then(|| id.into_owned())
}

fn receive(app: &AppHandle, urls: &[Url]) {
    let Some(company) = urls.iter().find_map(company) else {
        return;
    };
    *app.state::<Pending>().0.lock().unwrap() = Some(company);
    let _ = app.emit(EVENT, ());
}

pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn listen(app: &AppHandle) {
    let links = app.deep_link();
    // The installers register the scheme; an AppImage has none.
    #[cfg(target_os = "linux")]
    if app.env().appimage.is_some() {
        if let Err(e) = links.register_all() {
            eprintln!("could not register wireterm://: {e}");
        }
    }

    let handle = app.clone();
    links.on_open_url(move |event| {
        receive(&handle, &event.urls());
        show_window(&handle);
    });
    // The link this process was started with came before the listener.
    if let Ok(Some(urls)) = links.get_current() {
        receive(app, &urls);
    }
}

/// Hands out the waiting company, once.
#[tauri::command]
pub fn link_take(pending: State<'_, Pending>) -> Option<String> {
    pending.0.lock().unwrap().take()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(link: &str) -> Option<String> {
        company(&link.parse().unwrap())
    }

    #[test]
    fn names_the_company() {
        for link in [
            "wireterm://open?org=cm4_Ab-9",
            // Browsers may add the slash.
            "wireterm://open/?org=cm4_Ab-9",
            "wireterm://open?from=x&org=cm4_Ab-9",
        ] {
            assert_eq!(parsed(link).as_deref(), Some("cm4_Ab-9"), "{link}");
        }
    }

    #[test]
    fn ignores_everything_else() {
        let long = format!("wireterm://open?org={}", "a".repeat(65));
        for link in [
            "wireterm://open",
            "wireterm://open?org=",
            "wireterm://open?org=../x",
            "wireterm://open?org=a%20b",
            "wireterm://open/ssh?org=abc",
            "wireterm://connect?org=abc",
            "https://open?org=abc",
            long.as_str(),
        ] {
            assert_eq!(parsed(link), None, "{link}");
        }
    }
}
