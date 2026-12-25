use std::collections::HashMap;

use crate::Request;
use crate::local::blocking::Client;
use crate::http::hyper;

macro_rules! assert_headers {
    ($($key:expr => [$($value:expr),+]),+) => ({
        // Create a new Hyper request. Add all of the passed in headers.
        let mut req = hyper::Request::get("/test").body(()).unwrap();
        $($(req.headers_mut().append($key, hyper::HeaderValue::from_str($value).unwrap());)+)+

        // Build up what we expect the headers to actually be.
        let mut expected = HashMap::new();
        $(expected.entry($key).or_insert(vec![]).append(&mut vec![$($value),+]);)+

        // Create a valid `Rocket` and convert the hyper req to a Rocket one.
        let client = Client::debug_with(vec![]).unwrap();
        let hyper = req.into_parts().0;
        let req = Request::from_hyp(client.rocket(), &hyper, None).unwrap();

        // Dispatch the request and check that the headers match.
        let actual_headers = req.headers();
        for (key, values) in expected.iter() {
            let actual: Vec<_> = actual_headers.get(key).collect();
            assert_eq!(*values, actual);
        }
    })
}

#[test]
fn test_multiple_headers_from_hyp() {
    assert_headers!("friends" => ["alice"]);
    assert_headers!("friends" => ["alice", "bob"]);
    assert_headers!("friends" => ["alice", "bob, carol"]);
    assert_headers!("friends" => ["alice, david", "bob, carol", "eric, frank"]);
    assert_headers!("friends" => ["alice"], "enemies" => ["victor"]);
    assert_headers!("friends" => ["alice", "bob"], "enemies" => ["david", "emily"]);
}

#[test]
fn test_multiple_headers_merge_into_one_from_hyp() {
    assert_headers!("friend" => ["alice"], "friend" => ["bob"]);
    assert_headers!("friend" => ["alice"], "friend" => ["bob"], "friend" => ["carol"]);
    assert_headers!("friend" => ["alice"], "friend" => ["bob"], "enemy" => ["carol"]);
}

#[test]
fn ensure_is_send_sync() {
    fn is_send_sync<T: Send + Sync>() {}
    is_send_sync::<Request<'static>>();
}

#[test]
fn test_headers_are_parsed_lazily() {
    use crate::http::{Accept, ContentType, Header};

    let client = Client::debug_with(vec![]).unwrap();

    // Adding a header resets, but never fills, the cached parsed value.
    let mut req = client.get("/");
    req.add_header(Header::new("Accept", "text/html"));
    req.add_header(Header::new("Accept", "application/json"));
    req.add_header(Header::new("Content-Type", "text/plain"));
    req.add_header(Header::new("Content-Type", "application/json"));
    assert!(req.inner().state.accept.try_get().is_none());
    assert!(req.inner().state.content_type.try_get().is_none());

    // The first value is still the one that is used.
    assert_eq!(req.inner().accept(), Some(&Accept::HTML));
    assert_eq!(req.inner().content_type(), Some(&ContentType::Plain));

    // A header added after a read that found none is seen.
    let mut req = client.get("/");
    assert_eq!(req.inner().accept(), None);
    assert_eq!(req.inner().content_type(), None);
    req.add_header(Accept::JSON);
    req.add_header(ContentType::JSON);
    assert_eq!(req.inner().accept(), Some(&Accept::JSON));
    assert_eq!(req.inner().content_type(), Some(&ContentType::JSON));

    // A header added after a read doesn't change the first value, which
    // isn't parsed again.
    req.add_header(Accept::HTML);
    req.add_header(ContentType::HTML);
    assert_eq!(req.inner().state.accept.try_get(), Some(&Some(Accept::JSON)));
    assert_eq!(req.inner().state.content_type.try_get(), Some(&Some(ContentType::JSON)));
    assert_eq!(req.inner().accept(), Some(&Accept::JSON));
    assert_eq!(req.inner().content_type(), Some(&ContentType::JSON));

    // A replaced header is re-read.
    req.inner_mut().replace_header(Accept::HTML);
    req.inner_mut().replace_header(ContentType::HTML);
    assert_eq!(req.inner().accept(), Some(&Accept::HTML));
    assert_eq!(req.inner().content_type(), Some(&ContentType::HTML));

    // An unparseable first value stays unparseable.
    let mut req = client.get("/");
    req.add_header(Header::new("Accept", "a/a,@"));
    for _ in 0..50 {
        req.add_header(Header::new("Accept", "x/y"));
    }

    assert!(req.inner().state.accept.try_get().is_none());
    assert_eq!(req.inner().accept(), None);

    req.add_header(Header::new("AcCePt", "application/json"));
    assert_eq!(req.inner().state.accept.try_get(), Some(&None));
    req.inner_mut().replace_header(Accept::JSON);
    assert_eq!(req.inner().accept(), Some(&Accept::JSON));

    // The same is true for headers that arrive from the network.
    let hyper = hyper::Request::get("/")
        .header("accept", "a/a,@")
        .header("accept", "x/y")
        .header("content-type", "text/plain")
        .body(()).unwrap()
        .into_parts().0;

    let req = Request::from_hyp(client.rocket(), &hyper, None).unwrap();
    assert!(req.state.accept.try_get().is_none());
    assert!(req.state.content_type.try_get().is_none());
    assert_eq!(req.accept(), None);
    assert_eq!(req.content_type(), Some(&ContentType::Plain));
}
