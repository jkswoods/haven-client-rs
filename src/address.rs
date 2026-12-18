//! Only origins are saved. Invites and message pointers live for a single navigation.
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig};
use url::{Host, Url};

#[derive(Debug, Clone)]
pub struct Destination {
    pub origin: String,
    link: Option<String>,
    pub insecure: bool,
}

fn virtual_host(url: &Url) -> bool {
    let name = url.host_str().unwrap_or_default().trim_end_matches('.');
    name.ends_with(".localhost")
        || name.is_empty()
        || matches!(url.host(), Some(Host::Domain(_)))
            && (name.len() > 253
                || name.split('.').any(|label| {
                    label.is_empty()
                        || label.len() > 63
                        || !label
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                }))
}

pub fn web_address(url: &Url) -> bool {
    matches!(url.scheme(), "https" | "http")
        && !virtual_host(url)
        && url.username().is_empty()
        && url.password().is_none()
        && url.port() != Some(0)
}

fn valid_message(value: &str) -> bool {
    value.len() <= 12
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.parse::<i32>().is_ok_and(|id| id > 0)
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(a)) => a.is_loopback(),
        Some(Host::Ipv6(a)) => a.is_loopback(),
        _ => false,
    }
}

impl Destination {
    pub fn parse(input: &str) -> Result<Self, String> {
        let text = input.trim();
        let bad = "Enter a valid Haven server address or invite link.";
        if text.is_empty()
            || text.len() > 2048
            || text.contains('\\')
            || text.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(bad.into());
        }
        let full = if text.contains("://") {
            text.to_owned()
        } else {
            format!("https://{text}")
        };
        let authority = full
            .split_once("://")
            .unwrap()
            .1
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default();
        if authority.is_empty() || authority.contains(['@', '%', '*']) || authority.ends_with(':') {
            return Err(bad.into());
        }
        let mut url = Url::parse(&full).map_err(|_| bad)?;
        if let Some(hash) = url.fragment() {
            // Haven mobile clients copy links as /#DEADBEEF/123.
            let pieces: Vec<_> = hash.trim_matches('/').split('/').collect();
            if url.query().is_some()
                || pieces.len() > 2
                || pieces[0].len() != 8
                || !pieces[0].bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(bad.into());
            }
            let mut query = format!("channel={}", pieces[0].to_ascii_lowercase());
            if let Some(message) = pieces.get(1) {
                if !valid_message(message) {
                    return Err(bad.into());
                }
                query.push_str("&message=");
                query.push_str(message);
            }
            url.set_fragment(None);
            url.set_query(Some(&query));
        }
        if !web_address(&url) {
            return Err("Use an HTTP or HTTPS address without a username or password.".into());
        }
        if !matches!(
            url.path(),
            "/" | "/app" | "/app/" | "/app.html" | "/index.html"
        ) {
            return Err("Use the server’s base address, without a page or file path.".into());
        }
        let mut keys = std::collections::HashSet::new();
        for (k, v) in url.query_pairs() {
            let allowed = match k.as_ref() {
                "invite" | "channel" => {
                    v.len() <= if k == "channel" { 64 } else { 128 }
                        && v.chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                }
                "message" => valid_message(&v),
                _ => false,
            };
            if !allowed || v.is_empty() || !keys.insert(k) {
                return Err(
                    "Only Haven invites and channel or message links are supported.".into(),
                );
            }
        }
        if keys.contains("message") && !keys.contains("channel") {
            return Err("A message link must include its channel.".into());
        }
        Ok(Self {
            origin: url.origin().ascii_serialization(),
            link: url.query().filter(|q| !q.is_empty()).map(str::to_owned),
            insecure: url.scheme() == "http" && !is_loopback(&url),
        })
    }

    pub fn page(&self, safe: bool) -> Url {
        let mut url = Url::parse(&format!("{}/app.html", self.origin)).expect("validated origin");
        url.set_query(self.link.as_deref());
        if safe {
            url.query_pairs_mut().append_pair("haven-safe-mode", "1");
        }
        url
    }

    pub fn is_loopback(&self) -> bool {
        Url::parse(&self.origin).is_ok_and(|url| is_loopback(&url))
    }

    pub fn has_link(&self) -> bool {
        self.link.is_some()
    }
}

// Strip controls, bidi overrides and directional isolates before displaying server-provided text.
pub fn clean(raw: &str, max: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
        .take(max).collect::<String>().trim().to_owned()
}

fn agent(local: bool) -> ureq::Agent {
    let mut config = ureq::Agent::config_builder();
    if local {
        config = config.proxy(None);
    }
    config
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(9)))
        .timeout_connect(Some(Duration::from_secs(5)))
        .max_redirects(0)
        .build()
        .new_agent()
}

pub fn probe(dest: &Destination) -> Result<String, String> {
    let mut response = agent(dest.is_loopback())
        .get(format!("{}/api/health", dest.origin))
        .header("Accept", "application/json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Tls(_) | ureq::Error::Rustls(_) => {
                "Couldn’t verify the secure connection. Check the server certificate and address."
                    .into()
            }
            ureq::Error::Timeout(_) => "The server took too long to respond. Try again.".into(),
            ureq::Error::StatusCode(code) => {
                format!("The server returned HTTP {code}. Check that this is a Haven server.")
            }
            _ => {
                "Couldn’t reach this server. Check the address, port and network connection.".into()
            }
        })?;
    if response.status().is_redirection() {
        return Err("This address redirects. Enter the final, trusted server address.".into());
    }
    let data = response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| "Couldn’t read the server response.")?;
    health(&data, &dest.origin)
}

fn health(data: &[u8], origin: &str) -> Result<String, String> {
    let invalid = "This address didn’t return a Haven health response.";
    let body: serde_json::Value = serde_json::from_slice(data).map_err(|_| invalid)?;
    if body["status"] != "online" {
        return Err(invalid.into());
    }
    let name = clean(body["name"].as_str().unwrap_or_default(), 60);
    Ok(if name.is_empty() {
        origin.split_once("://").unwrap().1.to_owned()
    } else {
        name
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalizes_addresses() {
        let a = Destination::parse("  CHAT.example:443/app.html ").unwrap();
        assert_eq!(a.origin, "https://chat.example");
        assert_eq!(a.page(false).as_str(), "https://chat.example/app.html");
        assert_eq!(
            Destination::parse("https://[::1]:4321/").unwrap().origin,
            "https://[::1]:4321"
        );
        assert!(
            !Destination::parse("http://127.0.0.1:8000")
                .unwrap()
                .insecure
        );
        assert!(Destination::parse("http://chat.example").unwrap().insecure);
    }
    #[test]
    fn saves_no_link_parameters() {
        let a = Destination::parse("https://chat.example/?invite=private-code").unwrap();
        assert_eq!(a.origin, "https://chat.example");
        assert_eq!(
            a.page(true).query().unwrap(),
            "invite=private-code&haven-safe-mode=1"
        );
        assert!(Destination::parse("chat.example/app?channel=abc&message=123").is_ok());
        let mobile = Destination::parse("https://chat.example/#ABC123DE/101").unwrap();
        assert_eq!(mobile.origin, "https://chat.example");
        assert_eq!(
            mobile.page(false).query().unwrap(),
            "channel=abc123de&message=101"
        );
    }
    #[test]
    fn rejects_unsafe_inputs() {
        for input in [
            "",
            "http://",
            "ftp://chat.example",
            "tauri://localhost",
            "https://tauri.localhost",
            "http://ipc.localhost./",
            "https://*.example",
            "https://(host).example",
            "https://{prefix}.example",
            "https://host..example",
            "http://foo.localhost",
            "https://foo..localhost.",
            "http://@chat.example",
            concat!("https://", "a:b", "@chat.example"),
            "javascript:alert(1)",
            "https://host/path",
            "host?token=x",
            "host?invite=one&invite=two",
            "host#secret",
            "host#12345678/bad",
            "host#12345678/0",
            "host#12345678/12345678999",
            "host#12345678/1/3",
            "host?channel=a#12345678",
            "host?channel=a&message=0",
            "host?message=10",
            "host?channel=%00",
            "host\\path",
            "host:0",
            "host\nname",
        ] {
            assert!(Destination::parse(input).is_err(), "accepted {input}");
        }
    }
    #[test]
    fn limits_untrusted_names() {
        assert_eq!(clean("  a\u{202e}b\r\n", 10), "ab");
        assert_eq!(
            health(
                br#"{"status":"online","name":"Test"}"#,
                "https://chat.example"
            )
            .unwrap(),
            "Test"
        );
        assert!(health(b"{}", "https://chat.example").is_err());
        assert!(health(b"<html>", "https://chat.example").is_err());
    }

    fn serve(response: Vec<u8>) -> (Destination, std::thread::JoinHandle<()>) {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = Destination::parse(&format!(
            "http://{}/?invite=transient",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let task = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&stream);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") && headers.len() < 8192 {
                if reader.read_line(&mut headers).unwrap() == 0 {
                    break;
                }
            }
            assert!(headers.starts_with("GET /api/health HTTP/1.1\r\n"));
            assert!(!headers.contains("transient"));
            assert!(!headers.to_lowercase().contains("authorization:"));
            let _ = stream.write_all(&response);
        });
        (address, task)
    }

    #[test]
    fn health_check_uses_no_invite_or_credentials() {
        let (dest,server)=serve(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"status\":\"online\",\"name\":\"Fixture\"}".to_vec());
        assert_eq!(probe(&dest).unwrap(), "Fixture");
        server.join().unwrap();
    }

    #[test]
    fn health_check_never_follows_redirects_or_accepts_oversized_responses() {
        let (dest,server)=serve(b"HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_vec());
        assert!(probe(&dest).unwrap_err().contains("redirect"));
        server.join().unwrap();
        let mut data=b"HTTP/1.1 200 OK\r\nContent-Length: 2097153\r\nConnection: close\r\n\r\n{\"status\":\"online\"}".to_vec();
        data.resize(data.len() + 2 * 1024 * 1024, b' ');
        let (dest, server) = serve(data);
        assert!(probe(&dest).is_err());
        server.join().unwrap();
    }
}
