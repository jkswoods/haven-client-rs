//! Wire formats shared with Haven's e2e-group.js. The signing identity is
//! independent from the account's ECDH key. Only a sealed backup leaves the client.
use super::*;
use p256::ecdsa::{
    signature::{Signer, Verifier},
    Signature, SigningKey, VerifyingKey,
};
use std::collections::BTreeMap;

const WRAP: &[u8] = b"haven-group-key-wrap";

pub(super) fn number(v: &Value) -> Result<i64> {
    v.as_i64().filter(|i| *i > 0).ok_or(INVALID)
}
pub(super) fn epoch(v: &Value) -> Result<u32> {
    v.as_u64().and_then(|x| x.try_into().ok()).ok_or(INVALID)
}
fn signing_wrap(local: &SecretKey) -> Result<Secret> {
    let mut raw = local.to_bytes();
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, b"haven-signing-backup-v1").extract(&raw);
    raw.zeroize();
    let mut out = Secret::default();
    prk.expand(&[b"aes-gcm-key"], hkdf::HKDF_SHA256)
        .map_err(|_| INVALID)?
        .fill(out.as_mut())
        .map_err(|_| INVALID)?;
    Ok(out)
}
fn packet(blob: &[u8]) -> String {
    json!({"v":1,"iv":STANDARD.encode(&blob[..12]),"ct":STANDARD.encode(&blob[12..])}).to_string()
}
fn bytes(o: &Value) -> Result<Vec<u8>> {
    let mut b = STANDARD.decode(s(o, "iv")).map_err(|_| INTEGRITY)?;
    if b.len() != 12 {
        return Err(INTEGRITY);
    }
    STANDARD
        .decode_vec(s(o, "ct"), &mut b)
        .map_err(|_| INTEGRITY)?;
    Ok(b)
}
fn unpacket(raw: &str) -> Result<Vec<u8>> {
    if raw.len() > 4096 {
        return Err(INVALID);
    }
    let v: Value = serde_json::from_str(raw).map_err(|_| INVALID)?;
    if v["v"] != 1 {
        return Err(INVALID);
    }
    bytes(&v)
}
pub(super) fn signing_backup(local: &SecretKey, signer: &SecretKey) -> Result<String> {
    let private = export_private(signer, json!(["sign"]));
    Ok(packet(&seal(
        signing_wrap(local)?.as_ref(),
        private.as_bytes(),
    )?))
}
pub(super) fn signing_restore(local: &SecretKey, probe: &Value) -> Result<SecretKey> {
    let bytes = unpacket(s(probe, "signingBackup"))?;
    let private = Zeroizing::new(open(signing_wrap(local)?.as_ref(), &bytes)?);
    let signer = import_private(&private)?;
    if signer.public_key() != public(&probe["signingKey"])? {
        return Err(INTEGRITY);
    }
    Ok(signer)
}
fn input(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|p| format!("{}:{p}", p.len()))
        .collect::<Vec<_>>()
        .join("|")
}
fn sign(signer: &SecretKey, data: &str) -> String {
    let sig: Signature = SigningKey::from(signer).sign(data.as_bytes());
    STANDARD.encode(sig.to_bytes())
}
fn verify(key: &PublicKey, data: &str, signature: &str) -> Result<()> {
    let raw = STANDARD.decode(signature).map_err(|_| INTEGRITY)?;
    let sig = Signature::from_slice(&raw).map_err(|_| INTEGRITY)?;
    VerifyingKey::from(*key)
        .verify(data.as_bytes(), &sig)
        .map_err(|_| INTEGRITY)
}
#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) struct Member {
    pub ecdh: PublicKey,
    pub signing: PublicKey,
}
pub(super) type Roster = BTreeMap<i64, Member>;
pub(super) fn roster(rows: &Value, snapshot: bool) -> Result<Roster> {
    let rows = rows
        .as_array()
        .filter(|r| !r.is_empty() && r.len() <= 128)
        .ok_or(INVALID)?;
    let mut out = Roster::new();
    let (ek, sk) = if snapshot {
        ("ecdhJwk", "signJwk")
    } else {
        ("publicKey", "signingKey")
    };
    for row in rows {
        let m = Member {
            ecdh: public(&row[ek])?,
            signing: public(&row[sk])?,
        };
        if out.insert(number(&row["id"])?, m).is_some() {
            return Err(INVALID);
        }
    }
    Ok(out)
}
fn epoch_data(channel: i64, epoch: u32, author: i64, key: &Cipher, members: &Roster) -> String {
    let point = |pk: &PublicKey| {
        let public = jwk(pk);
        format!("{}.{}", s(&public, "x"), s(&public, "y"))
    };
    let rows = members
        .iter()
        .map(|(id, m)| format!("{id}:{}:{}", point(&m.ecdh), point(&m.signing)))
        .collect::<Vec<_>>()
        .join("|");
    let roster = STANDARD.encode(Sha256::digest(format!("havenroster:v1|{rows}")));
    let commit = STANDARD.encode(
        Sha256::new()
            .chain_update(b"havenepochkey:v1")
            .chain_update(key.0.as_slice())
            .finalize(),
    );
    input(&[
        "havenepoch:v1",
        &channel.to_string(),
        &epoch.to_string(),
        &author.to_string(),
        &commit,
        &roster,
    ])
}
fn message_data(channel: i64, e: u32, author: i64, v: &Value) -> Result<String> {
    let prev = s(v, "prev");
    if !v["prev"].is_null()
        && (prev.len() != 44 || STANDARD.decode(prev).map_err(|_| INTEGRITY)?.len() != 32)
    {
        return Err(INTEGRITY);
    }
    Ok(input(&[
        "havenmsg:v1",
        &channel.to_string(),
        &e.to_string(),
        &author.to_string(),
        prev,
        s(v, "iv"),
        s(v, "ct"),
    ]))
}

pub(super) struct Epoch {
    pub key: Cipher,
    pub members: Roster,
}
impl Epoch {
    pub fn publish(
        channel: i64,
        e: u32,
        own: i64,
        local: &SecretKey,
        signer: &SecretKey,
        members: &Roster,
    ) -> Result<Value> {
        if e == 0
            || members.get(&own)
                != Some(&Member {
                    ecdh: local.public_key(),
                    signing: signer.public_key(),
                })
        {
            return Err(INVALID);
        }
        let key = Cipher(Arc::new(Zeroizing::new(random::<32>()?)), Some(e));
        let mut keys = Vec::new();
        let mut snapshot = Vec::new();
        for (&id, m) in members {
            let pair = Cipher::pair(local, &m.ecdh)?;
            let wrapped = seal_aad(pair.0.as_slice(), key.0.as_slice(), WRAP)?;
            keys.push(json!({"recipientId":id,"wrappedKey":packet(&wrapped)}));
            snapshot.push(json!({"id":id,"ecdhJwk":jwk(&m.ecdh),"signJwk":jwk(&m.signing)}));
        }
        let sig = sign(signer, &epoch_data(channel, e, own, &key, members));
        Ok(json!({"epoch":e,"roster":snapshot,"sig":sig,"keys":keys}))
    }

    /// The caller validates publisher and wrapper against this device's
    /// accepted identities. A snapshot alone is never an identity authority.
    pub fn receive(
        channel: i64,
        local: &SecretKey,
        wrapper: &PublicKey,
        members: Roster,
        row: &Value,
    ) -> Result<Self> {
        let e = epoch(&row["epoch"])?;
        let author = number(&row["publishedBy"])?;
        let pair = Cipher::pair(local, wrapper)?;
        let blob = unpacket(s(row, "wrappedKey"))?;
        let data = Zeroizing::new(open_aad(pair.0.as_slice(), &blob, WRAP)?);
        if data.len() != 32 || e == 0 {
            return Err(INVALID);
        }
        let mut raw = Secret::default();
        raw.copy_from_slice(&data);
        let key = Cipher(Arc::new(raw), Some(e));
        let pk = &members.get(&author).ok_or(INTEGRITY)?.signing;
        verify(
            pk,
            &epoch_data(channel, e, author, &key, &members),
            s(row, "sig"),
        )?;
        Ok(Self { key, members })
    }
    pub fn encrypt(
        &self,
        channel: i64,
        sender: i64,
        signer: &SecretKey,
        prev: Option<&str>,
        text: &str,
    ) -> Result<String> {
        let e = self.key.1.ok_or(INVALID)?;
        if self.members.get(&sender).ok_or(INTEGRITY)?.signing != signer.public_key() {
            return Err(INTEGRITY);
        }
        let data = seal(self.key.0.as_slice(), text.as_bytes())?;
        let mut v = json!({"v":3,"e":e,"prev":prev,"iv":STANDARD.encode(&data[..12]),"ct":STANDARD.encode(&data[12..])});
        v["sig"] = json!(sign(signer, &message_data(channel, e, sender, &v)?));
        Ok(v.to_string())
    }
    pub fn decrypt(&self, channel: i64, sender: i64, v: &Value) -> Result<String> {
        let e = epoch(&v["e"])?;
        if self.key.1 != Some(e) || v["v"] != 3 {
            return Err(INTEGRITY);
        }
        let pk = &self.members.get(&sender).ok_or(INTEGRITY)?.signing;
        verify(pk, &message_data(channel, e, sender, v)?, s(v, "sig"))?;
        String::from_utf8(open(self.key.0.as_slice(), &bytes(v)?)?).map_err(|_| INTEGRITY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn generate() -> SecretKey {
        SecretKey::from_slice(&random::<32>().unwrap()).unwrap()
    }
    #[test]
    fn binding_recipient_group_epoch_and_sender() {
        let a = generate();
        let b = generate();
        let signer = generate();
        let other = generate();
        let members = Roster::from([
            (
                1,
                Member {
                    ecdh: a.public_key(),
                    signing: signer.public_key(),
                },
            ),
            (
                20,
                Member {
                    ecdh: b.public_key(),
                    signing: other.public_key(),
                },
            ),
        ]);
        let mut row = Epoch::publish(9, 11, 1, &a, &signer, &members).unwrap();
        row["publishedBy"] = json!(1);
        row["wrappedKey"] = row["keys"][1]["wrappedKey"].clone();
        let receive = |id, local: &SecretKey, roster: &Roster| {
            Epoch::receive(id, local, &a.public_key(), roster.clone(), &row)
        };
        let e = receive(9, &b, &members).unwrap();
        assert!(receive(10, &b, &members).is_err());
        assert!(receive(9, &generate(), &members).is_err());
        let mut different = members.clone();
        different.remove(&20);
        assert!(receive(9, &b, &different).is_err());
        let mut msg = envelope(&e.encrypt(9, 1, &signer, None, "verified").unwrap()).unwrap();
        assert_eq!(e.decrypt(9, 1, &msg).unwrap(), "verified");
        assert!(e.decrypt(9, 20, &msg).is_err());
        assert!(e.decrypt(10, 1, &msg).is_err());
        for (field, value) in [
            ("e", json!(12)),
            ("prev", json!(STANDARD.encode([1; 32]))),
            ("ct", json!(STANDARD.encode([3; 20]))),
            ("sig", Value::Null),
        ] {
            let original = msg[field].clone();
            msg[field] = value;
            assert!(e.decrypt(9, 1, &msg).is_err());
            msg[field] = original;
        }
        let mut img = e.key.seal(b"attachment").unwrap();
        assert_eq!(e.key.open(&img).unwrap(), b"attachment");
        img[4] ^= 1;
        assert!(e.key.open(&img).is_err());
    }
    #[test]
    fn signing_backup_is_account_bound() {
        let a = generate();
        let signer = generate();
        let mut v = json!({"signingKey":jwk(&signer.public_key()),"signingBackup":signing_backup(&a,&signer).unwrap()});
        assert_eq!(
            signing_restore(&a, &v).unwrap().public_key(),
            signer.public_key()
        );
        assert!(signing_restore(&generate(), &v).is_err());
        v["signingKey"] = jwk(&generate().public_key());
        assert!(signing_restore(&a, &v).is_err());
    }
}
