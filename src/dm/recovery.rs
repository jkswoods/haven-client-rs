//! Change the lock on an existing DM backup without creating a new identity.
//! Only a fresh copy that still unlocks to the current account key may be
//! replaced. After saving, read it back before announcing success.
use super::*;

enum Phase {
    Fetch(Pass, Pass),
    Preparing(Receiver<Result<Value>>, Value),
    Compare(Value, Value),
    Sent(Value),
    Confirm(Value),
}

pub(crate) struct Rewrap {
    account: i64,
    started: Instant,
    phase: Phase,
}
impl Identity {
    pub(crate) fn has_local_key(&self) -> bool {
        self.local.is_some()
    }
    pub(crate) fn password_independent(&self, identity: &Value) -> bool {
        self.own > 0
            && identity["id"] == self.own
            && !self.working()
            && self.outstanding.is_none()
            && self.creating.is_none()
            && self.publishing.is_none()
            && (flag(identity, "e2ePassphrase") || self.known_empty() && self.local.is_none())
    }
    pub(crate) fn clear_old_unlock(&mut self) {
        self.pass = None;
        self.input.zeroize();
    }
}

fn changed_lock(previous: &Value, expected: PublicKey, current: Pass, next: Pass) -> Result<Value> {
    if previous["state"] != "present" || public(&previous["publicKey"])? != expected {
        return Err("The server key has changed. Refresh your keys before continuing.");
    }
    let secret = restore(&wrapping(current), previous)?;
    if secret.public_key() != expected {
        return Err(INVALID);
    }
    let wrap = wrapping(next);
    let mut payload = backup(&wrap, &secret)?;
    if restore(&wrap, &payload)?.public_key() != expected {
        return Err(INVALID);
    }
    payload["separatePassphrase"] = json!(true);
    Ok(payload)
}
fn same_backup(left: &Value, right: &Value) -> bool {
    left["encryptedKey"].is_string()
        && left["salt"].is_string()
        && left["encryptedKey"] == right["encryptedKey"]
        && left["salt"] == right["salt"]
}
impl Rewrap {
    pub(crate) fn begin(app: &App, old: Pass, new: Pass) -> Result<Self> {
        if app.guest()
            || app.dm.own <= 0
            || app.identity["id"] != app.dm.own
            || app.dm.local.is_none()
            || app.retry.is_some()
            || app.prefs.streamer
            || old.is_empty()
            || new.chars().count() < 8
            || new == old
        {
            return Err("Unlock this account’s existing DM key and choose a different passphrase.");
        }
        app.emit("get-encrypted-key", json!({}));
        Ok(Self {
            account: app.dm.own,
            started: Instant::now(),
            phase: Phase::Fetch(old, new),
        })
    }
    pub(crate) fn sent(&self) -> bool {
        matches!(self.phase, Phase::Sent(_) | Phase::Confirm(_))
    }
    pub(crate) fn advance(&mut self, app: &mut App, event: &str, data: &Value) -> Result<bool> {
        if app.identity["id"] != self.account
            || app.dm.own != self.account
            || app.retry.is_some()
            || !app.connected
            || app.guest()
            || app.prefs.streamer
            || self.started.elapsed() > Duration::from_secs(30)
        {
            return Err(if self.sent() {
                "Couldn’t confirm the DM backup. Keep both passphrases and check before trying again."
            } else {
                "The DM backup was not changed."
            });
        }
        let expected = app.dm.local.as_ref().ok_or(LOCKED)?.public_key();
        match &mut self.phase {
            Phase::Fetch(old, new) if event == "encrypted-key-result" => {
                let (old, new) = (std::mem::take(old), std::mem::take(new));
                let Some(stored) = snapshot(data) else {
                    return Err(INVALID);
                };
                let before = stored.clone();
                let (tx, rx) = mpsc::channel();
                let wake = app.wake.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(changed_lock(&before, expected, old, new));
                    wake.request();
                });
                self.phase = Phase::Preparing(rx, stored);
            }
            Phase::Preparing(rx, before) => match rx.try_recv() {
                Ok(result) => {
                    self.phase = Phase::Compare(std::mem::take(before), result?);
                    app.emit("get-encrypted-key", json!({}));
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(_) => return Err("Passphrase change interrupted."),
            },
            Phase::Compare(before, new) if event == "encrypted-key-result" => {
                if data["state"] != "present"
                    || !same_backup(before, data)
                    || public(&data["publicKey"])? != expected
                {
                    return Err("The backup changed on another device. Nothing was overwritten.");
                }
                app.emit("store-encrypted-key", new.clone());
                self.phase = Phase::Sent(std::mem::take(new));
            }
            Phase::Sent(payload) if event == "encrypted-key-stored" => {
                app.emit("get-encrypted-key", json!({}));
                self.phase = Phase::Confirm(std::mem::take(payload));
            }
            Phase::Confirm(payload) if event == "encrypted-key-result" => {
                if data["state"] != "present"
                    || !same_backup(payload, data)
                    || public(&data["publicKey"])? != expected
                {
                    return Err("The saved copy did not match. Keep both passphrases and check your other devices.");
                }
                app.dm.backup = Some(data.clone());
                app.dm.separate = true;
                app.dm.clear_old_unlock();
                app.identity["e2ePassphrase"] = json!(true);
                if app.access.remember {
                    app.signed_in();
                }
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }
}
fn snapshot(data: &Value) -> Option<Value> {
    if data["state"] != "present"
        || s(data, "encryptedKey").len() > 4096
        || s(data, "salt").len() > 128
        || data["publicKey"].get("x")?.as_str()?.len() > 100
        || data["publicKey"].get("y")?.as_str()?.len() > 100
    {
        return None;
    }
    Some(
        json!({"encryptedKey":data["encryptedKey"],"salt":data["salt"],"publicKey":data["publicKey"],"state":"present","hasPublicKey":true}),
    )
}
#[test]
fn rewrapping_preserves_identity_and_never_replaces_a_changed_backup() {
    let key = tests::generate();
    let original = Pass::new("previous fixture".into());
    let next = Pass::new("second fixture".into());
    let mut stored = backup(&wrapping(original.clone()), &key).unwrap();
    stored["state"] = json!("present");
    stored["publicKey"] = jwk(&key.public_key());
    let payload = changed_lock(&stored, key.public_key(), original.clone(), next.clone()).unwrap();
    assert_eq!(payload["separatePassphrase"], true);
    assert_eq!(
        restore(&wrapping(next.clone()), &payload)
            .unwrap()
            .public_key(),
        key.public_key()
    );
    assert!(changed_lock(&stored, tests::generate().public_key(), original, next).is_err());
    let (tx, mut rx) = crate::protocol::commands();
    let mut app = App {
        connected: true,
        tx: Some(tx),
        identity: json!({"id":42}),
        ..App::default()
    };
    app.dm.own = 42;
    app.dm.local = Some(key);
    let mut work = Rewrap {
        account: 42,
        started: Instant::now(),
        phase: Phase::Compare(stored.clone(), payload),
    };
    stored["salt"] = json!("changed");
    assert!(work
        .advance(&mut app, "encrypted-key-result", &stored)
        .is_err());
    assert!(rx.try_recv().is_err());
}
