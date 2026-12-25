//! Pass media through the standard RTCP chain and honour browser requests
//! for a new keyframe, including after a participant switches screens.
use crate::voice::screen::Source;
use rtc::{
    interceptor::{Interceptor, Packet, StreamInfo, TaggedPacket},
    rtcp::payload_feedbacks::{
        full_intra_request::FullIntraRequest, picture_loss_indication::PictureLossIndication,
    },
    sansio::Protocol,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, Weak},
    time::Instant,
};

pub(super) type Target = Arc<Mutex<[Weak<Source>; 2]>>;

#[derive(Default)]
pub(super) struct Refresh {
    target: Target,
    incoming: VecDeque<TaggedPacket>,
    outgoing: VecDeque<TaggedPacket>,
}

impl Refresh {
    pub fn new(target: Target) -> Self {
        Self {
            target,
            ..Default::default()
        }
    }
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for Refresh {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = webrtc::error::Error;
    type Time = Instant;
    fn handle_read(&mut self, packet: TaggedPacket) -> Result<(), Self::Error> {
        if let Packet::Rtcp(items) = &packet.message.packet {
            if items.iter().any(|item| {
                item.as_any().is::<PictureLossIndication>()
                    || item.as_any().is::<FullIntraRequest>()
            }) {
                if let Ok(sources) = self.target.lock() {
                    for source in sources.iter().filter_map(Weak::upgrade) {
                        source.keyframe();
                    }
                }
            }
        }
        self.incoming.push_back(packet);
        Ok(())
    }
    fn poll_read(&mut self) -> Option<Self::Rout> {
        self.incoming.pop_front()
    }
    fn handle_write(&mut self, packet: TaggedPacket) -> Result<(), Self::Error> {
        self.outgoing.push_back(packet);
        Ok(())
    }
    fn poll_write(&mut self) -> Option<Self::Wout> {
        self.outgoing.pop_front()
    }
}
impl Interceptor for Refresh {
    fn bind_local_stream(&mut self, _: &StreamInfo) {}
    fn bind_remote_stream(&mut self, _: &StreamInfo) {}
    fn unbind_local_stream(&mut self, _: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _: &StreamInfo) {}
}
