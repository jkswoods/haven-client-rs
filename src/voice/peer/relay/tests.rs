use super::*;
use crate::voice::Devices;

fn offer() -> Value {
    json!({"id":"transport-1",
        "iceParameters":{"iceLite":true,"usernameFragment":"temp","password":"xxxxxxxxxxxxxxxxxxxxxxxx"},
        "iceCandidates":[{"protocol":"udp","type":"host","ip":"192.0.2.15","port":50400,"priority":1000}],
        "dtlsParameters":{"fingerprints":[{"algorithm":"sha-256","value":(["00";32].join(":"))}]}
    })
}

#[test]
fn transport_keeps_remote_text_out_of_sdp_and_fixture_on_loopback() {
    let response = offer();
    assert!(sdp::Transport::parse(&response, true).is_err());
    let mut relay = sdp::Transport::parse(&response, false).unwrap();
    let line = sdp::Line {
        kind: Kind::Mic,
        mid: 0,
        ssrc: Some(123),
        payload: 111,
    };
    let offer = relay.description(&[line], false);
    assert!(offer.contains("a=ice-lite\r\n") && offer.contains("a=ssrc:123 msid:stream123"));
    assert_eq!(sdp::dtls(&offer).unwrap()["role"], "client");
    assert_eq!(
        sdp::dtls(&offer.replace("setup:actpass", "setup:passive")).unwrap()["role"],
        "server"
    );
    assert!(webrtc::peer_connection::RTCSessionDescription::offer(offer).is_ok());
    let mut changed = response.clone();
    changed["iceParameters"]["password"] = json!("xxxxxxxxxxxxxxxxxxxxxxxx\r\na=sendrecv");
    assert!(sdp::Transport::parse(&changed, false).is_err());
    changed = response.clone();
    changed["dtlsParameters"]["fingerprints"][0]["value"] = json!("bad");
    assert!(sdp::Transport::parse(&changed, false).is_err());
    changed = response;
    for bad in [
        "127.0.0.1",
        "localhost",
        "0.0.0.0",
        "::ffff:127.0.0.1",
        "fe80::1%en1",
        "224.1.2.3",
        "192.0.2.1\r\na=inactive",
    ] {
        changed["iceCandidates"][0]["ip"] = json!(bad);
        assert!(sdp::Transport::parse(&changed, false).is_err());
    }
    changed["iceCandidates"][0]["ip"] = json!("127.0.0.1");
    assert!(sdp::Transport::parse(&changed, true).is_ok());
}

#[test]
fn only_one_call_can_opt_in_and_legacy_callers_keep_their_route() {
    let mut chosen = Devices {
        server_relay: true,
        ..Default::default()
    };
    let disk = serde_json::to_value(&chosen).unwrap();
    assert!(!disk.to_string().contains("server_relay"));
    chosen = serde_json::from_value(json!({"server_relay":true})).unwrap();
    assert!(!chosen.server_relay);
    assert_eq!(member(&json!({"id":1}), 99), Some((1, false)));
    assert_eq!(
        member(&json!({"id":2,"relayCapable":true}), 99),
        Some((2, true))
    );
    assert_eq!(member(&json!({"id":99,"relayCapable":true}), 99), None);
    assert_eq!(member(&json!({"id":1,"isBot":true}), 99), None);
    assert!(Kind::parse(&json!({"source":"screen","kind":"audio"})).is_none());
    assert_eq!(
        Kind::parse(&json!({"source":"screen-audio","kind":"audio"})),
        Some(Kind::Game)
    );
}

#[test]
fn only_opus_and_vp8_are_advertised_and_acks_do_not_cross_calls() {
    let caps = json!({"codecs":[{"mimeType":"video/H264","preferredPayloadType":107,"clockRate":90000},
        {"mimeType":"video/VP8","preferredPayloadType":101,"clockRate":90000},
        {"mimeType":"audio/opus","preferredPayloadType":100,"channels":2,"clockRate":48000}]});
    let allowed = sdp::capabilities(&caps).unwrap();
    assert_eq!(allowed["codecs"].as_array().unwrap().len(), 2);
    assert!(!allowed.to_string().contains("264"));
    assert!(sdp::capabilities(&json!({"codecs":[]})).is_err());
    let (tx, mut rx) = oneshot::channel();
    let replies = Replies::default();
    replies.0.lock().unwrap().insert(5, tx);
    assert!(!Replies::default().receive(5, &json!({})));
    assert!(!replies.receive(4, &json!({})));
    assert!(replies.receive(5, &json!({"ok":true})));
    assert!(!replies.receive(5, &json!({})));
    assert_eq!(rx.try_recv().unwrap()["ok"], true);
}

#[test]
fn mixed_call_limits_count_new_direct_peers_separately() {
    let mut people = HashMap::new();
    for id in 1..=super::super::MAX_DIRECT as i64 {
        assert!(has_room(&people, id, false));
        people.insert(id, false);
    }
    assert!(has_room(&people, 1, false));
    assert!(!has_room(&people, 500, false));
    while people.len() < LIMIT {
        let id = people.len() as i64 + 1;
        assert!(has_room(&people, id, true));
        people.insert(id, true);
    }
    assert!(!has_room(&people, 500, true));
    assert!(has_room(&people, 99, true));
    people.remove(&1);
    assert!(has_room(&people, 500, false));
}
