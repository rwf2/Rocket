#[macro_use] extern crate rocket;

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use rocket::form::{self, Contextual, Form, FromForm, Lenient, Strict};
use rocket::fs::TempFile;
use rocket::http::{ContentType, Status};
use rocket::local::blocking::Client;

#[derive(FromForm)]
struct Order<'r> {
    quantity: u8,
    note: Option<&'r str>,
}

#[derive(FromForm)]
struct Upload<'r> {
    title: &'r str,
    file: Option<TempFile<'r>>,
}

#[post("/derived", data = "<form>")]
fn derived(form: Form<Order<'_>>) -> String {
    format!("{} {:?}", form.quantity, form.note)
}

#[post("/strict", data = "<form>")]
fn strict(form: Form<Strict<Order<'_>>>) { let _ = form; }

#[post("/lenient", data = "<form>")]
fn lenient(form: Form<Lenient<Order<'_>>>) { let _ = form; }

#[post("/arc", data = "<form>")]
fn arc(form: Form<Arc<Order<'_>>>) { let _ = form; }

#[post("/vec", data = "<form>")]
fn vec(form: Form<Vec<&str>>) { let _ = form; }

#[post("/hash-map", data = "<form>")]
fn hash_map(form: Form<HashMap<&str, &str>>) { let _ = form; }

#[post("/btree-map", data = "<form>")]
fn btree_map(form: Form<BTreeMap<&str, &str>>) { let _ = form; }

#[post("/pair", data = "<form>")]
fn pair(form: Form<(u8, u8)>) { let _ = form; }

#[post("/range", data = "<form>")]
fn range(form: Form<Range<u8>>) { let _ = form; }

#[post("/scalar", data = "<form>")]
fn scalar(form: Form<u8>) { let _ = form; }

#[post("/option", data = "<form>")]
fn option(form: Form<Option<Order<'_>>>) -> &'static str {
    form.as_ref().map_or("none", |_| "some")
}

#[post("/result", data = "<form>")]
fn result(form: Form<form::Result<'_, Order<'_>>>) -> &'static str {
    form.as_ref().map_or("err", |_| "ok")
}

#[post("/contextual", data = "<form>")]
fn contextual(form: Form<Contextual<'_, Order<'_>>>) -> (Status, String) {
    let value = form.value.as_ref().map_or("none", |_| "some");
    (form.context.status(), format!("{value} {}", form.context.errors().count()))
}

#[post("/upload", data = "<form>")]
fn upload(form: Form<Upload<'_>>) -> String {
    format!("{} {:?}", form.title, form.file.as_ref().map(|file| file.len()))
}

fn client() -> Client {
    Client::debug_with(routes![
        derived, strict, lenient, arc, vec, hash_map, btree_map, pair, range, scalar,
        option, result, contextual, upload
    ]).unwrap()
}

fn post(client: &Client, uri: &str, body: &[u8]) -> (Status, String) {
    let content_type = "multipart/form-data; boundary=X".parse::<ContentType>().unwrap();
    let response = client.post(uri.to_string()).header(content_type).body(body).dispatch();
    (response.status(), response.into_string().unwrap_or_default())
}

fn part(disposition: &str, value: &[u8]) -> Vec<u8> {
    let mut part = format!("--X\r\nContent-Disposition: form-data; {disposition}\r\n\r\n")
        .into_bytes();

    part.extend(value);
    part.extend(b"\r\n");
    part
}

/// Returns three forms with `fields`: one that's complete, one that's cut
/// short in a part that follows, and one with a malformed part that follows.
fn forms(fields: &[(&str, &str)]) -> [Vec<u8>; 3] {
    let fields = fields.iter()
        .flat_map(|(name, value)| part(&format!("name=\"{name}\""), value.as_bytes()))
        .collect::<Vec<u8>>();

    let complete = [&fields[..], b"--X--\r\n"].concat();
    let cut_short = [&fields[..], &part("name=\"note\"", b"cut")[..20]].concat();
    let malformed = [&fields[..], b"--X\r\n\x01 not a header\r\n\r\nb\r\n--X--\r\n"].concat();
    [complete, cut_short, malformed]
}

#[test]
fn incomplete_forms_fail() {
    let client = client();
    for (uri, fields) in [
        ("/derived", &[("quantity", "7")][..]),
        ("/strict", &[("quantity", "7")]),
        ("/lenient", &[("quantity", "7")]),
        ("/arc", &[("quantity", "7")]),
        ("/vec", &[("a", "1"), ("b", "2")]),
        ("/hash-map", &[("a", "1"), ("b", "2")]),
        ("/btree-map", &[("a", "1"), ("b", "2")]),
        ("/pair", &[("0", "1"), ("1", "2")]),
        ("/range", &[("start", "1"), ("end", "2")]),
        ("/scalar", &[("n", "7")]),
    ] {
        let [complete, cut_short, malformed] = forms(fields);
        assert_eq!(post(&client, uri, &complete).0, Status::Ok, "{uri}");
        assert_eq!(post(&client, uri, &cut_short).0, Status::PayloadTooLarge, "{uri}");
        assert_eq!(post(&client, uri, &malformed).0, Status::BadRequest, "{uri}");
    }
}

#[test]
fn incomplete_forms_have_no_value() {
    let client = client();
    let [complete, cut_short, malformed] = forms(&[("quantity", "7")]);

    // These guards succeed with the error in place of the value.
    assert_eq!(post(&client, "/option", &complete), (Status::Ok, "some".into()));
    assert_eq!(post(&client, "/result", &complete), (Status::Ok, "ok".into()));
    assert_eq!(post(&client, "/contextual", &complete), (Status::Ok, "some 0".into()));
    for incomplete in [&cut_short, &malformed] {
        assert_eq!(post(&client, "/option", incomplete), (Status::Ok, "none".into()));
        assert_eq!(post(&client, "/result", incomplete), (Status::Ok, "err".into()));
    }

    // The error is in the context exactly once.
    let response = post(&client, "/contextual", &cut_short);
    assert_eq!(response, (Status::PayloadTooLarge, "none 1".into()));
    let response = post(&client, "/contextual", &malformed);
    assert_eq!(response, (Status::BadRequest, "none 1".into()));
}

#[test]
fn field_errors_are_unchanged() {
    let client = client();
    let [invalid, ..] = forms(&[("quantity", "seven")]);
    assert_eq!(post(&client, "/derived", &invalid).0, Status::UnprocessableEntity);
    assert_eq!(post(&client, "/option", &invalid), (Status::Ok, "none".into()));
    assert_eq!(post(&client, "/result", &invalid), (Status::Ok, "err".into()));

    let response = post(&client, "/contextual", &invalid);
    assert_eq!(response, (Status::UnprocessableEntity, "none 1".into()));

    let [valid, ..] = forms(&[("quantity", "7"), ("note", "hi")]);
    assert_eq!(post(&client, "/derived", &valid), (Status::Ok, "7 Some(\"hi\")".into()));
}

#[test]
fn field_errors_are_reported_with_form_errors() {
    use rocket::form::{Error, Options, ValueField, error::ErrorKind};

    let finalize = |field: Option<&'static str>| {
        let mut context = <u8 as FromForm>::init(Options::Strict);
        if let Some(field) = field {
            <u8 as FromForm>::push_value(&mut context, ValueField::parse(field));
        }

        <u8 as FromForm>::push_error(&mut context, Error::validation("cut short"));
        <u8 as FromForm>::finalize(context).unwrap_err()
    };

    // The field's error has its name and value. The form's error has neither.
    let errors = finalize(Some("n=seven"));
    assert_eq!(errors.len(), 2);
    assert!(matches!(errors[0].kind, ErrorKind::Int(_)));
    assert_eq!(errors[0].name.as_ref().unwrap(), "n");
    assert_eq!(errors[0].value.as_deref(), Some("seven"));
    assert!(matches!(errors[1].kind, ErrorKind::Validation(_)));
    assert!(errors[1].name.is_none() && errors[1].value.is_none());

    // A field that parsed, or one that never arrived, adds no error of its own.
    for field in [Some("n=7"), None] {
        let errors = finalize(field);
        assert_eq!(errors.len(), 1, "{field:?}");
        assert!(matches!(errors[0].kind, ErrorKind::Validation(_)));
        assert!(errors[0].name.is_none() && errors[0].value.is_none());
    }
}

#[test]
fn form_cut_short_in_file_fails() {
    #[post("/file", data = "<form>")]
    fn file(form: Form<TempFile<'_>>) { let _ = form; }

    #[post("/vec", data = "<form>")]
    fn vec(form: Form<Vec<TempFile<'_>>>) { let _ = form; }

    #[post("/map", data = "<form>")]
    fn map(form: Form<HashMap<&str, TempFile<'_>>>) { let _ = form; }

    let client = Client::debug_with(routes![file, vec, map]).unwrap();
    let data = part("name=\"file\"; filename=\"a.bin\"", &[0xff; 2048]);
    let complete = [&data[..], b"--X--\r\n"].concat();
    for uri in ["/file", "/vec", "/map"] {
        assert_eq!(post(&client, uri, &complete).0, Status::Ok, "{uri}");
        assert_eq!(post(&client, uri, &data[..1024]).0, Status::PayloadTooLarge, "{uri}");
    }
}

#[test]
fn form_cut_short_in_optional_file_fails() {
    let client = client();
    let title = part("name=\"title\"", b"hi");
    let file = part("name=\"file\"; filename=\"a.bin\"", &[0xff; 2048]);
    let complete = [&title[..], &file[..], b"--X--\r\n"].concat();
    assert_eq!(post(&client, "/upload", &complete), (Status::Ok, "hi Some(2048)".into()));

    // `Option<TempFile>` is `None` when reading the file fails. A form that's
    // cut short while a field is being read is incomplete all the same.
    let cut_short = [&title[..], &file[..1024]].concat();
    assert_eq!(post(&client, "/upload", &cut_short).0, Status::PayloadTooLarge);
}
