#![cfg(feature = "msgpack")]

#[macro_use] extern crate rocket;

use std::collections::BTreeMap;

use rocket::form::Form;
use rocket::http::{ContentType, Status};
use rocket::local::blocking::Client;
use rocket::serde::{Deserialize, Serialize};
use rocket::serde::msgpack::{self, Error, MsgPack};

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(crate = "rocket::serde")]
enum Expr {
    Lit(bool),
    Not(Box<Expr>),
    And(Vec<Expr>),
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(crate = "rocket::serde")]
struct Plain {
    id: u32,
}

#[post("/expr", data = "<expr>")]
fn expr(expr: MsgPack<Expr>) { let _ = expr; }

#[post("/plain", data = "<plain>")]
fn plain(plain: MsgPack<Plain>) -> String {
    plain.id.to_string()
}

/// `Not(Not(..Lit(true)))` with `depth` `Not`s: a map with one entry for
/// each `Not` and one for `Lit`, each nested in the one before it.
fn nested_enum(depth: usize) -> Vec<u8> {
    let mut bytes = b"\x81\xa3Not".repeat(depth);
    bytes.extend(b"\x81\xa3Lit\xc3");
    bytes
}

/// `{ "id": 1, "x": [[[..nil..]]] }` with `x` nested in `depth` arrays.
fn nested_unknown_field(depth: usize) -> Vec<u8> {
    let mut bytes = b"\x82\xa2id\x01\xa1x".to_vec();
    bytes.extend(vec![0x91; depth]);
    bytes.push(0xc0);
    bytes
}

#[test]
fn nesting_is_limited() {
    let client = Client::debug_with(routes![expr, plain]).unwrap();
    let post = |uri: &'static str, body: Vec<u8>| client.post(uri).body(body).dispatch().status();

    // Enum variants, which are maps: 192 can be nested, 193 can't.
    assert_eq!(post("/expr", nested_enum(100)), Status::Ok);
    assert_eq!(post("/expr", nested_enum(191)), Status::Ok);
    assert_eq!(post("/expr", nested_enum(192)), Status::BadRequest);
    assert_eq!(post("/expr", nested_enum(50_000)), Status::BadRequest);
    assert_eq!(post("/expr", nested_enum(200_000)), Status::BadRequest);

    // Arrays in a field that's ignored, nested in the struct's map.
    assert_eq!(post("/plain", nested_unknown_field(100)), Status::Ok);
    assert_eq!(post("/plain", nested_unknown_field(191)), Status::Ok);
    assert_eq!(post("/plain", nested_unknown_field(192)), Status::BadRequest);
    assert_eq!(post("/plain", nested_unknown_field(1000)), Status::BadRequest);

    // What follows the value isn't read and so isn't limited.
    let mut trailing = nested_unknown_field(10);
    trailing.extend(vec![0x91; 500]);
    assert_eq!(post("/plain", trailing), Status::Ok);

    assert!(msgpack::from_slice::<Expr>(&nested_enum(191)).is_ok());
    let result = msgpack::from_slice::<Expr>(&nested_enum(192));
    assert!(matches!(result, Err(Error::DepthLimitExceeded)));
    let result = msgpack::from_slice::<Plain>(&nested_unknown_field(1000));
    assert!(matches!(result, Err(Error::DepthLimitExceeded)));
}

#[test]
fn extensions_dont_count_towards_the_limit() {
    use rocket::serde::de::IgnoredAny;

    // A one-byte extension at the end of 192 nested arrays.
    let mut bytes = vec![0x91; 192];
    bytes.extend([0xd4, 1, 0]);
    assert!(msgpack::from_slice::<IgnoredAny>(&bytes).is_ok());

    bytes.insert(0, 0x91);
    let result = msgpack::from_slice::<IgnoredAny>(&bytes);
    assert!(matches!(result, Err(Error::DepthLimitExceeded)));
}

#[test]
fn many_values_are_not_nested_values() {
    let not = |i| Expr::Not(Box::new(Expr::Lit(i % 2 == 0)));
    let and = Expr::And((0..5000).map(not).collect());
    let bytes = msgpack::to_vec(&and).unwrap();
    assert_eq!(msgpack::from_slice::<Expr>(&bytes).unwrap(), and);

    // Arrays and maps this large have 32-bit lengths.
    let array: Vec<u32> = (0..70_000).collect();
    let bytes = msgpack::to_vec(&array).unwrap();
    assert_eq!(msgpack::from_slice::<Vec<u32>>(&bytes).unwrap(), array);

    let map: BTreeMap<u32, Vec<u8>> = (0..70_000).map(|i| (i, vec![1])).collect();
    let bytes = msgpack::to_vec(&map).unwrap();
    assert_eq!(msgpack::from_slice::<BTreeMap<u32, Vec<u8>>>(&bytes).unwrap(), map);

    // Empty arrays and maps as the last values of arrays and maps.
    let empty: Vec<(Vec<()>, BTreeMap<u8, Vec<Vec<u8>>>)> = vec![
        (vec![], BTreeMap::new()),
        (vec![], [(1, vec![]), (2, vec![vec![], vec![]])].into()),
    ];

    let bytes = msgpack::to_vec(&empty).unwrap();
    assert_eq!(msgpack::from_slice::<Vec<(Vec<()>, BTreeMap<_, _>)>>(&bytes).unwrap(), empty);
}

#[test]
fn values_of_every_kind_round_trip() {
    #[derive(Debug, PartialEq, Deserialize, Serialize)]
    #[serde(crate = "rocket::serde")]
    struct Values<'r> {
        unit: (),
        bool: bool,
        small: (u8, i8, u16, i16),
        large: (u32, i32, u64, i64),
        floats: (f32, f64),
        borrowed: &'r str,
        strings: (String, String, String),
        options: (Option<u8>, Option<Vec<Option<bool>>>),
        nested: Vec<BTreeMap<String, (u8, Vec<Expr>)>>,
    }

    let values = Values {
        unit: (),
        bool: true,
        small: (200, -100, 60_000, -30_000),
        large: (4_000_000_000, -2_000_000_000, u64::MAX, i64::MIN),
        floats: (1.5, -2.25),
        borrowed: "hi",
        strings: ("x".repeat(40), "y".repeat(300), "z".repeat(70_000)),
        options: (None, Some(vec![Some(true), None])),
        nested: vec![
            [("a".into(), (1, vec![Expr::Lit(true), Expr::And(vec![])]))].into(),
            BTreeMap::new(),
        ],
    };

    for bytes in [msgpack::to_vec(&values).unwrap(), msgpack::to_compact_vec(&values).unwrap()] {
        assert_eq!(msgpack::from_slice::<Values<'_>>(&bytes).unwrap(), values);
    }
}

#[test]
fn malformed_values_fail_to_deserialize() {
    // A string cut short by one byte in an array long enough to check for nesting.
    let mut bytes = msgpack::to_vec(&["a".repeat(256)]).unwrap();
    bytes.pop();
    assert!(msgpack::from_slice::<Vec<String>>(&bytes).is_err());

    // Lengths that are missing, cut short, or that exceed the input.
    for bytes in [
        &[][..], &[0xc1], &[0xdc], &[0xdc, 0xff], &[0xdd, 0xff, 0xff, 0xff, 0xff],
        &[0xdf, 0xff, 0xff, 0xff, 0xff], &[0xdb, 0xff, 0xff, 0xff, 0xff, b'a'],
        &[0xc6, 0xff, 0xff, 0xff, 0xff], &[0xc9, 0xff, 0xff, 0xff, 0xff, 1], &[0x92, 0x01],
        &[0xd9], &[0xcf, 1, 2],
    ] {
        assert!(msgpack::from_slice::<Plain>(bytes).is_err(), "{bytes:?}");
        assert!(msgpack::from_slice::<Expr>(bytes).is_err(), "{bytes:?}");
        assert!(msgpack::from_slice::<Vec<Vec<u8>>>(bytes).is_err(), "{bytes:?}");
    }
}

#[test]
fn bytes_that_look_like_arrays_and_maps_are_not() {
    // Many bytes that would start an array or map, none of which do: in a
    // string and as integers.
    let text = "\u{e9}\u{91}\u{9f}".repeat(1000);
    let bytes = msgpack::to_vec(&text).unwrap();
    assert_eq!(msgpack::from_slice::<String>(&bytes).unwrap(), text);

    let ints: Vec<u8> = (0..5000).map(|i| 0x80 + (i % 32) as u8).collect();
    let bytes = msgpack::to_vec(&ints).unwrap();
    assert_eq!(msgpack::from_slice::<Vec<u8>>(&bytes).unwrap(), ints);

    // More than the limit of them in a small value, none nested deeply.
    let small = vec![vec![0x91u8; 10]; 20];
    let bytes = msgpack::to_vec(&small).unwrap();
    assert_eq!(msgpack::from_slice::<Vec<Vec<u8>>>(&bytes).unwrap(), small);
}

#[test]
fn multipart_field_nesting() {
    #[post("/", data = "<expr>")]
    fn field(expr: Form<MsgPack<Expr>>) { let _ = expr; }

    let client = Client::debug_with(routes![field]).unwrap();
    let post = |depth| {
        let mut body = b"--X\r\nContent-Disposition: form-data; name=\"expr\"\r\n\
            Content-Type: application/msgpack\r\n\r\n".to_vec();
        body.extend(nested_enum(depth));
        body.extend_from_slice(b"\r\n--X--\r\n");
        let content_type = "multipart/form-data; boundary=X".parse::<ContentType>().unwrap();
        client.post("/").header(content_type).body(body).dispatch().status()
    };

    assert_eq!(post(191), Status::Ok);
    assert_eq!(post(192), Status::UnprocessableEntity);
}

#[test]
fn nesting_after_a_complete_value() {
    use rocket::serde::de::IgnoredAny;

    // Each of these is followed by a deeply nested second element.
    for first in [
        &[0x90][..], // empty array
        &[0x80], // empty map
        &[0x93, 1, 2, 3],
        &[0xc4, 3, 0x91, 0x91, 0x91],
        &[0xc7, 2, 1, 0x91, 0x91],
        &[0xd5, 1, 0x91, 0x91],
    ] {
        let mut bytes = vec![0x92];
        bytes.extend_from_slice(first);
        bytes.extend([0x91; 192]);
        bytes.push(0xc0);
        let result = msgpack::from_slice::<IgnoredAny>(&bytes);
        assert!(matches!(result, Err(Error::DepthLimitExceeded)));
    }

    // Even a truncated array can already be too deep.
    let mut bytes = vec![0xdc, 0xff, 0xff];
    bytes.extend([0x91; 192]);
    let result = msgpack::from_slice::<IgnoredAny>(&bytes);
    assert!(matches!(result, Err(Error::DepthLimitExceeded)));
}
