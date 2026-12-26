//! Translate the small, typed subset of mediasoup ORTC used by Haven.
//! No SDP, extension URI, track name or codec parameter from JSON is copied
//! verbatim into a session description.
use super::{Kind, Value};
use crate::s;
use serde_json::json;
use std::net::IpAddr;

const INVALID: &str = "Haven returned incompatible relay settings.";

pub(super) fn id(data: &Value, key: &str) -> Result<String, String> {
    let value = s(data, key);
    if !(1..=64).contains(&value.len())
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(INVALID.into());
    }
    Ok(value.into())
}

fn credential(input: &str, min: usize) -> Result<&str, String> {
    if !(min..=256).contains(&input.len())
        || !input
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/-_".contains(&b))
    {
        return Err(INVALID.into());
    }
    Ok(input)
}
fn fingerprint(input: &str) -> Result<&str, String> {
    if input.len() != 95
        || !input.bytes().enumerate().all(|(i, b)| {
            if i % 3 == 2 {
                b == b':'
            } else {
                b.is_ascii_hexdigit()
            }
        })
    {
        return Err(INVALID.into());
    }
    Ok(input)
}
pub(super) fn dtls(local: &str) -> Result<Value, String> {
    let sha = local
        .lines()
        .find_map(|l| l.strip_prefix("a=fingerprint:sha-256 "))
        .ok_or(INVALID)?;
    // The upload offer is answered with setup:passive. For download the
    // Rust stack answers an ICE-lite server with setup:passive itself.
    // The relay needs our actual local role to choose its complement.
    let role = match local.lines().find_map(|line| line.strip_prefix("a=setup:")) {
        Some("passive") => "server",
        Some("active" | "actpass") => "client",
        _ => return Err(INVALID.into()),
    };
    Ok(json!({"role":role,"fingerprints":[{"algorithm":"sha-256","value":fingerprint(sha)?}]}))
}

pub(super) struct Transport {
    pub id: String,
    ice: String,
    revision: u64,
}
#[derive(Clone, Copy)]
pub(super) struct Line {
    pub mid: u16,
    pub kind: Kind,
    pub payload: u8,
    pub ssrc: Option<u32>,
}
impl Transport {
    pub fn parse(data: &Value, loopback: bool) -> Result<Self, String> {
        let ice = &data["iceParameters"];
        if ice["iceLite"] != true {
            return Err(INVALID.into());
        }
        let user = credential(s(ice, "usernameFragment"), 4)?;
        let pwd = credential(s(ice, "password"), 22)?;
        let sha = data["dtlsParameters"]["fingerprints"]
            .as_array()
            .and_then(|v| v.iter().find(|f| f["algorithm"] == "sha-256"))
            .ok_or(INVALID)?;
        let sha = fingerprint(s(sha, "value"))?;
        let mut attributes =
            format!("a=ice-ufrag:{user}\r\na=ice-pwd:{pwd}\r\na=fingerprint:sha-256 {sha}\r\n");
        let mut count = 0;
        for c in data["iceCandidates"]
            .as_array()
            .ok_or(INVALID)?
            .iter()
            .take(16)
        {
            if c["protocol"] != "udp" || c["type"] != "host" {
                continue;
            }
            let Some(ip) = c["address"]
                .as_str()
                .or_else(|| c["ip"].as_str())
                .and_then(|a| a.parse::<IpAddr>().ok())
            else {
                continue;
            };
            if ip.is_multicast()
                || ip.is_unspecified()
                || ip.is_loopback() != loopback
                || matches!(ip,IpAddr::V4(a) if a.is_broadcast())
                || matches!(ip,IpAddr::V6(a) if a.to_ipv4_mapped().is_some())
            {
                continue;
            }
            let port = c["port"]
                .as_u64()
                .filter(|n| (1..=65535).contains(n))
                .ok_or(INVALID)?;
            let priority = c["priority"]
                .as_u64()
                .filter(|n| (1..=2_147_483_647).contains(n))
                .ok_or(INVALID)?;
            count += 1;
            attributes.push_str(&format!(
                "a=candidate:{count} 1 UDP {priority} {ip} {port} typ host\r\n"
            ));
        }
        if count == 0 {
            return Err("The server relay did not offer a usable UDP connection.".into());
        }
        attributes.push_str("a=end-of-candidates\r\n");
        Ok(Self {
            id: id(data, "id")?,
            ice: attributes,
            revision: 0,
        })
    }

    pub fn description(&mut self, lines: &[Line], upload: bool) -> String {
        self.revision += 1;
        let mids = lines
            .iter()
            .map(|l| l.mid.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        let mut result=format!("v=0\r\no=- 10000 {} IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\na=ice-lite\r\na=group:BUNDLE {mids}\r\na=msid-semantic: WMS *\r\n",self.revision);
        for line in lines {
            let Line {
                kind,
                mid,
                payload: pt,
                ssrc,
            } = *line;
            let media = kind.media();
            let setup = if upload { "passive" } else { "actpass" };
            let direction = if upload {
                "recvonly"
            } else if ssrc.is_some() {
                "sendonly"
            } else {
                "inactive"
            };
            result.push_str(&format!("m={media} 7 UDP/TLS/RTP/SAVPF {pt}\r\nc=IN IP4 0.0.0.0\r\na=mid:{mid}\r\n{}a=setup:{setup}\r\na={direction}\r\na=rtcp-mux\r\na=rtcp-rsize\r\n",self.ice));
            if kind.video() {
                result.push_str(&format!("a=rtpmap:{pt} VP8/90000\r\na=rtcp-fb:{pt} nack\r\na=rtcp-fb:{pt} nack pli\r\na=rtcp-fb:{pt} ccm fir\r\n"));
            } else {
                result.push_str(&format!(
                    "a=rtpmap:{pt} opus/48000/2\r\na=fmtp:{pt} minptime=10;useinbandfec=1\r\n"
                ));
            }
            if let Some(ssrc) = ssrc.filter(|_| !upload) {
                result.push_str(&format!("a=msid:stream{ssrc} track{ssrc}\r\na=ssrc:{ssrc} cname:relay{ssrc}\r\na=ssrc:{ssrc} msid:stream{ssrc} track{ssrc}\r\n"));
            }
        }
        result
    }
}

impl Kind {
    pub(super) fn mime(self) -> &'static str {
        if self.video() {
            "video/VP8"
        } else {
            "audio/opus"
        }
    }
    pub(super) fn codec(self, pt: u8) -> Value {
        if self.video() {
            json!({"mimeType":"video/VP8","payloadType":pt,"clockRate":90000,"parameters":{},"rtcpFeedback":[{"type":"nack"},{"type":"nack","parameter":"pli"},{"type":"ccm","parameter":"fir"}]})
        } else {
            json!({"mimeType":"audio/opus","payloadType":pt,"clockRate":48000,"channels":2,"parameters":{"useinbandfec":1},"rtcpFeedback":[]})
        }
    }
}

fn checked_payload(codec: &Value, kind: Kind, key: &str) -> Result<u8, String> {
    if !s(codec, "mimeType").eq_ignore_ascii_case(kind.mime())
        || codec["clockRate"] != if kind.video() { 90000 } else { 48000 }
        || !kind.video() && codec["channels"] != 2
    {
        return Err(INVALID.into());
    }
    Ok(codec[key]
        .as_u64()
        .filter(|v| (96..=127).contains(v))
        .ok_or(INVALID)? as u8)
}
pub(super) fn capabilities(caps: &Value) -> Result<Value, String> {
    let mut codecs = Vec::new();
    for kind in [Kind::Mic, Kind::Screen] {
        let pt = caps["codecs"]
            .as_array()
            .and_then(|cs| {
                cs.iter()
                    .find_map(|c| checked_payload(c, kind, "preferredPayloadType").ok())
            })
            .ok_or(INVALID)?;
        let mut codec = kind.codec(pt);
        codec.as_object_mut().unwrap().remove("payloadType");
        codec["kind"] = json!(kind.media());
        codec["preferredPayloadType"] = json!(pt);
        codecs.push(codec);
    }
    Ok(json!({"codecs":codecs,"headerExtensions":[]}))
}
impl Line {
    pub(super) fn download(params: &Value, kind: Kind, mid: u16) -> Result<Self, String> {
        let payload = checked_payload(&params["codecs"][0], kind, "payloadType")?;
        let ssrc = params["encodings"][0]["ssrc"]
            .as_u64()
            .filter(|n| (1..=u32::MAX as u64).contains(n))
            .ok_or(INVALID)? as u32;
        Ok(Self {
            kind,
            mid,
            payload,
            ssrc: Some(ssrc),
        })
    }
    pub(super) fn offer(sdp: &str, senders: &[(Kind, u32)]) -> Result<Vec<Line>, String> {
        let mut lines = Vec::new();
        for section in sdp.split("\nm=").skip(1) {
            let mid = section
                .lines()
                .find_map(|l| l.strip_prefix("a=mid:"))
                .and_then(|id| id.parse::<u16>().ok())
                .ok_or(INVALID)?;
            let ssrc = section
                .lines()
                .find_map(|l| l.strip_prefix("a=ssrc:"))
                .and_then(|s| s.split_ascii_whitespace().next()?.parse::<u32>().ok())
                .ok_or(INVALID)?;
            let kind = senders.iter().find(|(_, v)| *v == ssrc).ok_or(INVALID)?.0;
            let payload = if kind.video() { 96 } else { 111 };
            if !section.starts_with(kind.media())
                || !section.contains(&format!("a=rtpmap:{payload} "))
                || lines.iter().any(|l: &Line| l.mid == mid || l.kind == kind)
            {
                return Err(INVALID.into());
            }
            lines.push(Self {
                kind,
                mid,
                payload,
                ssrc: Some(ssrc),
            });
        }
        if lines.len() != senders.len() {
            return Err(INVALID.into());
        }
        Ok(lines)
    }
    pub(super) fn parameters(&self) -> Value {
        json!({"mid":self.mid.to_string(),"codecs":[self.kind.codec(self.payload)],"headerExtensions":[],"encodings":[{"ssrc":self.ssrc}],"rtcp":{"cname":"haven","reducedSize":true}})
    }
}
