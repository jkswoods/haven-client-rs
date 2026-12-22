use super::*;
use std::{net::TcpListener, sync::mpsc, thread, time::Instant};

#[test]
#[ignore = "manual local WebSocket dispatch benchmark"]
fn bench_realtime_commands() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let (tx, _events) = mpsc::channel();
    let (cmd, rx) = commands();
    let worker = thread::spawn(move || session(&host, "test".into(), tx, rx));
    let (stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut socket = tungstenite::accept(stream).unwrap();
    socket.send(Message::text("0{}")).unwrap();
    assert!(socket.read().unwrap().to_text().unwrap().starts_with("40"));
    socket.send(Message::text("40{}")).unwrap();
    assert_eq!(
        socket.read().unwrap().to_text().unwrap(),
        r#"42["get-channels"]"#
    );
    let mut times = Vec::new();
    for i in 0..36 {
        // Offset the send from the preceding command. The simulated server
        // sends nothing while waiting, so inbound traffic cannot wake us.
        thread::sleep(Duration::from_millis(4 + (i * 37) % 85));
        let body = json!({"index":i});
        let start = Instant::now();
        cmd.send(("probe", body)).unwrap();
        let next = socket.read().unwrap();
        let elapsed = start.elapsed();
        assert_eq!(
            next.to_text().unwrap(),
            format!(r#"42["probe",{{"index":{i}}}]"#)
        );
        if i >= 4 {
            times.push(elapsed);
        }
    }
    drop(cmd);
    worker.join().unwrap().unwrap();
    crate::bench::report("command", times);
}
