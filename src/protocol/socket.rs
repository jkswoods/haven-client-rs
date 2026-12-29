//! Keep tungstenite and the platform TLS stream as the sole owner of framing
//! and buffering. A duplicate socket handle supplies readiness notifications
//! to the existing session thread. It never reads or writes application data.
use std::{io, net::TcpStream, time::Duration};
use tokio::{io::Interest, time::timeout};
use tungstenite::{stream::MaybeTlsStream, Message, WebSocket};

const LOST: &str = "Connection lost. Please reconnect.";
const CONFIG: &str = "Socket configuration failed.";
type Stream = WebSocket<MaybeTlsStream<TcpStream>>;

pub(super) struct Socket {
    ws: Stream,
    ready: tokio::net::TcpStream,
}

fn io_result<T>(result: tungstenite::Result<T>) -> io::Result<T> {
    result.map_err(|err| match err {
        tungstenite::Error::Io(e) => e,
        _ => io::Error::other(LOST),
    })
}

impl Socket {
    pub fn new(ws: Stream) -> Result<Self, &'static str> {
        let tcp = match ws.get_ref() {
            MaybeTlsStream::Plain(tcp) => tcp,
            MaybeTlsStream::NativeTls(tls) => tls.get_ref(),
            _ => return Err("Unsupported transport."),
        };
        tcp.set_nonblocking(true).map_err(|_| CONFIG)?;
        let ready = tcp
            .try_clone()
            .and_then(tokio::net::TcpStream::from_std)
            .map_err(|_| CONFIG)?;
        Ok(Self { ws, ready })
    }

    pub async fn read(&mut self) -> Result<Message, &'static str> {
        // TLS or tungstenite may already have buffered subsequent frames.
        // Always drain them before waiting for a fresh OS readiness edge.
        let mut read = || io_result(self.ws.read());
        match read() {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                self.ready.async_io(Interest::READABLE, read).await
            }
            other => other,
        }
        .map_err(|_| LOST)
    }

    pub async fn send(
        &mut self,
        text: impl Into<tungstenite::Utf8Bytes>,
    ) -> Result<(), &'static str> {
        self.send_frame(Message::Text(text.into()), Duration::from_secs(10))
            .await
    }

    async fn send_frame(&mut self, frame: Message, limit: Duration) -> Result<(), &'static str> {
        // Tungstenite queues the frame even when the socket blocks. Flush
        // the remainder on readiness without submitting the frame twice.
        match io_result(self.ws.send(frame)) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => timeout(
                limit,
                self.ready
                    .async_io(Interest::WRITABLE, || io_result(self.ws.flush())),
            )
            .await
            .map_err(|_| LOST)?
            .map_err(|_| LOST),
            result => result.map_err(|_| LOST),
        }
    }

    pub async fn close(mut self) {
        // A full send buffer can also queue the close frame. Give it a
        // short chance to drain without holding a cancelled session open.
        let _ = self
            .send_frame(Message::Close(None), Duration::from_secs(2))
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{commands, request, session, Event};
    use serde_json::json;
    use std::{net::TcpListener, sync::mpsc, thread};

    #[test]
    fn buffered_frames_and_outgoing_commands_share_one_connection() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let (tx, events) = mpsc::channel();
        let (cmd, rx) = commands();
        let worker = thread::spawn(move || session(&host, "test".into(), tx, rx));
        let (stream, _) = listener.accept().unwrap();
        let wait = Duration::from_secs(5);
        stream.set_read_timeout(Some(wait)).unwrap();
        stream.set_write_timeout(Some(wait)).unwrap();
        let mut server = tungstenite::accept(stream).unwrap();
        server.send(Message::text("0{}")).unwrap();
        assert_eq!(
            server.read().unwrap(),
            Message::text(r#"40{"token":"test"}"#)
        );
        server.send(Message::text("40{}")).unwrap();
        assert_eq!(
            server.read().unwrap(),
            Message::text(r#"42["get-channels"]"#)
        );
        // Deliver multiple messages with one flush. The worker must drain
        // the WebSocket buffer even if TCP has no more bytes to deliver.
        for i in 0..64 {
            server
                .write(Message::text(format!(r#"42["sequence",{i}]"#)))
                .unwrap();
        }
        server.send(Message::text("2")).unwrap();
        for i in 0..64 {
            assert!(
                matches!(events.recv_timeout(wait), Ok(Event::Packet(v)) if v == json!(["sequence",i]))
            );
        }
        assert_eq!(server.read().unwrap(), Message::text("3"));
        let (id, command) = request("probe", json!(42));
        let voice = cmd.clone();
        cmd.send(command).unwrap();
        drop(cmd);
        assert_eq!(server.read().unwrap(), Message::text(r#"421["probe",42]"#));
        server.send(Message::text("431[true]")).unwrap();
        assert!(
            matches!(events.recv_timeout(wait), Ok(Event::Reply(key, v)) if key == id && v == true)
        );
        voice.send(("voice-leave", json!({}))).unwrap();
        drop(voice);
        assert_eq!(
            server.read().unwrap(),
            Message::text(r#"42["voice-leave",{}]"#)
        );
        assert!(matches!(server.read().unwrap(), Message::Close(_)));
        worker.join().unwrap().unwrap();
    }

    #[test]
    fn a_slow_reader_gets_each_large_command_once_in_order() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let (tx, _events) = mpsc::channel();
        let (cmd, rx) = commands();
        let worker = thread::spawn(move || session(&host, "test".into(), tx, rx));
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut server = tungstenite::accept(stream).unwrap();
        let payload = "x".repeat(512 * 1024);
        for n in 0..10 {
            cmd.send(("burst", json!([n, payload]))).unwrap();
        }
        drop(cmd);
        thread::sleep(Duration::from_millis(60));
        for n in 0..10 {
            assert_eq!(
                server.read().unwrap(),
                Message::text(format!(r#"42["burst",[{n},"{payload}"]]"#))
            );
        }
        assert!(matches!(server.read().unwrap(), Message::Close(_)));
        worker.join().unwrap().unwrap();
    }

    #[tokio::test]
    async fn closing_drains_queued_bytes_before_dropping_a_backed_up_socket() {
        use tungstenite::protocol::{Role, WebSocketConfig};

        // Force the final flush to carry more than a loopback send buffer.
        // Normal commands flush eagerly, so stage one frame directly.
        const BYTES: usize = 8 * 1024 * 1024;
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let tcp = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut client = Socket::new(WebSocket::from_raw_socket(
            MaybeTlsStream::Plain(tcp),
            Role::Client,
            Some(WebSocketConfig::default().write_buffer_size(BYTES + 256)),
        ))
        .unwrap();
        client.ws.write(Message::binary(vec![42; BYTES])).unwrap();
        let read = move || {
            let mut server = WebSocket::from_raw_socket(peer, Role::Server, None);
            let Message::Binary(data) = server.read().unwrap() else {
                panic!("missing final payload");
            };
            assert_eq!(data.len(), BYTES);
            assert!(data.iter().all(|&b| b == 42));
            assert!(matches!(server.read().unwrap(), Message::Close(None)));
        };
        // Poll close first. The peer starts reading only after that first
        // write attempt, without relying on thread timing or sleeps.
        tokio::join!(biased; client.close(), async {
            tokio::task::spawn_blocking(read).await.unwrap()
        });
    }
}
