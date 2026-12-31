use std::net::TcpListener;

use rocket::config::Config;
use rocket::error::ErrorKind;
use rocket::figment::Figment;

#[rocket::async_test]
async fn bind_error_reports_configured_port() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let config = Figment::from(Config::debug_default()).merge(("port", addr.port()));

    let error = rocket::custom(config).launch().await.unwrap_err();
    let ErrorKind::Bind(Some(endpoint), _) = error.kind() else { panic!("{error:?}") };
    assert_eq!(endpoint.tcp(), Some(addr));
}
