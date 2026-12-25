#[macro_use] extern crate rocket;

use rocket::request::FlashMessage;
use rocket::response::Flash;
use rocket::local::blocking::Client;
use rocket::http::{Cookie, Status};

const MESSAGES: &[(&str, &str)] = &[
    ("", ""), ("", "message"), ("kind", ""), ("é:🌍", "雪:🙂"), (":", "::"),
];

#[get("/set/<i>")]
fn set(i: usize) -> Flash<()> {
    Flash::new((), MESSAGES[i].0, MESSAGES[i].1)
}

#[get("/")]
fn flash(flash: FlashMessage<'_>) -> String {
    format!("{}|{}", flash.kind(), flash.message())
}

#[get("/optional")]
fn optional(flash: Option<FlashMessage<'_>>) -> &'static str {
    flash.map_or("none", |_| "some")
}

fn get(client: &Client, uri: &'static str, value: &str) -> (Status, Option<String>) {
    let cookie = Cookie::new("_flash", value.to_string());
    let response = client.get(uri).cookie(cookie).dispatch();
    (response.status(), response.into_string())
}

#[test]
fn flash_cookie_length_not_on_char_boundary() {
    let client = Client::debug_with(routes![flash, optional]).unwrap();

    // `_flash=1:%C3%A9`: the length prefix lands inside the `é`.
    assert_eq!(get(&client, "/", "1:\u{e9}").0, Status::BadRequest);
    assert_eq!(get(&client, "/optional", "1:\u{e9}").1.unwrap(), "none");

    assert_eq!(get(&client, "/", "5:errorboom").1.unwrap(), "error|boom");
    assert_eq!(get(&client, "/", "2:\u{e9}\u{fc}").1.unwrap(), "\u{e9}|\u{fc}");
}

#[test]
fn flash_cookie_length_at_every_offset() {
    let client = Client::debug_with(routes![flash, optional]).unwrap();

    // Characters of one, two, three, and four bytes, and the delimiter.
    let string = "a\u{e9}\u{96ea}\u{1f30d}:";
    for len in 0..=string.len() + 1 {
        let value = format!("{len}:{string}");
        if string.is_char_boundary(len) && len <= string.len() {
            let expected = format!("{}|{}", &string[..len], &string[len..]);
            assert_eq!(get(&client, "/", &value), (Status::Ok, Some(expected)), "{len}");
            assert_eq!(get(&client, "/optional", &value).1.unwrap(), "some", "{len}");
        } else {
            assert_eq!(get(&client, "/", &value).0, Status::BadRequest, "{len}");
            assert_eq!(get(&client, "/optional", &value).1.unwrap(), "none", "{len}");
        }
    }

    // Values without a delimiter or with an invalid length.
    let overflow = format!("{}0:", usize::MAX);
    for value in ["", "no delimiter", ":", "n:kind", "-1:kind", &overflow] {
        assert_eq!(get(&client, "/", value).0, Status::BadRequest, "{value}");
        assert_eq!(get(&client, "/optional", value).1.unwrap(), "none", "{value}");
    }
}

#[test]
fn flash_cookie_round_trips() {
    let client = Client::debug_with(routes![set, flash]).unwrap();
    for (i, (kind, message)) in MESSAGES.iter().enumerate() {
        assert_eq!(client.get(format!("/set/{i}")).dispatch().status(), Status::Ok);
        let response = client.get("/").dispatch();
        assert_eq!(response.into_string().unwrap(), format!("{kind}|{message}"));
    }
}
