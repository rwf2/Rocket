#[macro_use] extern crate rocket;

use std::io;
use std::pin::Pin;
use std::time::Duration;

use rocket::{Request, Response};
use rocket::data::{IoHandler, IoStream};
use rocket::fairing::AdHoc;
use rocket::http::Header;
use rocket::response::{self, Responder};
use rocket::tokio::io::{AsyncReadExt, AsyncWriteExt};
use rocket::tokio::{net::TcpStream, sync::oneshot, time::timeout};

struct Raw;

#[rocket::async_trait]
impl IoHandler for Raw {
    async fn io(self: Pin<Box<Self>>, mut io: IoStream) -> io::Result<()> {
        io.write_all(b"upgraded").await?;
        io.shutdown().await
    }
}

impl<'r> Responder<'r, 'r> for Raw {
    fn respond_to(self, _: &'r Request<'_>) -> response::Result<'r> {
        Response::build()
            .sized_body(None, io::Cursor::new("not upgraded"))
            .upgrade("raw", self)
            .ok()
    }
}

#[get("/")]
fn upgrade() -> Raw {
    Raw
}

/// Sends `request` and returns the response, in lowercase, read to its end.
async fn send(port: u16, request: String) -> String {
    let mut tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    tcp.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    timeout(Duration::from_secs(3), tcp.read_to_end(&mut response)).await.unwrap().unwrap();
    String::from_utf8(response).unwrap().to_ascii_lowercase()
}

#[rocket::async_test]
async fn upgrade_requires_connection_header() {
    let (tx, rx) = oneshot::channel();
    let mut config = rocket::Config { port: 0, ..rocket::Config::debug_default() };
    config.shutdown.ctrlc = false;
    let app = rocket::custom(config).mount("/", routes![upgrade])
        .attach(AdHoc::on_request("synthetic headers", |req, _| Box::pin(async move {
            if req.headers().contains("X-Fairing") {
                req.replace_header(Header::new("Connection", "Upgrade"));
                req.replace_header(Header::new("Upgrade", "raw"));
            } else if req.headers().contains("X-Veto") {
                req.replace_header(Header::new("Connection", "close"));
            }
        })))
        .attach(AdHoc::on_liftoff("port", |r| Box::pin(async move {
            tx.send((r.config().port, r.shutdown())).unwrap();
        })));

    let server = rocket::tokio::spawn(app.launch());
    let (port, shutdown) = rx.await.unwrap();

    // The client asked to upgrade. A `101` has no body nor `Content-Length`.
    for connection in ["Upgrade", "keep-alive, upgrade", "UPGRADE", "keep-alive,\tupgrade \t"] {
        let headers = format!("Host: a\r\nConnection: {connection}\r\nUpgrade: raw");
        let response = send(port, format!("GET / HTTP/1.1\r\n{headers}\r\n\r\n")).await;
        assert!(response.starts_with("http/1.1 101"), "{response}");
        assert!(!response.contains("content-length"), "{response}");
        assert!(!response.contains("transfer-encoding"), "{response}");
        assert!(response.ends_with("\r\n\r\nupgraded"), "{response}");
    }

    // A fairing can select any one of the protocols the client offered.
    let headers = "Connection: Upgrade\r\nUpgrade: other, RAW\r\nX-Fairing: true";
    let response = send(port, format!("GET / HTTP/1.1\r\nHost: a\r\n{headers}\r\n\r\n")).await;
    assert!(response.starts_with("http/1.1 101"), "{response}");
    assert!(response.ends_with("\r\n\r\nupgraded"), "{response}");

    // A missing or invalid upgrade request is ignored.
    for headers in [
        "Upgrade: raw\r\n",
        "Connection: keep-alive\r\nUpgrade: raw\r\n",
        "Connection: upgraded\r\nUpgrade: raw\r\n",
        // Only spaces and tabs are whitespace: this is some other option.
        "Connection: \u{a0}upgrade\r\nUpgrade: raw\r\n",
        "Connection: Upgrade\r\nUpgrade: \u{a0}raw\r\n",
        // A fairing can't ask for an upgrade on the client's behalf.
        "X-Fairing: true\r\n",
        "X-Fairing: true\r\nUpgrade: raw\r\n",
        "X-Fairing: true\r\nConnection: Upgrade\r\nUpgrade: other\r\n",
        // It can, however, prevent an upgrade.
        "X-Veto: true\r\nConnection: Upgrade\r\nUpgrade: raw\r\n",
        "",
    ] {
        let headers = format!("Host: a\r\n{headers}Connection: close");
        let response = send(port, format!("GET / HTTP/1.1\r\n{headers}\r\n\r\n")).await;
        assert!(response.starts_with("http/1.1 200"), "{headers:?}: {response}");
        assert!(response.contains("content-length: 12"), "{headers:?}: {response}");
        assert!(response.ends_with("not upgraded"), "{headers:?}: {response}");
    }

    // HTTP/1.0 connections can't be upgraded.
    let headers = "Connection: Upgrade\r\nUpgrade: raw";
    let response = send(port, format!("GET / HTTP/1.0\r\n{headers}\r\n\r\n")).await;
    assert!(response.starts_with("http/1.0 200"), "{response}");
    assert!(response.ends_with("not upgraded"), "{response}");
    shutdown.notify();
    server.await.unwrap().unwrap();

    // A local request has no connection to upgrade.
    let client = rocket::local::asynchronous::Client::untracked(
        rocket::custom(rocket::Config::debug_default()).mount("/", routes![upgrade])
    ).await.unwrap();
    let request = client.get("/").header(Header::new("Connection", "Upgrade"))
        .header(Header::new("Upgrade", "raw"));
    let response = request.dispatch().await;
    assert_eq!(response.status(), rocket::http::Status::Ok);
    assert_eq!(response.into_string().await.as_deref(), Some("not upgraded"));
}
