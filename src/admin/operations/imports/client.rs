use super::*;
use crate::protocol;
use ring::rand::{SecureRandom, SystemRandom};
use std::{fs::File, io::Read, path::PathBuf};

pub(super) struct Export {
    pub name: String,
    pub size: u64,
    file: File,
    ext: &'static str,
}
impl Export {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let ext = match path
            .extension()
            .and_then(|v| v.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("json") => "json",
            Some("zip") => "zip",
            _ => return Err("Choose a JSON or ZIP export.".into()),
        };
        let file = File::open(&path).map_err(|_| "Could not open the export.")?;
        let meta = file
            .metadata()
            .map_err(|_| "Could not read the export size.")?;
        if !meta.is_file() || !(1..=500 * 1024 * 1024).contains(&meta.len()) {
            return Err("Choose a non-empty export up to 500 MB.".into());
        }
        Ok(Self {
            name: preview(&path.file_name().unwrap_or_default().to_string_lossy(), 90),
            file,
            ext,
            size: meta.len(),
        })
    }
    // Hold the original handle across confirmation. Stream the body, keeping
    // the original filename and absolute path off the wire.
    fn send(
        self,
        agent: &ureq::Agent,
        host: &str,
        auth: &str,
    ) -> Result<ureq::http::Response<ureq::Body>, String> {
        if self.file.metadata().map(|m| m.len()).ok() != Some(self.size) {
            return Err("The file changed. Choose it again.".into());
        }
        let mut nonce = [0; 16];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| "Upload unavailable.")?;
        let boundary = format!("----Haven{}", crate::dm::digest(&nonce));
        let start=format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"export.{}\"\r\nContent-Type: application/{}\r\n\r\n",self.ext,self.ext).into_bytes();
        let end = format!("\r\n--{boundary}--\r\n").into_bytes();
        let bytes = (start.len() + end.len()) as u64 + self.size;
        let body = std::io::Cursor::new(start)
            .chain(self.file.take(self.size))
            .chain(std::io::Cursor::new(end));
        agent
            .post(format!("{host}/api/import/discord/upload"))
            .header("Authorization", auth)
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .header("Content-Length", bytes.to_string())
            .send(ureq::SendBody::from_owned_reader(body))
            .map_err(|_| "Couldn’t confirm the upload. No import has been requested.".into())
    }
}
pub(super) enum Task {
    Upload(Export),
    Servers,
    Channels(String),
    Start(Stage, Value),
    Progress(Stage, String),
}
pub(super) fn identifier(v: &str) -> bool {
    v.len() == 32
        && v.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}
pub(super) fn discord(v: &str) -> bool {
    (15..=25).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit())
}
impl Task {
    pub fn send(self, host: &str, token: &str) -> Result<Value, String> {
        let origin = protocol::origin(host)?;
        if token.is_empty() {
            return Err("Sign in again to start an import.".into());
        }
        let root = format!("{origin}/api/import/discord");
        let client = protocol::http_for(Duration::from_secs(if matches!(self, Self::Upload(_)) {
            300
        } else {
            75
        }));
        let auth = Zeroizing::new(format!("Bearer {token}"));
        let post = |path: &str, body: Value| {
            client
                .post(format!("{root}/{path}"))
                .header("Authorization", auth.as_str())
                .send_json(body)
        };
        let mut response = match self {
            Self::Upload(file) => file.send(&client, &origin, &auth)?,
            other => match other {
                Self::Servers => post("connect", json!({"useFerry":true})),
                Self::Channels(id) if discord(&id) => {
                    post("guild-channels", json!({"useFerry":true,"guildId":id}))
                }
                Self::Start(stage, data) => post(stage.path(), data),
                Self::Progress(stage, id) if identifier(&id) => client
                    .get(format!("{root}/{}/{id}", stage.path()))
                    .header("Authorization", auth.as_str())
                    .call(),
                _ => return Err("Invalid import selection.".into()),
            }
            .map_err(|_| "No response. Check Haven before trying again.")?,
        };
        if !response.status().is_success() {
            return Err(format!(
                "Haven declined the request (HTTP {}).",
                response.status().as_u16()
            ));
        }
        let data: Value = response
            .body_mut()
            .with_config()
            .limit(4 * 1024 * 1024)
            .read_json()
            .map_err(|_| "Invalid import response.")?;
        if !data["error"].is_null() {
            return Err("Haven could not complete this step.".into());
        }
        Ok(data)
    }
}
