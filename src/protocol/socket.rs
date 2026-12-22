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
        // Tungstenite queues the frame even when the socket blocks. Flush
        // the remainder on readiness without submitting a second command.
        match io_result(self.ws.send(Message::Text(text.into()))) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => timeout(
                Duration::from_secs(10),
                self.ready
                    .async_io(Interest::WRITABLE, || io_result(self.ws.flush())),
            )
            .await
            .map_err(|_| LOST)?
            .map_err(|_| LOST),
            result => result.map_err(|_| LOST),
        }
    }

    pub fn close(&mut self) {
        let _ = self.ws.close(None);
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
}
