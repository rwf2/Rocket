#[macro_use] extern crate rocket;

use rocket::http::Status;
use rocket::http::ext::IntoOwned;
use rocket::http::uri::{Origin, Reference};
use rocket::local::blocking::Client;
use rocket::response::Redirect;

#[get("/origin?<path>&<query>")]
fn origin(path: &str, query: Option<&str>) -> Redirect {
    Redirect::to(Origin::new(path.to_string(), query.map(|q| q.to_string())))
}

#[get("/reference?<uri>")]
fn reference(uri: &str) -> Redirect {
    Redirect::to(Reference::parse(uri).unwrap().into_owned())
}

#[get("/parts")]
fn parts() -> Redirect {
    Redirect::to(Origin::new("/items/why?yes", Some("note=section#2")))
}

fn location(client: &Client, uri: String) -> String {
    let response = client.get(uri).dispatch();
    assert_eq!(response.status(), Status::SeeOther);
    response.headers().get_one("Location").unwrap().to_string()
}

#[test]
fn uris_are_written_as_is() {
    let client = Client::debug_with(routes![reference]).unwrap();
    for uri in [
        "/", "/a/b", "/a/b?c=d&e", "/a/b?c#frag", "/a%20b/c%2Fd", "/a/../b", "/a//b",
        "relative/path", "../up", "?only=query", "#frag", "", "/a?b=[c]&d={e}|f",
        "https://rocket.rs/a?b#c", "//rocket.rs/a", "mailto:a@b.c",
    ] {
        let encoded = uri.replace('%', "%25").replace('&', "%26").replace('#', "%23")
            .replace('?', "%3F").replace('+', "%2B");

        assert_eq!(location(&client, format!("/reference?uri={encoded}")), uri);
    }
}

#[test]
fn paths_do_not_redirect_to_other_servers() {
    let client = Client::debug_with(routes![origin, parts]).unwrap();
    for (path, expected) in [
        ("%2F%2Frocket.rs%2Fx", "/.//rocket.rs/x"),
        ("%2F%2F%2Frocket.rs", "/.///rocket.rs"),
        ("%2F%5Crocket.rs%2Fx", "/%5Crocket.rs/x"),
        ("%2Fa%20b%2Fc%0D%0Ad&query=e%20f", "/a%20b/c%0D%0Ad?e%20f"),
        ("%2Fa%2F%2Fb", "/a//b"),
        // A `%` is kept only if it starts a valid percent-encoding.
        ("%2F100%25%2F%2541%2F%25zz%2F%25", "/100%25/%41/%25zz/%25"),
        ("%2Fa%3Fb%23c&query=d%23e%3Ff", "/a%3Fb%23c?d%23e?f"),
        ("%2Fa&query=%22%3Cb%3E%22%7Bc%7D", "/a?%22%3Cb%3E%22{c}"),
    ] {
        assert_eq!(location(&client, format!("/origin?path={path}")), expected);
    }

    // Delimiters within a component are encoded.
    assert_eq!(location(&client, "/parts".into()), "/items/why%3Fyes?note=section%232");
}
