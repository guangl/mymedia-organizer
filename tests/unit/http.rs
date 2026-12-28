use super::serve;
use axum::serve::Listener;
use std::{io, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex},
    sync::{mpsc, oneshot},
    time::timeout,
};

struct Connections(mpsc::Receiver<DuplexStream>);

impl Listener for Connections {
    type Io = DuplexStream;
    type Addr = &'static str;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        (self.0.recv().await.unwrap(), "client")
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok("memory")
    }
}

#[tokio::test]
async fn http_contract() {
    let (tx, rx) = mpsc::channel(1);
    let (stop, done) = oneshot::channel();
    let server = tokio::spawn(serve(Ok(Connections(rx)), async move {
        done.await.unwrap();
        Ok(())
    }));
    let good = r#"{"action":"plan","template":"{title}","fields":{"title":"Film"}}"#;
    let bad = r#"{"action":"plan","template":"{title}","fields":{}}"#;
    for (body, status, fragment) in [
        (good, 200, r#""path":"Film""#),
        (bad, 422, "error"),
        (good, 200, r#""path":"Film""#),
    ] {
        let (mut client, socket) = duplex(8192);
        tx.send(socket).await.unwrap();
        let request = format!(
            "POST /v1/organizer HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        client.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        timeout(Duration::from_secs(5), client.read_to_string(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status} ")),
            "{response}"
        );
        assert!(response.contains(fragment), "{response}");
    }
    stop.send(()).unwrap();
    timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
