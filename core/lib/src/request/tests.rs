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

#[test]
fn test_cookies_from_hyp() {
    let client = Client::debug_with(vec![]).unwrap();
    let cookies = |headers: &[&str]| {
        let mut hyper = hyper::Request::get("/").body(()).unwrap();
        for header in headers {
            let value = hyper::HeaderValue::from_bytes(header.as_bytes()).unwrap();
            hyper.headers_mut().append("Cookie", value);
        }

        let (parts, _) = hyper.into_parts();
        let req = Request::from_hyp(client.rocket(), &parts, None).unwrap();
        let mut cookies: Vec<_> = req.cookies().iter()
            .map(|c| format!("{}={}", c.name(), c.value()))
            .collect();

        cookies.sort();
        cookies.join(";")
    };

    assert_eq!(cookies(&["a=b"]), "a=b");
    assert_eq!(cookies(&["a=b; c=d", "e=f"]), "a=b;c=d;e=f");
    assert_eq!(cookies(&[" a=b ;\tc=d\t;; ;e=f;"]), "a=b;c=d;e=f");
    assert_eq!(cookies(&["a%20b=c%20d; e=%3B"]), "a b=c d;e=;");

    // A cookie that fails to parse doesn't affect the others.
    assert_eq!(cookies(&["a=b; nope; =c; d=e"]), "a=b;d=e");
    assert_eq!(cookies(&["a=%ff; b=c"]), "b=c");

    let cookies = |header: &str| cookies(&[header]);

    // A name with a prefix in the header is kept. The rest is still decoded.
    assert_eq!(cookies("__Host-id=1"), "__Host-id=1");
    assert_eq!(cookies("__Secure-a%20b=1; plain=2"), "__Secure-a b=1;plain=2");
    assert_eq!(cookies("  __host-id=1"), "__host-id=1");
    assert_eq!(cookies("__Host-Http-id=1; __Http-id=2"), "__Host-Http-id=1;__Http-id=2");

    // A name with a prefix only once decoded is ignored: a browser doesn't
    // decode names and so never checked the prefix.
    assert_eq!(cookies("%5F%5FHost-id=bad"), "");
    assert_eq!(cookies("__Host%2Did=bad"), "");
    assert_eq!(cookies("_%5fSecure-id=bad; ok=1"), "ok=1");
    assert_eq!(cookies("ok=1; %5F_hOsT-id=bad; also=2"), "also=2;ok=1");
    assert_eq!(cookies("__Host-%48ttp-id=bad"), "");
    assert_eq!(cookies("__Host-id=good; %5F%5FHost-id=bad"), "__Host-id=good");
    assert_eq!(cookies("%5F%5FHost-id=bad; __Host-id=good"), "__Host-id=good");

    // A non-breaking space must not be trimmed to reveal a prefix.
    assert_eq!(cookies("\u{a0}__Host-id=bad; ok=1"), "ok=1;\u{a0}__Host-id=bad");

    // All other names are decoded as always.
    assert_eq!(cookies("a%20b=c%20d; %5Fx=1; e=__Host-f"), "_x=1;a b=c d;e=__Host-f");
    assert_eq!(cookies("%5F%5FHos=1; x%5F%5FHost-y=2"), "__Hos=1;x__Host-y=2");
    assert_eq!(cookies("__Hostess=1; __Secure=2"), "__Hostess=1;__Secure=2");
}
