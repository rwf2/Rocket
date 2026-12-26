#[macro_use] extern crate rocket;

use std::time::Duration;

use rocket::Config;
use rocket::fairing::AdHoc;
use rocket::tokio::io::{AsyncReadExt, AsyncWriteExt};
use rocket::tokio::{net::TcpStream, sync::oneshot, time::timeout};

#[get("/")]
fn index() -> &'static str {
    "hi"
}

async fn launch(mut config: Config) -> (u16, rocket::Shutdown, impl std::future::Future) {
    config.port = 0;
    config.shutdown.ctrlc = false;

    let (tx, rx) = oneshot::channel();
    let rocket = rocket::custom(config).mount("/", routes![index])
        .attach(AdHoc::on_liftoff("Send Port and Shutdown", |rocket| Box::pin(async move {
            tx.send((rocket.config().port, rocket.shutdown())).unwrap();
        })));

    let server = rocket::tokio::spawn(rocket.launch());
    let (port, shutdown) = rx.await.unwrap();
    (port, shutdown, async move { server.await.unwrap().unwrap(); })
}

#[rocket::async_test]
async fn http1_header_timeout() {
    let mut config = Config::debug_default();
    config.http1.header_timeout = 1;
    let (port, shutdown, server) = launch(config).await;

    // Time out both an incomplete request and the wait for a second request.
    let mut partial = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let mut idle = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    partial.write_all(b"GET / HTTP/1.1\r\nHost: ").await.unwrap();
    idle.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").await.unwrap();

    let mut response = String::new();
    timeout(Duration::from_secs(5), async {
        partial.read_to_string(&mut response).await.unwrap();
        assert!(response.is_empty());
        idle.read_to_string(&mut response).await.unwrap();
        assert!(response.ends_with("\r\n\r\nhi"));
    }).await.unwrap();

    shutdown.notify();
    server.await;
}

#[cfg(feature = "http2")]
#[rocket::async_test]
async fn http2_limits() {
    use hyper::StatusCode;
    use rocket::data::ToByteUnit;

    // A request with 40KiB of headers exceeds the default 32KiB limit.
    let mut config = Config::debug_default();
    check_http2_limits(config.clone(), 200, StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE).await;

    config.http2.max_streams = 3;
    config.http2.header_limit = 64.kibibytes();
    check_http2_limits(config, 3, StatusCode::OK).await;
}

#[cfg(feature = "http2")]
async fn check_http2_limits(config: Config, max_streams: usize, status: hyper::StatusCode) {
    use http_body_util::{BodyExt, Empty};
    use hyper::body::Bytes;
    use hyper_util::rt::{TokioExecutor, TokioIo};

    let (port, shutdown, server) = launch(config).await;

    let tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (mut client, mut connection) = hyper::client::conn::http2::handshake(
        TokioExecutor::new(), TokioIo::new(tcp)
    ).await.unwrap();

    let request = hyper::Request::builder()
        .uri("http://localhost/")
        .header("X-Large", "a".repeat(40 * 1024))
        .body(Empty::<Bytes>::new()).unwrap();

    let response = async {
        let response = client.send_request(request).await.unwrap();
        assert_eq!(response.status(), status);
        if status == hyper::StatusCode::OK {
            assert_eq!(response.collect().await.unwrap().to_bytes(), "hi");
        }
    };

    rocket::tokio::select! {
        result = timeout(Duration::from_secs(5), response) => result.unwrap(),
        result = &mut connection => panic!("connection ended early: {result:?}"),
    }

    assert_eq!(connection.current_max_send_streams(), max_streams);
    shutdown.notify();
    connection.await.unwrap();
    server.await;
}
