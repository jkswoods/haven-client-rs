use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Voice,
    Guests,
    Microphone,
    Screen,
    Incoming,
    Inbox,
    Channels,
    Sending,
    Connection,
}

impl Group {
    pub const LIST: [(Self, &'static str); 9] = [
        (Self::Voice, "Joining and leaving"),
        (Self::Guests, "Other people in calls"),
        (Self::Microphone, "Mic and headphones"),
        (Self::Screen, "Screen sharing"),
        (Self::Incoming, "Incoming calls"),
        (Self::Inbox, "DMs, replies, mentions"),
        (Self::Channels, "Other channel activity"),
        (Self::Sending, "Sending messages"),
        (Self::Connection, "Connection and errors"),
    ];
}

// The manifest is exhaustive. Settings, routing and the embedded PCM all use
// the same list, so every action can be auditioned without triggering it.
macro_rules! sounds {
    ($($name:ident, $group:ident, $title:literal, $file:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Cue { $($name,)+ }
        impl Cue {
            pub const ALL: &'static [Self] = &[$(Self::$name,)+];
            pub fn group(self) -> Group {match self {$( Self::$name => Group::$group, )+}}
            pub fn title(self) -> &'static str {match self {$( Self::$name => $title, )+}}
            fn wav(self) -> &'static [u8] {match self {$(
                Self::$name => include_bytes!(concat!("../../assets/sounds/", $file, ".wav")),
            )+}}
        }
    };
}
sounds! {
    Join, Voice, "Join call", "join";
    Leave, Voice, "Leave call", "leave";
    Arrive, Guests, "Someone joins", "arrive";
    Depart, Guests, "Someone leaves", "depart";
    Mute, Microphone, "Mute", "mute";
    Unmute, Microphone, "Unmute", "unmute";
    Deafen, Microphone, "Deafen", "deafen";
    Undeafen, Microphone, "Undeafen", "undeafen";
    Share, Screen, "Start sharing", "share";
    StopShare, Screen, "Stop sharing", "stop-share";
    Stream, Screen, "Someone shares", "stream";
    EndStream, Screen, "Share ends", "end-stream";
    Watch, Screen, "Start watching", "watch";
    Close, Screen, "Stop watching", "close";
    Incoming, Incoming, "Incoming call", "incoming";
    Direct, Inbox, "Direct message", "direct";
    Mention, Inbox, "Mention", "mention";
    Reply, Inbox, "Reply", "reply";
    Message, Channels, "New message", "message";
    Sent, Sending, "Sent", "sent";
    Upload, Sending, "File sent", "upload";
    Offline, Connection, "Disconnected", "offline";
    Online, Connection, "Reconnected", "online";
    Error, Connection, "Error", "error";
}

impl Cue {
    pub fn priority(self) -> u8 {
        match self {
            Self::Incoming => 7,
            Self::Offline | Self::Online => 6,
            Self::Join
            | Self::Leave
            | Self::Mute
            | Self::Unmute
            | Self::Deafen
            | Self::Undeafen
            | Self::Share
            | Self::StopShare => 5,
            Self::Direct | Self::Mention | Self::Reply | Self::Error => 4,
            Self::Sent | Self::Upload | Self::Watch | Self::Close => 3,
            Self::Arrive | Self::Depart | Self::Stream | Self::EndStream => 2,
            Self::Message => 1,
        }
    }
    // All bundled cues are canonical 24 kHz 16-bit PCM mono. The fixed header
    // and format are tested below. No downloaded files go through this path.
    pub fn samples(self) -> impl Iterator<Item = f32> {
        let mut prev = 0.;
        self.wav()[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(move |b| {
                let next = i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.;
                let pair = [(prev + next) * 0.5, next];
                prev = next;
                pair
            })
    }
}

#[test]
fn cues_are_short_distinct_pcm_without_metadata_or_clipping() {
    let mut unique = std::collections::HashSet::new();
    for cue in Cue::ALL {
        let raw = cue.wav();
        assert!(unique.insert(raw));
        assert_eq!(&raw[..4], b"RIFF");
        assert_eq!(&raw[8..16], b"WAVEfmt ");
        assert_eq!(&raw[16..24], &[16, 0, 0, 0, 1, 0, 1, 0]);
        assert_eq!(&raw[24..28], &24000_u32.to_le_bytes());
        assert_eq!(&raw[32..36], &[2, 0, 16, 0]);
        assert_eq!(&raw[36..40], b"data");
        assert_eq!(&raw[40..44], &((raw.len() - 44) as u32).to_le_bytes());
        let pcm = cue.samples().collect::<Vec<_>>();
        assert!((4800..48000).contains(&pcm.len()), "{cue:?}");
        let peak = pcm.iter().map(|v| v.abs()).fold(0., f32::max);
        let rms = (pcm.iter().map(|v| v * v).sum::<f32>() / pcm.len() as f32).sqrt();
        assert!(
            (0.1..0.5).contains(&peak) && (0.035..0.115).contains(&rms),
            "{cue:?}"
        );
        assert!(pcm[0] == 0. && pcm.last() == Some(&0.));
    }
    for (group, _) in Group::LIST {
        assert!(Cue::ALL.iter().any(|c| c.group() == group));
    }
}
