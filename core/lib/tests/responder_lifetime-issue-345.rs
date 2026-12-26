#![allow(dead_code)] // This test is only here so that we can ensure it compiles.
#![allow(mismatched_lifetime_syntaxes)] // The elided lifetimes are part of the test.

#[macro_use] extern crate rocket;

use rocket::{Request, State};
use rocket::response::{Responder, Result};
use rocket::response::stream::{ByteStream, Event, EventStream, One, ReaderStream, TextStream};

struct SomeState;

pub struct CustomResponder<'r, R> {
    responder: R,
    state: &'r SomeState,
}

impl<'r, 'o: 'r, R: Responder<'r, 'o>> Responder<'r, 'o> for CustomResponder<'r, R> {
    fn respond_to(self, req: &'r Request<'_>) -> Result<'o> {
        self.responder.respond_to(req)
    }
}

#[get("/unit_state")]
fn unit_state(state: &State<SomeState>) -> CustomResponder<()> {
    CustomResponder { responder: (), state: &*state }
}

#[get("/string_state")]
fn string_state(state: &State<SomeState>) -> CustomResponder<String> {
    CustomResponder { responder: "".to_string(), state: &*state }
}

#[derive(Responder)]
enum StreamResponse<'a> {
    Reader(ReaderStream<One<&'a [u8]>>),
    Bytes(ByteStream<One<&'a [u8]>>),
    Text(TextStream<One<&'a str>>),
    Events(EventStream<One<Event>>),
}
