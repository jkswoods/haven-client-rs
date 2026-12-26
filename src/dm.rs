//! Native implementation of Haven's direct-message protocol (e2e.js).
//! Private keys and unwrapped messages stay in the owning account's session.
//! Neither a failed restore nor a timeout authorises replacing an identity.
use crate::widgets::EditMenu as _;
mod group;
mod membership;
mod panel;
pub(crate) use panel::Floating;
mod recovery;
pub(crate) use membership::Groups as GroupMenus;
pub(crate) use recovery::Rewrap;
mod signed;
use crate::{
    configuration, eg, flag, s,
    theme::{bold, Palette},
    widgets, App,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use p256::{ecdh::diffie_hellman, elliptic_curve::sec1::ToSec1Point, PublicKey, SecretKey};
use ring::{
    aead, hkdf, pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256, Sha512};
use std::{
    collections::HashMap,
    fs,
    num::NonZeroU32,
    path::PathBuf,
    sync::{
        mpsc::{self, Receiver},
        Arc,
    },
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

type Secret = Zeroizing<[u8; 32]>;
type Pass = Zeroizing<String>;
type Result<T> = std::result::Result<T, &'static str>;
const LOCKED: &str =
    "Unable to unlock the backup. Try the password or DM passphrase used to create it.";
const INVALID: &str = "Haven returned an invalid encryption key.";
const INTEGRITY: &str = "This message could not be authenticated with the current keys.";

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "System randomness unavailable.")?;
    Ok(bytes)
}
fn derive(password: &str, salt: &[u8], rounds: u32) -> Secret {
    let mut bytes = Secret::default();
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(rounds).unwrap(),
        salt,
        password.as_bytes(),
        bytes.as_mut(),
    );
    bytes
}
fn wrapping(password: Pass) -> Pass {
    use std::fmt::Write;
    let key = derive(&password, b"haven-e2e-wrapping-v3", 210_000);
    let mut encoded = Pass::new(String::with_capacity(64));
    for b in key.iter() {
        let _ = write!(encoded, "{b:02x}");
    }
    encoded
}
fn aes(raw: &[u8]) -> Result<aead::LessSafeKey> {
    aead::UnboundKey::new(&aead::AES_256_GCM, raw)
        .map(aead::LessSafeKey::new)
        .map_err(|_| INVALID)
}
fn seal(key: &[u8], input: &[u8]) -> Result<Vec<u8>> {
    seal_aad(key, input, &[])
}
fn seal_aad(key: &[u8], input: &[u8], context: &[u8]) -> Result<Vec<u8>> {
    let iv = random::<12>()?;
    let mut out = Vec::with_capacity(12 + input.len() + 16);
    out.extend_from_slice(&iv);
    let mut body = input.to_vec();
    aes(key)?
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(iv),
            aead::Aad::from(context),
            &mut body,
        )
        .map_err(|_| "Message encryption failed.")?;
    out.extend_from_slice(&body);
    Ok(out)
}
fn open(key: &[u8], blob: &[u8]) -> Result<Vec<u8>> {
    open_aad(key, blob, &[])
}
fn open_aad(key: &[u8], blob: &[u8], context: &[u8]) -> Result<Vec<u8>> {
    if blob.len() < 28 {
        return Err(INTEGRITY);
    }
    let iv = blob[..12].try_into().map_err(|_| INTEGRITY)?;
    let mut buf = blob[12..].to_vec();
    let len = aes(key)?
        .open_in_place(
            aead::Nonce::assume_unique_for_key(iv),
            aead::Aad::from(context),
            &mut buf,
        )
        .map_err(|_| INTEGRITY)?
        .len();
    buf.truncate(len);
    Ok(buf)
}
fn public(jwk: &Value) -> Result<PublicKey> {
    if jwk["kty"] != "EC" || jwk["crv"] != "P-256" {
        return Err(INVALID);
    }
    let mut bytes = [0; 65];
    bytes[0] = 4;
    for (n, field) in ["x", "y"].iter().enumerate() {
        let data = URL_SAFE_NO_PAD.decode(s(jwk, field)).map_err(|_| INVALID)?;
        if data.len() != 32 {
            return Err(INVALID);
        }
        bytes[n * 32 + 1..n * 32 + 33].copy_from_slice(&data);
    }
    PublicKey::from_sec1_bytes(&bytes).map_err(|_| INVALID)
}
fn jwk(key: &PublicKey) -> Value {
    let p = key.to_sec1_point(false);
    json!({"kty":"EC","crv":"P-256","x":URL_SAFE_NO_PAD.encode(p.x().unwrap()),"y":URL_SAFE_NO_PAD.encode(p.y().unwrap())})
}
pub fn digest(input: &[u8]) -> String {
    Sha256::digest(input)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn fingerprint(pk: &PublicKey) -> String {
    digest(pk.to_sec1_point(false).as_bytes())
}
fn safety(a: &PublicKey, b: &PublicKey) -> String {
    let mut values = [jwk(a), jwk(b)];
    values.sort_by(|a, b| s(a, "x").cmp(s(b, "x")));
    let mut hash = Sha512::new();
    for v in values {
        hash.update(format!(
            r#"{{"kty":"EC","crv":"P-256","x":"{}","y":"{}"}}"#,
            s(&v, "x"),
            s(&v, "y")
        ));
    }
    hash.finalize()[..48]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| format!("{:05}", u32::from_be_bytes(*v) % 100_000))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone)]
pub struct Cipher(Arc<Secret>, Option<u32>);
impl Cipher {
    fn pair(local: &SecretKey, peer: &PublicKey) -> Result<Self> {
        let secret = diffie_hellman(local.to_nonzero_scalar(), peer.as_affine());
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, b"haven-e2e-dm-v1")
            .extract(secret.raw_secret_bytes());
        let mut key = Secret::default();
        prk.expand(&[b"aes-gcm-key"], hkdf::HKDF_SHA256)
            .map_err(|_| INVALID)?
            .fill(key.as_mut())
            .map_err(|_| INVALID)?;
        Ok(Self(Arc::new(key), None))
    }
    pub fn id(&self) -> [u8; 32] {
        Sha256::digest(self.0.as_slice()).into()
    }
    pub fn seal(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        let blob = seal(&**self.0, bytes)?;
        if let Some(epoch) = self.1 {
            let mut result = Vec::with_capacity(5 + blob.len());
            result.push(b'G');
            result.extend_from_slice(&epoch.to_be_bytes());
            result.extend_from_slice(&blob);
            return Ok(result);
        }
        Ok(blob)
    }
    pub fn open(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        let data = if let Some(epoch) = self.1 {
            bytes
                .strip_prefix(b"G")
                .and_then(|b| b.strip_prefix(&epoch.to_be_bytes()))
                .ok_or(INTEGRITY)?
        } else {
            bytes
        };
        open(&**self.0, data)
    }
    pub fn encrypt(&self, text: &str) -> Result<String> {
        let data = self.seal(text.as_bytes())?;
        Ok(
            json!({"v":2,"iv":STANDARD.encode(&data[..12]),"ct":STANDARD.encode(&data[12..])})
                .to_string(),
        )
    }
    pub(crate) fn bot_form(&self, raw: &str) -> Option<Value> {
        if raw.len() > 128 * 1024 {
            return None;
        }
        let clear = self.decrypt(&envelope(raw)?).ok()?;
        serde_json::from_str(&clear).ok()
    }
    fn decrypt(&self, v: &Value) -> Result<String> {
        if !matches!(v["v"].as_i64(), Some(1 | 2)) {
            return Err(INTEGRITY);
        }
        let mut blob = STANDARD.decode(s(v, "iv")).map_err(|_| INTEGRITY)?;
        if blob.len() != 12 {
            return Err(INTEGRITY);
        }
        STANDARD
            .decode_vec(s(v, "ct"), &mut blob)
            .map_err(|_| INTEGRITY)?;
        String::from_utf8(self.open(&blob)?).map_err(|_| INTEGRITY)
    }
}

fn restore(pass: &str, data: &Value) -> Result<SecretKey> {
    let decode = |field: &str| {
        let value = s(data, field);
        if value.is_empty() || value.len() > 4096 {
            return Err(INVALID);
        }
        STANDARD.decode(value).map_err(|_| INVALID)
    };
    let salt = decode("salt")?;
    let blob = decode("encryptedKey")?;
    if !(16..=96).contains(&salt.len()) {
        return Err(INVALID);
    }
    let key = derive(pass, &salt, 600_000);
    let plain = Zeroizing::new(open(key.as_ref(), &blob).map_err(|_| LOCKED)?);
    let secret = import_private(&plain)?;
    if (data["hasPublicKey"] == true || !data["publicKey"].is_null())
        && public(&data["publicKey"])? != secret.public_key()
    {
        return Err("This backup does not match the account's current public key. Check your original device.");
    }
    Ok(secret)
}
fn import_private(plain: &[u8]) -> Result<SecretKey> {
    let mut pair: Value = serde_json::from_slice(plain).map_err(|_| INVALID)?;
    let d = match pair["d"].take() {
        Value::String(v) => Pass::new(v),
        _ => return Err(INVALID),
    };
    let private = Zeroizing::new(URL_SAFE_NO_PAD.decode(d.as_bytes()).map_err(|_| INVALID)?);
    let secret = SecretKey::from_slice(&private).map_err(|_| INVALID)?;
    if secret.public_key() != public(&pair)? {
        return Err(INVALID);
    }
    Ok(secret)
}
fn export_private(secret: &SecretKey, ops: Value) -> Pass {
    let mut value = jwk(&secret.public_key());
    value["ext"] = json!(true);
    value["key_ops"] = ops;
    let mut raw = secret.to_bytes();
    value["d"] = Value::String(URL_SAFE_NO_PAD.encode(raw));
    raw.zeroize();
    let bytes = Zeroizing::new(value.to_string());
    if let Value::String(d) = &mut value["d"] {
        d.zeroize()
    }
    bytes
}
fn backup(pass: &str, secret: &SecretKey) -> Result<Value> {
    let salt = random::<32>()?;
    let bytes = export_private(secret, json!(["deriveKey", "deriveBits"]));
    let wrapped = seal(derive(pass, &salt, 600_000).as_ref(), bytes.as_bytes())?;
    Ok(json!({"encryptedKey":STANDARD.encode(wrapped),"salt":STANDARD.encode(salt)}))
}
fn envelope(input: &str) -> Option<Value> {
    if !input.trim_start().starts_with('{') {
        return None;
    }
    let v = serde_json::from_str::<Value>(input).ok()?;
    (v.get("ct").is_some() && (v.get("iv").is_some() || v.get("v").is_some())
        || v.get("ciphertext").is_some())
    .then_some(v)
}
/// Discard local verification flags at the wire boundary, including nested replies.
/// A group membership notice can only select a fixed client-authored caption.
pub fn incoming(m: &mut Value, group: bool) {
    let Some(row) = m.as_object_mut() else { return };
    for name in [
        "_unchecked_preview",
        "_opened",
        "_bot_parts",
        "_epoch",
        "_signed_required",
        "_unverified",
        "_group_notice",
    ] {
        row.remove(name);
    }
    if group {
        if m["type"] == "notice" {
            let info = serde_json::from_str::<Value>(s(m, "content"))
                .ok()
                .unwrap_or_default();
            let caption = match s(&info, "event") {
                "invited" => "Invited people to the group.",
                "joined" => "Joined the group.",
                "left" => "Left the group.",
                "removed" => "Removed a member from the group.",
                _ => "Group membership changed.",
            };
            m["content"] = json!(caption);
            m["_group_notice"] = json!(true);
            m["replyContext"] = Value::Null;
        } else {
            m["_signed_required"] = json!(true);
        }
    }
    if let Some(reply) = m.get_mut("replyContext").filter(|r| r.is_object()) {
        reply["replyContext"] = Value::Null;
        incoming(reply, group);
    }
}
pub fn protected(m: &Value) -> bool {
    let text = s(m, "content");
    !flag(m, "_opened")
        && (flag(m, "_signed_required")
            || envelope(text).is_some()
            || flag(m, "encrypted")
            || ["e2e:", "ENC:", "[E2E", "E2E"]
                .iter()
                .any(|v| text.starts_with(v)))
}
pub fn readable(m: &Value) -> &str {
    if flag(m, "_unverified") {
        "Couldn’t verify this message"
    } else if protected(m) {
        "Encrypted message · locked"
    } else {
        s(m, "content")
    }
}
fn reveal(m: &mut Value, key: &Cipher) {
    if let Some(v) = (!flag(m, "_opened"))
        .then(|| envelope(s(m, "content")))
        .flatten()
    {
        if let Ok(text) = key.decrypt(&v) {
            m["content"] = Value::String(text);
            m["_opened"] = json!(true);
            crate::bots::unpack(m);
        }
    }
    if let Some(reply) = m.get_mut("replyContext").filter(|r| r.is_object()) {
        reveal(reply, key)
    }
}

enum Operation {
    Pass(Pass),
    Restored(SecretKey),
    Fresh(SecretKey, Value),
}
#[derive(Default)]
pub struct Identity {
    own: i64,
    groups: group::Groups,
    pins: HashMap<i64, String>,
    path: PathBuf,
    local: Option<SecretKey>,
    peers: HashMap<i64, PublicKey>,
    pending: HashMap<i64, PublicKey>,
    pairs: HashMap<i64, Cipher>,
    pass: Option<Pass>,
    backup: Option<Value>,
    receiving: Option<Receiver<Result<Operation>>>,
    outstanding: Option<Instant>,
    creating: Option<(SecretKey, Value)>,
    publishing: Option<SecretKey>,
    separate: bool,
    input: String,
    notice: String,
    pub open: bool,
    pub target: Option<i64>,
    pub dirty: bool,
}
impl Drop for Identity {
    fn drop(&mut self) {
        self.input.zeroize()
    }
}
impl Identity {
    #[cfg(test)]
    pub(crate) fn install_test_pair(&mut self, id: i64) -> Cipher {
        use tests::generate;
        let peer = generate().public_key();
        self.pins.insert(id, fingerprint(&peer));
        self.ready(generate());
        self.peer(id, peer, false);
        self.pairs[&id].clone()
    }
    pub fn working(&self) -> bool {
        self.receiving.is_some()
    }
    pub fn derive(&mut self, password: String) {
        self.work(move || Ok(Operation::Pass(wrapping(Pass::new(password)))))
    }
    fn work(&mut self, job: impl FnOnce() -> Result<Operation> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.receiving = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
    }
    fn load(&mut self, host: &str, user: &Value) {
        self.own = user["id"].as_i64().unwrap_or_default();
        self.separate = flag(user, "e2ePassphrase");
        self.path = configuration().join("profiles").join(format!(
            "{}-trust.json",
            digest(format!("{host}\0{}", self.own).as_bytes())
        ));
        self.pins = fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        self.outstanding = Some(Instant::now());
    }
    fn enroll(&mut self) {
        if !self.known_empty()
            || self.local.is_some()
            || self.separate
            || self.receiving.is_some()
            || self.creating.is_some()
            || self.publishing.is_some()
        {
            return;
        }
        if let Some(pass) = self.pass.take() {
            self.work(move || {
                let bytes = Zeroizing::new(random::<32>()?);
                let secret = SecretKey::from_slice(&*bytes).map_err(|_| INVALID)?;
                let blob = backup(&pass, &secret)?;
                Ok(Operation::Fresh(secret, blob))
            })
        }
    }
    #[cfg(test)]
    pub fn fixture_key(&mut self) -> bool {
        if self.local.is_some() {
            return true;
        }
        self.enroll();
        false
    }
    fn known_empty(&self) -> bool {
        self.backup.as_ref().is_some_and(|v| {
            v["state"] == "empty"
                && v["hasPublicKey"] == false
                && v["publicKey"].is_null()
                && v["encryptedKey"].is_null()
                && v["salt"].is_null()
        })
    }
    fn start_restore(&mut self) {
        if self.local.is_some() || self.receiving.is_some() || self.separate {
            return;
        }
        let Some(data) = &self.backup else { return };
        if data["state"] == "present" || data["encryptedKey"].is_string() && data["state"].is_null()
        {
            let Some(pass) = self.pass.take() else { return };
            let data = data.clone();
            self.work(move || restore(&pass, &data).map(Operation::Restored));
        } else if !self.known_empty() {
            self.notice = if data["hasPublicKey"] == true {
                "No key backup is available. Sign in on the original device to sync your keys."
                    .into()
            } else {
                "The server could not confirm your encryption backup. Try again.".into()
            };
        }
    }
    fn ready(&mut self, key: SecretKey) {
        self.pass = None;
        self.input.zeroize();
        self.notice.clear();
        self.outstanding = None;
        self.creating = None;
        self.publishing = None;
        self.peers.insert(self.own, key.public_key());
        self.pairs.clear();
        self.local = Some(key);
        self.dirty = true;
        for (peer, pk) in self.peers.clone() {
            self.peer(peer, pk, false);
        }
    }
    fn peer(&mut self, id: i64, pk: PublicKey, accept: bool) {
        if id == self.own && self.local.as_ref().is_some_and(|k| k.public_key() != pk) {
            self.local = None;
            self.groups = Default::default();
            self.pairs.clear();
            self.notice = "This account’s encryption key has changed. Sign in again.".into();
            return;
        }
        if id <= 0 {
            return;
        }
        let hash = fingerprint(&pk);
        if !accept && self.pins.get(&id).is_some_and(|v| v != &hash) {
            self.pending.insert(id, pk);
            self.peers.remove(&id);
            self.pairs.remove(&id);
            self.dirty = true;
            return;
        }
        self.pending.remove(&id);
        self.peers.insert(id, pk);
        let Some(local) = &self.local else { return };
        if id != self.own && self.pins.get(&id) != Some(&hash) {
            self.pins.insert(id, hash);
            if let Some(dir) = self.path.parent() {
                let saved = fs::create_dir_all(dir).and_then(|_| {
                    fs::write(
                        &self.path,
                        serde_json::to_vec(&self.pins).unwrap_or_default(),
                    )
                });
                if saved.is_err() {
                    self.notice = "Could not remember this contact's key locally.".into()
                }
            }
        }
        if let Ok(key) = Cipher::pair(local, &pk) {
            self.pairs.insert(id, key);
            self.dirty = true;
        }
    }
    pub fn cipher(&self, ch: &Value) -> Option<&Cipher> {
        if flag(ch, "is_group") {
            return self.groups.sending(ch);
        }
        if !flag(ch, "is_dm") {
            return None;
        }
        self.pairs.get(&ch["dm_target"]["id"].as_i64()?)
    }
    pub fn file_key(&self, ch: &Value, epoch: Option<u32>) -> Option<&Cipher> {
        if flag(ch, "is_group") {
            self.groups.history(ch, epoch?)
        } else {
            self.cipher(ch)
        }
    }
    pub fn reason(&self, ch: &Value) -> &str {
        if self.local.is_some() && flag(ch, "is_group") {
            return self.groups.reason();
        }
        if self
            .pending
            .contains_key(&ch["dm_target"]["id"].as_i64().unwrap_or_default())
        {
            return "This contact’s key changed. Verify it before continuing.";
        }
        if !self.notice.is_empty() {
            return &self.notice;
        }
        if self.receiving.is_some() || self.outstanding.is_some() {
            return "Checking encryption keys…";
        }
        if self.local.is_some() {
            return "Waiting for the other person’s encryption key.";
        }
        if self.known_empty() {
            return "Set up encrypted messages to start chatting.";
        }
        "Unlock your encrypted messages."
    }
    pub fn show(&mut self, ch: &Value) {
        self.open = true;
        self.target = if flag(ch, "is_group") {
            None
        } else {
            ch["dm_target"]["id"].as_i64()
        };
    }
}

impl App {
    pub fn request_partner(&mut self) {
        self.request_group();
        if flag(&self.active, "is_dm") && !flag(&self.active, "is_group") {
            if let Some(id) = self.active["dm_target"]["id"].as_i64() {
                if id != self.dm.own {
                    self.dm.pairs.remove(&id);
                    self.dm.peers.remove(&id);
                    self.emit("get-public-key", json!({"userId":id}));
                }
                self.dm.dirty = true;
            }
        }
    }
    pub fn crypt_packet(&mut self, event: &str, v: &Value) {
        if self.guest() && event != "session-info" {
            return;
        }
        self.group_packet(event, v);
        match event {
            "session-info" => {
                if let Some(info) = v.as_object() {
                    for (k, value) in info {
                        self.identity[k] = value.clone();
                    }
                }
                self.dm.separate = flag(&self.identity, "e2ePassphrase");
            }
            "channels-list" if !self.connected => {
                self.dm.load(&self.host, &self.identity);
                self.emit("get-encrypted-key", json!({}));
            }
            "encrypted-key-result"
                if self.dm.local.is_none()
                    && self.dm.creating.is_none()
                    && self.dm.publishing.is_none() =>
            {
                self.dm.outstanding = None;
                self.dm.backup = Some(v.clone());
                self.dm.start_restore();
            }
            "public-key-result" => {
                if let Some(id) = v["userId"].as_i64() {
                    if let Ok(key) = public(&v["jwk"]) {
                        self.dm.peer(id, key, false)
                    } else if id != self.dm.own {
                        self.dm.pairs.remove(&id);
                        self.dm.peers.remove(&id);
                    }
                }
            }
            "public-key-conflict" => {
                self.dm.creating = None;
                self.dm.publishing = None;
                self.dm.outstanding = None;
                self.dm.notice =
                    "Another device already registered a key. Reload your backup.".into();
                self.dm.backup = None;
            }
            "public-key-published" => {
                if let Some((key, encrypted)) = self.dm.creating.take() {
                    self.dm.publishing = Some(key);
                    self.dm.outstanding = Some(Instant::now());
                    self.emit("store-encrypted-key", encrypted)
                }
            }
            "encrypted-key-stored" => {
                if let Some(k) = self.dm.publishing.take() {
                    self.dm.ready(k);
                    self.emit("get-encrypted-key", json!({}));
                }
            }
            _ => {}
        }
    }
    pub fn unlock_messages(&mut self) {
        if self
            .dm
            .outstanding
            .is_some_and(|t| t.elapsed() > Duration::from_secs(15))
        {
            self.dm.outstanding = None;
            self.dm.notice = "No reply from Haven. Reload your key backup.".into();
        }
        if let Some(result) = self.dm.receiving.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.dm.receiving = None;
            match result {
                Ok(Operation::Pass(pass)) => {
                    self.dm.pass = Some(pass);
                    self.dm.start_restore();
                }
                Ok(Operation::Restored(key)) => self.dm.ready(key),
                Ok(Operation::Fresh(key, backup)) => {
                    if self.dm.known_empty() {
                        let pubkey = jwk(&key.public_key());
                        self.dm.creating = Some((key, backup));
                        self.dm.outstanding = Some(Instant::now());
                        self.emit("publish-public-key", json!({"jwk":pubkey}));
                    }
                }
                Err(e) => self.dm.notice = e.into(),
            }
        }
        self.prepare_group();
        if !self.dm.dirty {
            return;
        }
        self.dm.dirty = false;
        self.media.shared_media_changed();
        self.feed.changed();
        if flag(&self.active, "is_group") {
            self.reveal_group();
        } else if let Some(k) = self.dm.cipher(&self.active) {
            for m in self
                .messages
                .iter_mut()
                .chain(self.nav.pins.iter_mut().flatten())
            {
                if !crate::messages::burn_hidden(m, &self.identity["id"]) {
                    reveal(m, k);
                }
            }
        }
    }
    pub fn protect(&self, body: &mut Value) -> Result<()> {
        self.protect_in(&self.active, body)
    }
    fn protect_in(&self, ch: &Value, body: &mut Value) -> Result<()> {
        if !flag(ch, "is_dm") {
            return if flag(ch, "is_group") {
                Err(INTEGRITY)
            } else {
                Ok(())
            };
        }
        if body.get("code").or_else(|| body.get("channelCode")) != Some(&ch["code"]) {
            return Err("The conversation changed.");
        }
        let k = self
            .dm
            .cipher(ch)
            .ok_or("The direct message needs an encryption key.")?;
        let text = s(body, "content");
        body["content"] = Value::String(if flag(ch, "is_group") {
            self.dm.groups.encrypt(ch, self.dm.own, text)?
        } else {
            k.encrypt(text)?
        });
        body["encrypted"] = json!(true);
        Ok(())
    }
    pub fn encryption_dialog(&mut self, ctx: &eg::Context, p: Palette) {
        if !self.dm.open {
            return;
        }
        let mut close = false;
        let mut refresh = false;
        let mut choice = None;
        let group = flag(&self.active, "is_group");
        let me = &mut self.dm;
        let modal=eg::Modal::new("keys".into()).frame(widgets::panel(p)).show(ctx,|ui|{
            ui.set_width(404f32.min(ctx.content_rect().width()-78.));
            ui.label(bold("Encrypted messages",22.));
            ui.add_space(6.);
            if let Some(local)=me.local.as_ref(){
                ui.colored_label(p.success,"Your encryption key is unlocked on this device.");
                if let Some(id)=me.target{
                    if let Some(peer)=me.pending.get(&id).or_else(||me.peers.get(&id)).copied(){
                        let changed=me.pending.contains_key(&id);
                        if changed{ui.colored_label(p.danger,"This contact’s key changed. Sending is paused.");}
                        ui.label("Compare these numbers with your contact on a trusted call or in person.");
                        let code=safety(&local.public_key(),&peer);
                        widgets::dim(p).show(ui,|ui|{ui.add(eg::Label::new(eg::RichText::new(&code).monospace().size(16.)).wrap().selectable(true));});
                        if ui.button("Copy verification code").clicked(){ctx.copy_text(code)}
                        if changed&&ui.button("I verified this new key").clicked(){me.peer(id,peer,true);close=true;}
                    }else{ui.label("Your contact needs to set up encrypted messages.");}
                }
                if !me.notice.is_empty(){ui.colored_label(p.danger,&me.notice);}
                if me.target.is_none(){
                    choice=me.group_panel(ui,p,group);
                }
            }else if me.receiving.is_some()||me.outstanding.is_some(){
                ui.horizontal(|ui|{ui.spinner();ui.label("Unlocking messages…");});
            }else{
                if !me.notice.is_empty(){ui.colored_label(p.danger,&me.notice);}
                if me.known_empty()&&me.pass.is_some()&&me.creating.is_none()&&me.publishing.is_none()&&!me.separate{
                    ui.label("This account has no encryption keys yet. Create a key and store its password-protected backup on your Haven server.");
                    if ui.button("Set up encrypted messages").clicked(){
                        me.enroll();
                    }
                }else if me.backup.as_ref().is_some_and(|v|v["encryptedKey"].is_string()){
                    ui.label("Use your separate DM passphrase or the original account password. It stays on this device.");
                    let field=ui.secret(eg::TextEdit::singleline(&mut me.input).password(true).hint_text("Passphrase").desired_width(ui.available_width()).margin(10));
                    if ui.add_enabled(!me.input.is_empty(),eg::Button::new("Unlock messages")).clicked()||!me.input.is_empty()&&field.lost_focus()&&ui.input(|i|i.key_pressed(eg::Key::Enter)){
                        me.separate=false;
                        me.notice.clear();
                        let input=std::mem::take(&mut me.input);
                        me.derive(input);
                    }
                }
            }
            ui.add_space(7.);
            ui.horizontal(|ui|{
                if ui.button("Done").clicked(){close=true}
                if me.receiving.is_none()&&me.outstanding.is_none()&&ui.button("Refresh keys").clicked(){refresh=true}
            });
        });
        if let Some(c) = choice {
            if let Err(e) = self.group_action(c) {
                self.dm.notice = e.into();
            }
        }
        if close || modal.should_close() {
            self.dm.open = false;
            self.dm.input.zeroize();
        }
        if refresh {
            if self.dm.local.is_none() {
                self.dm.outstanding = Some(Instant::now());
                self.dm.creating = None;
                self.dm.publishing = None;
                self.emit("get-encrypted-key", json!({}));
            }
            if self.dm.local.is_some() {
                let _ = self.group_action(group::Choice::Refresh);
            } else {
                self.request_partner();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn generate() -> SecretKey {
        SecretKey::from_slice(&random::<32>().unwrap()).unwrap()
    }
    #[test]
    fn dm_sender_recipient_self_and_integrity() {
        let a = generate();
        let b = generate();
        let c = generate();
        let left = Cipher::pair(&a, &b.public_key()).unwrap();
        let right = Cipher::pair(&b, &a.public_key()).unwrap();
        let outsider = Cipher::pair(&c, &a.public_key()).unwrap();
        let msg = "Tomorrow — 8pm? 🎷";
        let v = envelope(&left.encrypt(msg).unwrap()).unwrap();
        assert_eq!(right.decrypt(&v).unwrap(), msg);
        assert!(outsider.decrypt(&v).is_err());
        let mut tampered = left.seal(b"photo").unwrap();
        tampered[12] ^= 1;
        assert!(right.open(&tampered).is_err());
        assert!(right.open(&[0; 11]).is_err());
        let key = Cipher::pair(&a, &a.public_key()).unwrap();
        assert_eq!(
            key.decrypt(&envelope(&key.encrypt(msg).unwrap()).unwrap())
                .unwrap(),
            msg
        );
        assert_eq!(
            safety(&a.public_key(), &b.public_key()),
            safety(&b.public_key(), &a.public_key())
        );
        let mut m = json!({"content":v.to_string(),"replyContext":{"content":v.to_string()}});
        assert!(!readable(&m).contains("ct\""));
        reveal(&mut m, &right);
        assert_eq!(readable(&m), msg);
        assert_eq!(readable(&m["replyContext"]), msg);
        assert!(protected(
            &json!({"content":"{\"v\":3,\"iv\":\"test\",\"ct\":\"hidden\"}"})
        ));
    }
    #[test]
    fn media_browser_only_opens_an_encrypted_photo_with_the_conversation_key() {
        let mut app = App {
            active: json!({"code":"one","is_dm":1,"dm_target":{"id":2}}),
            ..Default::default()
        };
        let peer = generate().public_key();
        app.dm.pins.insert(2, fingerprint(&peer));
        app.dm.ready(generate());
        app.dm.peer(2, peer, false);
        let mut message = json!({"id":6, "code":"one",
            "content":"e2e-img:image/png:/uploads/example.bin\nhttps://example.org/dont-fetch.png"});
        app.protect(&mut message).unwrap();
        app.messages.push(message);
        let click = Some((6, "/uploads/example.bin"));
        assert!(!app.browse_shared_media(click));
        reveal(&mut app.messages[0], app.dm.cipher(&app.active).unwrap());
        assert!(app.browse_shared_media(click));
        assert!(!app.browse_shared_media(Some((6, "https://example.org/dont-fetch.png"))));
        app.dm.pairs.clear();
        assert!(!app.browse_shared_media(click));
    }
    #[test]
    fn refuses_missing_and_changed_keys() {
        let mut app = App {
            active: json!({"code":"one","is_dm":1,"dm_target":{"id":2}}),
            ..Default::default()
        };
        let mut payload = json!({"code":"one","content":"private"});
        assert!(app.protect(&mut payload).is_err());
        assert!(!app.can_post());
        let b = generate().public_key();
        app.dm.pins.insert(2, fingerprint(&b));
        app.dm.ready(generate());
        app.dm.peer(2, b, false);
        assert!(app.can_post());
        app.protect(&mut payload).unwrap();
        assert_eq!(payload["encrypted"], true);
        assert!(!payload.to_string().contains("private"));
        app.dm.peer(2, generate().public_key(), false);
        assert!(!app.can_post());
        assert!(app.dm.pending.contains_key(&2));
        for backup in [
            json!({"state":"error"}),
            json!({"state":"empty","hasPublicKey":true}),
            json!({"state":"unknown"}),
        ] {
            app.dm.backup = Some(backup);
            assert!(!app.dm.known_empty())
        }
    }
    #[test]
    fn server_cannot_mark_messages_as_verified() {
        let mut app = App::default();
        app.select(json!({"is_dm":1,"is_group":1,"code":"room","id":4}));
        let fake = json!({"id":3,"user_id":2,"_opened":true,"_epoch":1,"content":"spoofed","replyContext":{"content":"also spoofed","_opened":true}});
        app.packet(
            "message-history",
            &json!({"channelCode":"room","messages":[fake]}),
        );
        app.unlock_messages();
        let m = &app.messages[0];
        assert!(protected(m) && protected(&m["replyContext"]));
        assert!(!readable(m).contains("spoofed"));
        assert!(m["_epoch"].is_null());
        let mut notice = json!({"type":"notice","content":"spoofed","_opened":true});
        incoming(&mut notice, true);
        assert_eq!(readable(&notice), "Group membership changed.");
    }
    #[test]
    fn wrong_password_preserves_identity() {
        let key = generate();
        let pass = wrapping(Pass::new("temporary test passphrase".to_string()));
        let mut blob = backup(&pass, &key).unwrap();
        blob["publicKey"] = jwk(&key.public_key());
        assert_eq!(
            restore(&pass, &blob).unwrap().public_key(),
            key.public_key()
        );
        assert!(restore("bad", &blob).is_err());
        blob["publicKey"] = jwk(&generate().public_key());
        assert!(restore(&pass, &blob).is_err());
    }
    #[test]
    #[ignore = "needs Node.js and HAVEN_E2E_JS pointing to a trusted Haven public/js/e2e.js"]
    fn webcrypto_interop() {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let mut child = Command::new("node")
            .arg("-e")
            .arg(include_str!("../tests/webcrypto.cjs"))
            .arg(std::env::var("HAVEN_E2E_JS").unwrap())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let secret = generate();
        let password = "disposable interop 📬";
        let pass = wrapping(Pass::new(password.to_string()));
        let signer = generate();
        let member = signed::Member {
            ecdh: secret.public_key(),
            signing: signer.public_key(),
        };
        let members = signed::Roster::from([(7, member)]);
        let publication = signed::Epoch::publish(91, 3, 7, &secret, &signer, &members).unwrap();
        let mut row = publication.clone();
        row["publishedBy"] = json!(7);
        row["wrappedKey"] = row["keys"][0]["wrappedKey"].clone();
        let key = signed::Epoch::receive(91, &secret, &member.ecdh, members.clone(), &row).unwrap();
        let message = key
            .encrypt(91, 7, &signer, None, "Signed in Rust 📦")
            .unwrap();
        let group = json!({"backup":signed::signing_backup(&secret,&signer).unwrap(),"publication":publication,"envelope":message});
        let input = json!({"wrapped":backup(&pass,&secret).unwrap(),"password":password,"publicKey":jwk(&secret.public_key()),"group":group});
        writeln!(child.stdin.take().unwrap(), "{input}").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        let key =
            signed::Epoch::receive(91, &secret, &member.ecdh, members, &data["statement"]).unwrap();
        assert_eq!(
            data["reply"]["prev"],
            STANDARD.encode(Sha256::digest(message.as_bytes()))
        );
        assert_eq!(
            key.decrypt(91, 7, &data["reply"]).unwrap(),
            "Signed in Haven ✉️"
        );
        let restored = restore(&pass, &data["backup"]).unwrap();
        let cipher = Cipher::pair(&secret, &restored.public_key()).unwrap();
        assert_eq!(
            cipher
                .decrypt(&envelope(s(&data, "text")).unwrap())
                .unwrap(),
            "Haven ↔ Rust 🎯"
        );
        assert_eq!(
            cipher
                .open(&STANDARD.decode(s(&data, "bytes")).unwrap())
                .unwrap(),
            b"image bytes"
        );
        assert_eq!(
            safety(&secret.public_key(), &restored.public_key()),
            s(&data, "verification")
        );
    }
}
