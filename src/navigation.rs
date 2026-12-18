//! Keep each session on its own origin. The only in-window exception is an
//! explicit, short-lived sign-in handoff after Haven starts an OIDC flow.
use crate::{address::web_address, client::Client};
use std::{
    sync::{atomic::Ordering, Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use url::Url;

#[derive(Debug, PartialEq, Eq)]
enum Route {
    Stay,
    Deny,
    External,
    SignIn,
}

#[derive(Default)]
struct Flow {
    started: Option<Instant>,
    provider: Option<String>,
}

impl Flow {
    fn route(&mut self, url: &Url, server: &str) -> Route {
        if !web_address(url) {
            return Route::Deny;
        }
        let origin = url.origin().ascii_serialization();
        if origin == server {
            self.started = (url.path() == "/api/auth/oidc/start").then(Instant::now);
            self.provider = None;
            return Route::Stay;
        }
        let Some(instant) = self.started else {
            return Route::External;
        };
        if instant.elapsed() > Duration::from_secs(600)
            || url.scheme() != "https"
            || url.as_str().len() > 16384
        {
            return Route::Deny;
        }
        if self.provider.as_deref() == Some(origin.as_str()) {
            Route::Stay
        } else {
            Route::SignIn
        }
    }
}

// The request is held in Rust and consumed once by the trusted local manager.
// Answering cannot change the URL. The pending intent expires and is bound
// to the initiating window, even when another profile uses the same origin.
enum Intent {
    Suggest(String),
    Browser(Url),
    SignIn {
        flow: Arc<Mutex<Flow>>,
        started: Option<Instant>,
        target: Url,
    },
}

pub struct Pending {
    id: uuid::Uuid,
    created: Instant,
    label: String,
    intent: Intent,
}

const PROMPT_LIFETIME: Duration = Duration::from_secs(120);
fn review(app: &AppHandle, label: &str, title: &str, text: &str, confirm: &str, intent: Intent) {
    let Some(manager) = app.get_webview_window(crate::client::MANAGER) else {
        return;
    };
    let client = app.state::<Client>();
    if client.prompt.load(Ordering::Acquire) {
        return;
    }
    let id = uuid::Uuid::new_v4();
    {
        let mut slot = client.review.lock().unwrap_or_else(|e| e.into_inner());
        if slot
            .as_ref()
            .is_some_and(|p| p.created.elapsed() < PROMPT_LIFETIME)
        {
            return;
        }
        *slot = Some(Pending {
            id,
            created: Instant::now(),
            label: label.into(),
            intent,
        });
    }
    let detail = serde_json::json!({"id":id,"title":title,"description":text,"confirm":confirm});
    if manager
        .eval(format!(
            "window.dispatchEvent(new CustomEvent('review-navigation',{{detail:{detail}}}))"
        ))
        .is_err()
    {
        discard(app, label);
        return;
    }
    crate::desktop::reveal(&manager);
}

pub fn discard(app: &AppHandle, label: &str) {
    let client = app.state::<Client>();
    let mut slot = client.review.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_some_and(|p| p.label == label) {
        slot.take();
    }
}

#[tauri::command]
pub async fn answer_navigation(
    window: tauri::WebviewWindow,
    id: uuid::Uuid,
    approved: bool,
) -> crate::client::Reply<Option<String>> {
    crate::client::manager_only(&window)?;
    let app = window.app_handle();
    let client = app.state::<Client>();
    let expired = "This request has expired. Open the link again.";
    let pending = {
        let mut slot = client.review.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_none_or(|p| p.id != id) {
            return Err(expired.into());
        }
        slot.take().ok_or(expired)?
    };
    if pending.created.elapsed() >= PROMPT_LIFETIME {
        return Err(expired.into());
    }
    let view = app.get_webview_window(&pending.label).ok_or(expired)?;
    match pending.intent {
        Intent::Suggest(address) if approved => return Ok(Some(address)),
        Intent::Browser(url) if approved => {
            open::that_detached(url.as_str()).map_err(|_| "Couldn’t open your browser.")?;
        }
        Intent::SignIn {
            flow,
            started,
            target,
        } => {
            {
                let mut state = flow.lock().unwrap_or_else(|e| e.into_inner());
                if state.started != started {
                    return Err(expired.into());
                }
                if approved {
                    state.provider = Some(target.origin().ascii_serialization());
                } else {
                    *state = Flow::default();
                }
            }
            if approved {
                view.navigate(target)
                    .map_err(|_| "Couldn’t continue sign-in.")?;
            }
            crate::desktop::reveal(&view);
        }
        _ => crate::desktop::reveal(&view),
    }
    Ok(None)
}

pub fn policy(
    app: AppHandle,
    server: String,
    label: String,
) -> impl Fn(&Url) -> bool + Send + 'static {
    let state = Arc::new(Mutex::new(Flow::default()));
    move |url| {
        let (route, started) = {
            let mut flow = state.lock().unwrap_or_else(|e| e.into_inner());
            (flow.route(url, &server), flow.started)
        };
        match route {
            Route::Stay => true,
            Route::Deny => false,
            Route::External => {
                ask_external(&app, &label, url.clone());
                false
            }
            Route::SignIn => {
                // Never send the authorization URL or its query to the local UI.
                let provider = url.origin().ascii_serialization();
                let text = format!("{server} wants to sign you in through {provider}.\n\nContinue only if you recognize this provider.");
                review(
                    &app,
                    &label,
                    "Continue sign-in?",
                    &text,
                    "Continue",
                    Intent::SignIn {
                        flow: state.clone(),
                        started,
                        target: url.clone(),
                    },
                );
                false
            }
        }
    }
}

pub fn ask_external(app: &AppHandle, label: &str, url: Url) {
    if !web_address(&url) || url.as_str().len() > 4096 {
        return;
    }
    let origin = url.origin().ascii_serialization();
    let text = format!(
        "Open a link to {origin} in your browser?\n\n{}",
        url.as_str()
    );
    review(
        app,
        label,
        "Leave Haven Client?",
        &text,
        "Open browser",
        Intent::Browser(url),
    );
}

pub fn suggest(window: &tauri::WebviewWindow, source: &str, dest: crate::address::Destination) {
    let text = format!(
        "{source} suggests a connection to {}.\n\nReview the address before connecting.",
        dest.origin
    );
    let suggestion = if dest.has_link() {
        dest.page(false).to_string()
    } else {
        dest.origin
    };
    review(
        window.app_handle(),
        window.label(),
        "Switch server?",
        &text,
        "Review address",
        Intent::Suggest(suggestion),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_provider_requires_a_current_sign_in_and_consent() {
        let server = "https://chat.example";
        let start = Url::parse("https://chat.example/api/auth/oidc/start").unwrap();
        let end = Url::parse("https://chat.example/api/auth/oidc/callback").unwrap();
        let login = Url::parse("https://sign-in.example/login").unwrap();
        let mut flow = Flow::default();
        assert_eq!(flow.route(&login, server), Route::External);
        assert_eq!(flow.route(&start, server), Route::Stay);
        assert_eq!(flow.route(&login, server), Route::SignIn);
        assert_eq!(
            flow.route(&Url::parse("http://sign-in.example").unwrap(), server),
            Route::Deny
        );
        flow.provider = Some(login.origin().ascii_serialization());
        assert_eq!(flow.route(&login, server), Route::Stay);
        assert_eq!(
            flow.route(&Url::parse("https://other.example").unwrap(), server),
            Route::SignIn
        );
        assert_eq!(flow.route(&end, server), Route::Stay);
        assert_eq!(flow.route(&login, server), Route::External);
        flow.started = Some(Instant::now() - Duration::from_secs(601));
        assert_eq!(flow.route(&login, server), Route::Deny);
        assert_eq!(
            flow.route(&Url::parse("file:///test").unwrap(), server),
            Route::Deny
        );
        assert_eq!(
            flow.route(&Url::parse("tauri://localhost/").unwrap(), server),
            Route::Deny
        );
    }
}
