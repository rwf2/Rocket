#![forbid(unsafe_code)]

use std::pin::Pin;
use std::task::{Context, Poll};

use rocket::local::asynchronous::Client;
use rocket::response::{self, Responder};
use rocket::tokio::io::{AsyncRead, ReadBuf};
use rocket::{Request, Response};

/// A response body that borrows the request's URI path and reads it on drop.
struct Body<'r>(&'r str);

impl Drop for Body<'_> {
    fn drop(&mut self) {
        assert_eq!(self.0, "/owned-request-path");
    }
}

impl AsyncRead for Body<'_> {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>)
        -> Poll<std::io::Result<()>>
    {
        Poll::Ready(Ok(()))
    }
}

/// `Responder<'r, 'r>`: the response may borrow from the request.
struct Borrowing;

impl<'r> Responder<'r, 'r> for Borrowing {
    fn respond_to(self, req: &'r Request<'_>) -> response::Result<'r> {
        Response::build().streamed_body(Body(req.uri().path().as_str())).ok()
    }
}

#[rocket::get("/<_..>")]
fn handler() -> Borrowing {
    Borrowing
}

#[test]
fn response_drops_before_its_request() {
    // Use a runtime without I/O so the test can run under Miri.
    let runtime = rocket::tokio::runtime::Builder::new_current_thread().build().unwrap();
    runtime.block_on(async {
        let rocket = rocket::custom(rocket::Config::debug_default());
        let client = Client::untracked(rocket.mount("/", rocket::routes![handler])).await.unwrap();
        let response = client.get(String::from("/owned-request-path")).dispatch().await;
        drop(response);
    });
}
