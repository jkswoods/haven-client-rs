//! GitHub is a transport. Only a signed manifest determines which bytes can
//! run. This client has no dependency on a Haven server, session or plugin.
use crate::{dm::digest, protocol};
use ring::signature::{self, UnparsedPublicKey};
use semver::Version;
use serde::Deserialize;
use std::{
    io::Read,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::Duration,
};
use url::Url;

type Result<T> = std::result::Result<T, String>;
pub const REPO: &str = "https://github.com/jkswoods/haven-client-rs/releases";
const FEED: &str = "https://api.github.com/repos/jkswoods/haven-client-rs/releases?per_page=25";
const KEY: &[u8; 44] = include_bytes!("../../assets/update-public.der");
const MAX: u64 = 192 * 1024 * 1024;
const ASSET: &str = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "Haven-Native-macOS-arm64.zip"
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    "Haven-Native-macOS-x86_64.zip"
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    "Haven-Native-Windows-x64.exe"
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    "Haven-Native-Linux-x86_64.tar.gz"
} else {
    ""
};
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}
#[derive(Deserialize)]
struct Manifest {
    schema: u8,
    version: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize, Debug, Clone)]
struct Asset {
    name: String,
    size: u64,
    sha256: String,
}
#[derive(Clone, Debug)]
pub struct Update {
    pub version: Version,
    asset: Asset,
}
pub struct Package {
    pub update: Update,
    pub bytes: Vec<u8>,
}
impl Update {
    pub fn size(&self) -> u64 {
        self.asset.size
    }
    pub fn verify(&self, bytes: &[u8]) -> Result<()> {
        if bytes.len() as u64 != self.asset.size || digest(bytes) != self.asset.sha256 {
            return Err("The download failed verification. Nothing was installed.".into());
        }
        Ok(())
    }
    pub fn download(self, progress: &AtomicU64) -> Result<Package> {
        let path = format!("{REPO}/download/v{}/{}", self.version, self.asset.name);
        let bytes = get(&path, self.asset.size, Some(progress))?;
        self.verify(&bytes)?;
        Ok(Package {
            update: self,
            bytes,
        })
    }
}
fn trusted(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && matches!(
                url.host_str(),
                Some(
                    "github.com"
                        | "api.github.com"
                        | "release-assets.githubusercontent.com"
                        | "objects.githubusercontent.com"
                )
            )
    })
}
fn get(url: &str, max: u64, progress: Option<&AtomicU64>) -> Result<Vec<u8>> {
    let mut path = url.to_owned();
    let http = protocol::http_for(Duration::from_secs(if progress.is_some() {
        300
    } else {
        25
    }));
    for _ in 0..5 {
        if !trusted(&path) {
            return Err("Unrecognised update server.".into());
        }
        let mut response = http
            .get(path)
            .header(
                "User-Agent",
                concat!("Haven-Native/", env!("CARGO_PKG_VERSION")),
            )
            .call()
            .map_err(|_| "Can’t reach GitHub. Check your connection and try again.")?;
        if response.status().is_redirection() {
            path = response
                .headers()
                .get("location")
                .and_then(|s| s.to_str().ok())
                .ok_or("Missing release redirect.")?
                .to_owned();
            continue;
        }
        if !response.status().is_success() {
            return Err(format!(
                "GitHub returned HTTP {}. Try again later.",
                response.status().as_u16()
            ));
        }
        let mut bytes = Vec::new();
        let mut reader = response.body_mut().as_reader().take(max + 1);
        let mut buf = [0; 32768];
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|_| "Download interrupted. Try again.")?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&buf[..n]);
            if bytes.len() as u64 > max {
                return Err("Update file exceeds its expected size.".into());
            }
            if let Some(n) = progress {
                n.store(bytes.len() as u64, Relaxed);
            }
        }
        return Ok(bytes);
    }
    Err("Too many redirects from the update server.".into())
}
fn newest(releases: Vec<Release>, current: &Version, allow_preview: bool) -> Option<Version> {
    releases
        .into_iter()
        .filter(|r| !r.draft && (!r.prerelease || allow_preview))
        .filter_map(|r| {
            let tag = r.tag_name.strip_prefix('v')?;
            let v = Version::parse(tag).ok()?;
            (v.build.is_empty()
                && (&v > current)
                && (allow_preview || v.pre.is_empty())
                && tag == v.to_string())
            .then_some(v)
        })
        .max()
}
fn signed(version: Version, data: &[u8], sig: &[u8], key: &[u8]) -> Result<Update> {
    UnparsedPublicKey::new(&signature::ED25519, key)
        .verify(data, sig)
        .map_err(|_| "Update signature invalid. Nothing was installed.")?;
    let m: Manifest =
        serde_json::from_slice(data).map_err(|_| "Unreadable signed release information.")?;
    if m.schema != 1 || m.version != version.to_string() {
        return Err("Update version mismatch.".into());
    }
    let mut candidates = m.assets.into_iter().filter(|a| a.name == ASSET);
    let asset = candidates
        .next()
        .ok_or("No native build for this computer.")?;
    if ASSET.is_empty()
        || asset.size == 0
        || asset.size > MAX
        || asset.sha256.len() != 64
        || !asset.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || candidates.next().is_some()
    {
        return Err("Invalid release entry.".into());
    }
    Ok(Update { version, asset })
}
fn manifest(v: Version) -> Result<Update> {
    let root = format!("{REPO}/download/v{v}/updates.json");
    let bytes = get(&root, 65536, None)?;
    let sig = get(&format!("{root}.sig"), 64, None)?;
    signed(v, &bytes, &sig, &KEY[12..])
}
pub fn check(allow_preview: bool) -> Result<Option<Update>> {
    let current = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    let releases = serde_json::from_slice(&get(FEED, 4 * 1024 * 1024, None)?)
        .map_err(|_| "Cannot read the release list.")?;
    newest(releases, &current, allow_preview)
        .map(manifest)
        .transpose()
}
#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::json;
    #[test]
    fn version_policy() {
        let cur = Version::parse("1.1.1-alpha.2").unwrap();
        let source = || {
            vec![
                ("1.0.0", false, false),
                ("1.1.1-alpha.10", false, true),
                ("1.1.1-alpha.3", false, true),
                ("1.2.3", true, false),
                ("1.1.2+other", false, false),
            ]
            .into_iter()
            .map(|(tag, draft, prerelease)| Release {
                tag_name: format!("v{tag}"),
                draft,
                prerelease,
            })
            .collect()
        };
        assert_eq!(
            newest(source(), &cur, true).unwrap().to_string(),
            "1.1.1-alpha.10"
        );
        assert!(newest(source(), &cur, false).is_none());
        assert!(newest(source(), &Version::parse("1.1.1").unwrap(), true).is_none());
    }
    #[test]
    fn signature_size_hash_and_redirects_fail_closed() {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[19; 32]).unwrap();
        let key = pair.public_key().as_ref();
        let mut bytes=serde_json::to_vec(&json!({"schema":1,"version":"1.2.3","assets":[{"name":ASSET,"size":4,"sha256":digest(b"good")}]})).unwrap();
        let sig = pair.sign(&bytes);
        let version = Version::parse("1.2.3").unwrap();
        let valid = signed(version.clone(), &bytes, sig.as_ref(), key).unwrap();
        assert!(valid.verify(b"good").is_ok());
        assert!(valid.verify(b"evil").is_err());
        assert!(valid.verify(b"goo").is_err());
        assert!(signed(Version::parse("1.2.4").unwrap(), &bytes, sig.as_ref(), key).is_err());
        assert!(signed(version.clone(), &bytes, sig.as_ref(), &KEY[12..]).is_err());
        bytes.push(b' ');
        assert!(signed(version, &bytes, sig.as_ref(), key).is_err());
        assert!(trusted(
            "https://release-assets.githubusercontent.com/path?sig=1"
        ));
        for path in [
            "https://github.com.evil.test/",
            "https://github.com@evil.test/",
            "http://github.com",
            "https://github.com:8123",
        ] {
            assert!(!trusted(path))
        }
    }
    #[test]
    #[ignore = "verify an actual signed GitHub release with HAVEN_VERIFY_RELEASE"]
    fn live_signed_release() {
        let Ok(version) = std::env::var("HAVEN_VERIFY_RELEASE") else {
            return;
        };
        let v = Version::parse(&version).unwrap();
        let update = manifest(v).unwrap();
        let blob = update.download(&AtomicU64::new(0)).unwrap();
        blob.update.verify(&blob.bytes).unwrap();
        assert_eq!(blob.update.version.to_string(), version);
        assert!(check(true).is_ok())
    }
}
