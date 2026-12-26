#[macro_use] extern crate rocket;

use rocket::data::Data;
use rocket::form::{self, DataField, Form, FromFormField};
use rocket::http::{ContentType, Status};
use rocket::local::blocking::Client;

struct Upload<'r> {
    data: Data<'r>,
}

#[rocket::async_trait]
impl<'r> FromFormField<'r> for Upload<'r> {
    async fn from_data(field: DataField<'r, '_>) -> form::Result<'r, Self> {
        Ok(Upload { data: field.data })
    }
}

#[derive(FromForm)]
struct MyForm<'r> {
    file: Upload<'r>,
}

#[post("/", data = "<form>")]
fn upload(form: Form<MyForm<'_>>) {
    drop(form.into_inner().file.data);
}

#[test]
fn undropped_field_data() {
    let client = Client::debug_with(routes![upload]).unwrap();
    let content_type = "multipart/form-data; boundary=X".parse::<ContentType>().unwrap();
    let body = "--X\r\n\
        Content-Disposition: form-data; name=\"file\"; filename=\"a.txt\"\r\n\
        Content-Type: text/plain\r\n\
        \r\n\
        contents\r\n\
        --X--\r\n";

    let response = client.post("/").header(content_type).body(body).dispatch();
    assert_eq!(response.status(), Status::BadRequest);
}
