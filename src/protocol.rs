use serde_json::{json, Value};
use std::{
    sync::mpsc::{Receiver, Sender, TryRecvError},
    time::Duration,
};
use tungstenite::{stream::MaybeTlsStream, Message};
pub type Command = (&'static str, Value);
pub enum Event {
    Login(Value),
    Packet(Value),
    ScreenAck(ScreenAck),
    Failure(String),
    Rejected,
}
/// Acknowledgements are separate from ordinary events. A stale reply must
/// never grant permission to a new capture or to a different voice room.
#[derive(Debug, PartialEq)]
pub struct ScreenAck {
    pub code: String,
    pub stream: String,
    pub decision: Result<(), &'static str>,
}

#[derive(Default)]
struct Acknowledgements {
    sequence: u64,
    pending: Option<(String, String)>,
}
impl Acknowledgements {
    fn encode(&mut self, event: &str, data: Value) -> String {
        if event == "screen-share-started" {
            if let (Some(code), Some(stream)) = (data["code"].as_str(), data["streamId"].as_str()) {
                self.sequence += 1;
                self.pending = Some((code.into(), stream.into()));
                return format!("42{}{}", self.sequence, json!([event, data]));
            }
        } else if matches!(event, "screen-share-stopped" | "voice-leave")
            && self
                .pending
                .as_ref()
                .is_some_and(|(code, _)| data["code"] == *code)
        {
            self.pending = None;
        }
        format!("42{}", json!([event, data]))
    }

    fn screen(&mut self, data: &str) -> Option<ScreenAck> {
        let (id, _) = data.split_once('[')?;
        if id.len() > 16
            || !id.bytes().all(|c| c.is_ascii_digit())
            || id.parse::<u64>().ok()? != self.sequence
        {
            return None;
        }
        let (code, stream) = self.pending.take()?;
        let response: [Value; 1] = serde_json::from_str(&data[id.len()..]).ok()?;
        let reply = &response[0];
        let decision = if reply["ok"] == true {
            Ok(())
        } else {
            Err(match reply["error"].as_str() {
                Some("streams_disabled") => "Screen sharing is disabled in this channel.",
                Some("rate_limited") => "Wait a moment before sharing again.",
                Some("not_in_voice") => "Rejoin the call before sharing.",
                _ => "This server did not allow screen sharing.",
            })
        };
        Some(ScreenAck {
            code,
            stream,
            decision,
        })
    }
}

pub fn origin(s: &str) -> Result<String, String> {
    let s = s.trim();
    let u = url::Url::parse(&if s.contains("://") {
        s.to_owned()
    } else {
        format!("https://{s}")
    })
    .map_err(|_| "Enter your server address.")?;
    if u.host().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.path() != "/"
        || u.query().is_some()
        || u.fragment().is_some()
        || !(u.scheme() == "https"
            || (u.scheme() == "http"
                && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
    {
        return Err("Use an HTTPS server address without a path or credentials.".into());
    }
    Ok(u.origin().ascii_serialization())
}
pub(crate) fn http() -> ureq::Agent {
    http_for(Duration::from_secs(15))
}
pub(crate) fn http_for(timeout: Duration) -> ureq::Agent {
    // WebRTC and the HTTP transport can select different rustls backends.
    static TLS: std::sync::Once = std::sync::Once::new();
    TLS.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
    ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .build()
        .new_agent()
}

pub fn get_json(host: &str, path: &str, token: Option<&str>) -> Result<Value, String> {
    let mut request = http().get(format!("{host}{path}"));
    if let Some(bearer) = token {
        request = request.header("Authorization", format!("Bearer {bearer}"))
    }
    let mut response = request.call().map_err(|_| "The server did not respond.")?;
    if !response.status().is_success() {
        return Err(format!(
            "Server returned HTTP {}.",
            response.status().as_u16()
        ));
    }
    response
        .body_mut()
        .with_config()
        .limit(2097152)
        .read_json()
        .map_err(|_| "Invalid server response.".to_owned())
}
pub fn login(host: &str, totp: bool, body: Value) -> Result<Value, String> {
    let agent = http();
    let endpoint = if totp { "totp/validate" } else { "login" };
    let mut res = agent
        .post(format!("{host}/api/auth/{endpoint}"))
        .send_json(body)
        .map_err(|_| "Could not reach the server. Check its address and certificate.")?;
    let ok = res.status().is_success();
    let v: Value = res
        .body_mut()
        .with_config()
        .limit(2097152)
        .read_json()
        .map_err(|_| "Unexpected response from server.")?;
    if !ok {
        return Err(v["error"].as_str().unwrap_or("Sign in failed.").to_owned());
    }
    if v["mustChangePassword"] == true || v["requirePasswordChange"] == true {
        return Err("Change your password in Haven before signing in here.".into());
    }
    if v["token"].is_string() || v["challengeToken"].is_string() {
        Ok(v)
    } else {
        Err("This sign-in method is unsupported.".into())
    }
}
#[cfg(test)]
pub fn session(
    host: &str,
    token: String,
    tx: Sender<Event>,
    rx: Receiver<Command>,
) -> Result<(), String> {
    session_ui(host, token, tx, rx, &crate::connection::Wake::default())
}

fn temporary_refusal(packet: &str) -> bool {
    let Some(body) = packet.strip_prefix("44") else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    let message = crate::s(&value, "message").to_ascii_lowercase();
    message.starts_with("rate limited") || message.starts_with("server error")
}

pub fn session_ui(
    host: &str,
    token: String,
    tx: Sender<Event>,
    rx: Receiver<Command>,
    wake: &crate::connection::Wake,
) -> Result<(), String> {
    let endpoint = format!(
        "{}/socket.io/?EIO=4&transport=websocket",
        host.replacen("http", "ws", 1)
    );
    let (mut sock, _) = tungstenite::client::connect_with_config(endpoint.as_str(), None, 0)
        .map_err(|_| "Cannot open the Haven WebSocket.")?;
    let timeout = Some(Duration::from_millis(90));
    match sock.get_mut() {
        MaybeTlsStream::Plain(s) => s.set_read_timeout(timeout),
        MaybeTlsStream::NativeTls(s) => s.get_mut().set_read_timeout(timeout),
        _ => return Err("Unsupported transport.".into()),
    }
    .map_err(|_| "Socket configuration failed.")?;
    let fail = |_| "Connection lost. Please reconnect.".to_string();
    let mut active = std::time::Instant::now();
    let mut acks = Acknowledgements::default();
    let mut liveness = Duration::from_secs(22);
    loop {
        if active.elapsed() > liveness {
            return Err("The server stopped responding. Please sign in again.".into());
        }
        loop {
            match rx.try_recv() {
                Ok((event, data)) => sock
                    .send(Message::Text(acks.encode(event, data).into()))
                    .map_err(fail)?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _ = sock.close(None);
                    return Ok(());
                }
            }
        }
        let s = match sock.read() {
            Ok(Message::Text(s)) => s,
            Ok(Message::Close(_)) => return Err("Server closed the connection.".into()),
            Ok(_) => continue,
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(e) => return Err(fail(e)),
        };
        active = std::time::Instant::now();
        if s.starts_with('0') {
            sock.send(Message::Text(
                format!("40{}", json!({"token":token})).into(),
            ))
            .map_err(fail)?
        } else if s == "2" {
            sock.send(Message::Text("3".into())).map_err(fail)?
        } else if s.starts_with("40") {
            liveness = Duration::from_secs(90);
            sock.send(Message::Text("42[\"get-channels\"]".into()))
                .map_err(fail)?
        } else if s.starts_with("44") || s.starts_with("41") {
            if temporary_refusal(&s) {
                return Err("The server is busy. Try again in a moment.".into());
            }
            let _ = tx.send(Event::Rejected);
            wake.request();
            return Ok(());
        } else if let Some(data) = s.strip_prefix("43") {
            if let Some(ack) = acks.screen(data) {
                if tx.send(Event::ScreenAck(ack)).is_err() {
                    return Ok(());
                }
                wake.request();
            }
        } else if let Some(data) = s.strip_prefix("42") {
            if let Ok(v) = serde_json::from_str::<Value>(data) {
                if tx.send(Event::Packet(v)).is_err() {
                    return Ok(());
                }
                wake.request();
            }
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn connection_refusal_distinguishes_limits_from_revocation() {
        assert!(super::temporary_refusal(
            r#"44{"message":"Rate limited: too many connections"}"#
        ));
        assert!(super::temporary_refusal(
            r#"44{"message":"Server error, try again"}"#
        ));
        for packet in [
            "41",
            "44",
            r#"44{"message":"Session expired"}"#,
            r#"44{"message":"Invalid token"}"#,
        ] {
            assert!(!super::temporary_refusal(packet));
        }
    }
    use super::*;
    #[test]
    fn only_the_live_screen_request_can_be_acknowledged() {
        let mut a = Acknowledgements::default();
        let start = |id: &str| json!({"code":"EXAMPLE1","streamId":id,"hasAudio":false});
        assert!(a
            .encode("screen-share-started", start("one"))
            .starts_with("421["));
        assert!(a.encode("voice-join", json!({})).starts_with("42["));
        a.encode("screen-share-stopped", start("one"));
        assert!(a.screen(r#"1[{"ok":true}]"#).is_none());
        a.encode("screen-share-started", start("two"));
        a.encode("screen-share-started", start("three"));
        assert!(a.screen(r#"2[{"ok":true}]"#).is_none());
        assert!(a.screen(r#"3[{"ok":"true"}]"#).unwrap().decision.is_err());
        a.encode("screen-share-started", start("four"));
        let reply = a.screen(r#"4[{"ok":true,"viewerIds":[]}]"#).unwrap();
        assert_eq!(reply.stream, "four");
        assert_eq!(reply.code, "EXAMPLE1");
        assert!(reply.decision.is_ok());
        assert!(a.screen(r#"4[{"ok":true}]"#).is_none());
        a.encode("screen-share-started", start("five"));
        assert!(a
            .screen(r#"5[{"ok":false,"error":"streams_disabled"}]"#)
            .unwrap()
            .decision
            .is_err());
        a.encode("screen-share-started", start("six"));
        a.encode("voice-leave", json!({"code":"EXAMPLE1"}));
        assert!(a.screen(r#"6[{"ok":true}]"#).is_none());
    }
    #[test]
    fn addresses() {
        assert_eq!(
            origin("Example.org:8443/").unwrap(),
            "https://example.org:8443"
        );
        for s in [
            "http://example.org",
            "https://user@example.org",
            "https://example.org/login",
            "file:///tmp",
            "",
        ] {
            assert!(origin(s).is_err())
        }
    }
}
