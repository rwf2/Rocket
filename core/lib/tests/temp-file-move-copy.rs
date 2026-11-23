#[macro_use] extern crate rocket;

use std::path::{Path, PathBuf};

use rocket::State;
use rocket::form::Form;
use rocket::fs::TempFile;
use rocket::http::ContentType;
use rocket::local::blocking::Client;

/// Moves and copies `file`, which has `contents`, around `dir`.
async fn move_and_copy(mut file: TempFile<'_>, contents: &[u8], dir: &Path) {
    let (first, second) = (dir.join("first"), dir.join("second"));
    std::fs::write(&first, b"a longer file that was here before").unwrap();

    // A failed move leaves the path unchanged and can be retried.
    let original = file.path().map(|path| path.to_path_buf());
    assert!(file.move_copy_to(dir.join("missing").join("file")).await.is_err());
    assert_eq!(file.path(), original.as_deref());

    file.move_copy_to(&first).await.unwrap();
    assert_eq!(file.path(), Some(&*first));
    assert_eq!(std::fs::read(&first).unwrap(), contents);
    if let Some(original) = original {
        assert!(!original.exists());
    }

    // Moving or copying a file to where it already is does nothing.
    file.move_copy_to(&first).await.unwrap();
    file.copy_to(&first).await.unwrap();
    assert_eq!(file.path(), Some(&*first));
    assert_eq!(std::fs::read(&first).unwrap(), contents);

    // Moving it elsewhere removes it from where it was.
    file.move_copy_to(&second).await.unwrap();
    assert_eq!(file.path(), Some(&*second));
    assert_eq!(std::fs::read(&second).unwrap(), contents);
    assert!(!first.exists());

    // Copying it leaves it where it is.
    file.copy_to(&first).await.unwrap();
    assert_eq!(file.path(), Some(&*second));
    assert_eq!(std::fs::read(&first).unwrap(), contents);
    assert_eq!(std::fs::read(&second).unwrap(), contents);

    // A path that names the file as if it were a directory isn't the file.
    assert!(file.copy_to(second.join("")).await.is_err());
    assert!(file.move_copy_to(second.join("")).await.is_err());
    assert_eq!(file.path(), Some(&*second));
    assert_eq!(std::fs::read(&second).unwrap(), contents);

    // A file that's no longer where it was left can't be copied to there.
    std::fs::rename(&second, dir.join("third")).unwrap();
    let error = file.copy_to(&second).await.unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(file.move_copy_to(&second).await.is_err());
    assert!(!second.exists());
}

#[post("/", data = "<file>")]
async fn upload(dir: &State<PathBuf>, mut file: Form<TempFile<'_>>) {
    // A temporary file that's moved to where it is stays where it is.
    let temp = file.path().expect("file on disk").to_path_buf();
    file.move_copy_to(&temp).await.unwrap();
    assert_eq!(file.path(), Some(&*temp));
    assert_eq!(std::fs::read(&temp).unwrap(), b"0123456789");

    let file = std::mem::replace(&mut *file, TempFile::Buffered { content: &[] });
    move_and_copy(file, b"0123456789", dir).await;
}

#[test]
fn copy_to_is_send() {
    fn send(_: impl Send) {}

    // A `Send` path suffices for the future to be `Send`.
    fn check(file: &mut TempFile<'_>, path: impl AsRef<Path> + Send) {
        send(file.copy_to(path));
    }

    check(&mut TempFile::Buffered { content: b"" }, "file");
}

#[rocket::async_test]
async fn buffered_file() {
    let dir = tempfile::tempdir().unwrap();
    move_and_copy(TempFile::Buffered { content: b"hello" }, b"hello", dir.path()).await;
}

#[test]
fn file_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let body = "--X\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.bin\"\r\n\r\n\
        0123456789\r\n--X--\r\n";

    let rocket = rocket::build().mount("/", routes![upload]).manage(dir.path().to_path_buf());
    let client = Client::debug(rocket).unwrap();
    let content_type = "multipart/form-data; boundary=X".parse::<ContentType>().unwrap();
    let response = client.post("/").header(content_type).body(body).dispatch();
    assert_eq!(response.status(), rocket::http::Status::Ok);
}
