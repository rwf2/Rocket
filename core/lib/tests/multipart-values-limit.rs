#[macro_use] extern crate rocket;

use rocket::{Build, Config, Rocket};
use rocket::data::{Limits, ToByteUnit};
use rocket::form::{Form, FromForm, Strict};
use rocket::fs::TempFile;
use rocket::http::{ContentType, Status};
use rocket::local::blocking::Client;

#[derive(FromForm)]
struct Upload<'r> {
    title: Option<&'r str>,
    file: Option<TempFile<'r>>,
}

#[post("/upload", data = "<form>")]
fn upload(form: Form<Upload<'_>>) -> String {
    let file = form.file.as_ref().map(|file| (file.len(), file.path().is_some()));
    format!("{:?} {:?}", form.title.map(|title| title.len()), file)
}

#[post("/strict", data = "<form>")]
fn strict(form: Form<Strict<Upload<'_>>>) { let _ = form; }

#[post("/number", data = "<form>")]
fn number(form: Form<u8>) -> String {
    form.to_string()
}

#[post("/string", data = "<form>")]
fn string(form: Form<Option<&str>>) -> String {
    format!("{:?}", form.into_inner())
}

fn rocket(limits: Limits) -> Rocket<Build> {
    rocket::custom(Config { limits, ..Config::debug_default() })
        .mount("/", routes![upload, strict, number, string])
}

fn post(client: &Client, uri: &'static str, body: &[u8]) -> (Status, String) {
    let content_type = "multipart/form-data; boundary=X".parse::<ContentType>().unwrap();
    let response = client.post(uri).header(content_type).body(body).dispatch();
    (response.status(), response.into_string().unwrap_or_default())
}

fn multipart(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut body = vec![];
    for (disposition, value) in parts {
        let head = format!("--X\r\nContent-Disposition: form-data; {disposition}\r\n\r\n");
        body.extend(head.as_bytes());
        body.extend(*value);
        body.extend(b"\r\n");
    }

    body.extend(b"--X--\r\n");
    body
}

#[test]
fn default_buffer_limit() {
    let limits = Limits::default().limit("data-form", 12.mebibytes());
    let client = Client::debug(rocket(limits.clone())).unwrap();

    // The name and value together are exactly 8MiB.
    let title = vec![b'a'; (8 << 20) - "title".len()];
    let form = multipart(&[("name=\"title\"", &title)]);
    let expected = (Status::Ok, format!("Some({}) None", title.len()));
    assert_eq!(post(&client, "/upload", &form), expected);

    // Even an empty field named "x" puts us one byte over.
    let form = multipart(&[("name=\"title\"", &title), ("name=\"x\"", b"")]);
    assert_eq!(post(&client, "/upload", &form).0, Status::PayloadTooLarge);

    // Raising the buffer limit as well allows the same form through.
    let limits = limits.limit("data-form-buffer", 12.mebibytes());
    let client = Client::debug(rocket(limits)).unwrap();
    assert_eq!(post(&client, "/upload", &form), expected);
}

#[test]
fn values_are_limited_apart_from_files() {
    let limits = Limits::default()
        .limit("data-form", 64.mebibytes())
        .limit("file", 60.mebibytes());

    let large = vec![b'a'; 3 << 20];
    let file = multipart(&[("name=\"file\"; filename=\"a.bin\"", &large)]);
    let value = multipart(&[("name=\"title\"", &large)]);
    let unexpected = multipart(&[("name=\"title\"", b"hi"), ("name=\"other\"", &large)]);
    let file_as_value = multipart(&[("name=\"file\"", &large)]);

    // A file's contents are streamed to disk under the `file` limit.
    let small = limits.clone().limit("data-form-buffer", 2.mebibytes());
    let client = Client::debug(rocket(small)).unwrap();
    let on_disk = format!("None Some(({}, true))", large.len());
    assert_eq!(post(&client, "/upload", &file), (Status::Ok, on_disk));

    // Values are read into memory, even if the form ignores the field.
    for form in [&value, &unexpected, &file_as_value] {
        assert_eq!(post(&client, "/upload", form).0, Status::PayloadTooLarge);
        assert_eq!(post(&client, "/strict", form).0, Status::PayloadTooLarge);
    }

    // With the default 8MiB buffer limit, all three fit.
    let client = Client::debug(rocket(limits)).unwrap();
    let in_memory = format!("None Some(({}, false))", large.len());
    let title = format!("Some({}) None", large.len());
    assert_eq!(post(&client, "/upload", &value), (Status::Ok, title));
    assert_eq!(post(&client, "/upload", &unexpected), (Status::Ok, "Some(2) None".into()));
    assert_eq!(post(&client, "/upload", &file_as_value), (Status::Ok, in_memory));

    // The default `data-form` limit still applies to the entire form.
    let client = Client::debug(rocket(Limits::default())).unwrap();
    assert_eq!(post(&client, "/upload", &value).0, Status::PayloadTooLarge);
}

#[test]
fn names_and_values_count_exactly() {
    let client = |limit: usize| {
        Client::debug(rocket(Limits::default().limit("data-form-buffer", limit.bytes()))).unwrap()
    };

    // The names and values, "title", "abcde", "other", and "xyz", are 18 bytes.
    let form = multipart(&[("name=\"title\"", b"abcde"), ("name=\"other\"", b"xyz")]);
    assert_eq!(post(&client(18), "/upload", &form), (Status::Ok, "Some(5) None".into()));
    assert_eq!(post(&client(17), "/upload", &form).0, Status::PayloadTooLarge);

    // File names count as well: "title", "hi", "file", and "abc.bin" are 18
    // bytes. The contents of a file do not.
    let file = [0xff; 4096];
    let form = multipart(&[
        ("name=\"title\"", b"hi"),
        ("name=\"file\"; filename=\"abc.bin\"", &file),
    ]);

    let on_disk = "Some(2) Some((4096, true))";
    assert_eq!(post(&client(18), "/upload", &form), (Status::Ok, on_disk.into()));
    assert_eq!(post(&client(17), "/upload", &form).0, Status::PayloadTooLarge);

    // Classifying a part as binary still costs its buffered bytes.
    let form = multipart(&[("name=\"file\"", b"\xff\xfe")]);
    assert_eq!(post(&client(6), "/upload", &form), (Status::Ok, "None Some((2, true))".into()));
    assert_eq!(post(&client(5), "/upload", &form).0, Status::PayloadTooLarge);
}

#[test]
fn values_are_parsed_as_before() {
    let client = Client::debug(rocket(Limits::default())).unwrap();
    for (value, expected) in [
        (&b""[..], "Some(\"\")"),
        (b"caf\xc3\xa9", "Some(\"caf\u{e9}\")"),
        (b"\xef\xbb\xbfbom", "Some(\"\\u{feff}bom\")"),
        // A value that isn't UTF-8 is a data field, which `&str` rejects.
        (b"\xff\xfe", "None"),
    ] {
        let form = multipart(&[("name=\"value\"", value)]);
        assert_eq!(post(&client, "/string", &form), (Status::Ok, expected.into()));
    }

    // A part without a name is a field with an empty name.
    let form = b"--X\r\nContent-Disposition: form-data\r\n\r\n7\r\n--X--\r\n";
    assert_eq!(post(&client, "/number", form), (Status::Ok, "7".into()));
}
