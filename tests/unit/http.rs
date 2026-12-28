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
    let good = r#"{"template":"{title}","fields":{"title":"Film"}}"#;
    let bad = r#"{"template":"{title}","fields":{}}"#;
    for (method, body, status, fragment) in [
        ("Plan", good, 200, r#""path":"Film""#),
        ("Plan", bad, 400, "invalid_argument"),
        ("Plan", good, 200, r#""path":"Film""#),
        (
            "Assess",
            r#"{"kind":"related","filesJson":["{}"]}"#,
            200,
            "groupJson",
        ),
        (
            "Assess",
            r#"{"filesJson":["bad"]}"#,
            400,
            "invalid_argument",
        ),
        (
            "Assess",
            r#"{"filesJson":["false"]}"#,
            400,
            "invalid_argument",
        ),
        (
            "Destinations",
            r#"{"releases":[{"title":"Film","naming":"{flat}{title}"},{"title":"Show","season":"1","episode":"3","naming":"{title}"}]}"#,
            200,
            r#""paths":["Film","Show/Season 1/Show.S1E3"]"#,
        ),
        (
            "Destinations",
            r#"{"releases":[{"title":"../Film","naming":"{title}"}]}"#,
            400,
            "invalid_argument",
        ),
        (
            "Compare",
            r#"{"groups":[{"kind":"related","files":[{"name":"extended","infoJson":"{\"duration\":60,\"width\":720,\"height\":360}"},{"name":"extended","infoJson":"{\"duration\":60,\"width\":1920,\"height\":1080}"}]},{"kind":"exact","files":[{"damaged":true,"infoJson":"{}"}]}]}"#,
            200,
            r#""keep":1"#,
        ),
        (
            "Compare",
            r#"{"groups":[{"files":[{"infoJson":"bad"}]}]}"#,
            400,
            "invalid_argument",
        ),
    ] {
        let (mut client, socket) = duplex(8192);
        tx.send(socket).await.unwrap();
        let request = format!(
            "POST /mymedia.organizer.v1.OrganizerService/{method} HTTP/1.1\r\nHost: localhost\r\nConnect-Protocol-Version: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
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
