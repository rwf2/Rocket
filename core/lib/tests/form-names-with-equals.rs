#[macro_use] extern crate rocket;

use std::sync::mpsc;
use std::time::Duration;

use rocket::form::{Contextual, Form, FromForm};
use rocket::form::name::{Name, NameView};
use rocket::http::{ContentType, Status};
use rocket::local::blocking::Client;

#[derive(FromForm)]
struct Order {
    quantity: u8,
}

#[post("/", data = "<form>")]
fn form(form: Form<Contextual<'_, Order>>) -> String {
    form.value.as_ref().map_or("none".into(), |order| order.quantity.to_string())
}

#[get("/?<query..>")]
fn query(query: Contextual<'_, Order>) -> String {
    query.value.as_ref().map_or("none".into(), |order| order.quantity.to_string())
}

/// Dispatches a request on another thread: a request that never returns
/// fails the test instead of hanging it.
fn dispatch<F>(f: F) -> (Status, String)
    where F: FnOnce(&Client) -> (Status, String) + Send + 'static
{
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let client = Client::debug_with(routes![form, query]).unwrap();
        let _ = tx.send(f(&client));
    });

    rx.recv_timeout(Duration::from_secs(10)).expect("request did not return")
}

#[test]
fn keys_end() {
    for name in ["=x", "a[b]=c", "a.b=c", "=", "==", "a[=]", "[=", ".=.="] {
        assert!(Name::new(name).keys().take(64).count() < 64, "{name:?}");
        assert!(Name::new(name).prefixes().take(64).count() < 64, "{name:?}");
    }

    let mut view = NameView::new("a[b]=c.d");
    let mut keys = vec![];
    for _ in 0..8 {
        keys.push(view.key_lossy().as_str());
        view.shift();
    }

    assert_eq!(keys, ["a", "b", "=c", "d", "", "", "", ""]);
}

#[test]
fn form_fields() {
    for (body, expected) in [
        ("%3D=1&quantity=1", (Status::Ok, "1")),
        ("quantity=2&%3D%3D=%3D", (Status::Ok, "2")),
        ("a%5Bb%5D%3Dc=1", (Status::Ok, "none")),
        ("%3D", (Status::Ok, "none")),
    ] {
        let (status, string) = dispatch(move |client| {
            let response = client.post("/").header(ContentType::Form).body(body).dispatch();
            (response.status(), response.into_string().unwrap())
        });

        assert_eq!((status, &*string), expected, "{body}");
    }
}

#[test]
fn query_fields() {
    let (status, string) = dispatch(|client| {
        let response = client.get("/?%3D=1&quantity=3").dispatch();
        (response.status(), response.into_string().unwrap())
    });

    assert_eq!((status, &*string), (Status::Ok, "3"));
}

#[test]
fn multipart_fields() {
    let (status, string) = dispatch(|client| {
        let body = "--X\r\nContent-Disposition: form-data; name=\"=x\"\r\n\r\n1\r\n\
            --X\r\nContent-Disposition: form-data; name=\"quantity\"\r\n\r\n4\r\n--X--\r\n";

        let content_type = "multipart/form-data; boundary=X".parse::<ContentType>().unwrap();
        let response = client.post("/").header(content_type).body(body).dispatch();
        (response.status(), response.into_string().unwrap())
    });

    assert_eq!((status, &*string), (Status::Ok, "4"));
}
