//! Automatic MessagePack (de)serialization support.
//!
//! See [`MsgPack`] for further details.
//!
//! # Enabling
//!
//! This module is only available when the `msgpack` feature is enabled. Enable
//! it in `Cargo.toml` as follows:
//!
//! ```toml
//! [dependencies.rocket]
//! version = "0.5.4"
//! features = ["msgpack"]
//! ```
//!
//! # Testing
//!
//! The [`LocalRequest`] and [`LocalResponse`] types provide [`msgpack()`] and
//! [`into_msgpack()`] methods to create a request with serialized MessagePack
//! and deserialize a response as MessagePack, respectively.
//!
//! [`LocalRequest`]: crate::local::blocking::LocalRequest
//! [`LocalResponse`]: crate::local::blocking::LocalResponse
//! [`msgpack()`]: crate::local::blocking::LocalRequest::msgpack()
//! [`into_msgpack()`]: crate::local::blocking::LocalResponse::into_msgpack()

use std::io;
use std::ops::{Deref, DerefMut};

use crate::request::{Request, local_cache};
use crate::data::{Limits, Data, FromData, Outcome};
use crate::response::{self, Responder, content};
use crate::http::Status;
use crate::form::prelude as form;
// use crate::http::uri::fmt;

use serde::{Serialize, Deserialize};

#[doc(inline)]
pub use rmp_serde::decode::Error;

/// The MessagePack guard: easily consume and return MessagePack.
///
/// ## Sending MessagePack
///
/// To respond with serialized MessagePack data, return a `MsgPack<T>` type,
/// where `T` implements [`Serialize`] from [`serde`]. The content type of the
/// response is set to `application/msgpack` automatically.
///
/// ```rust
/// # #[macro_use] extern crate rocket;
/// # type User = usize;
/// use rocket::serde::msgpack::MsgPack;
///
/// #[get("/users/<id>")]
/// fn user(id: usize) -> MsgPack<User> {
///     let user_from_id = User::from(id);
///     /* ... */
///     MsgPack(user_from_id)
/// }
/// ```
///
/// ## Receiving MessagePack
///
/// `MsgPack` is both a data guard and a form guard.
///
/// ### Data Guard
///
/// To deserialize request body data as MessagePack, add a `data` route
/// argument with a target type of `MsgPack<T>`, where `T` is some type you'd
/// like to parse from MessagePack. `T` must implement [`serde::Deserialize`].
///
/// ```rust
/// # #[macro_use] extern crate rocket;
/// # type User = usize;
/// use rocket::serde::msgpack::MsgPack;
///
/// #[post("/users", format = "msgpack", data = "<user>")]
/// fn new_user(user: MsgPack<User>) {
///     /* ... */
/// }
/// ```
///
/// You don't _need_ to use `format = "msgpack"`, but it _may_ be what you want.
/// Using `format = msgpack` means that any request that doesn't specify
/// "application/msgpack" as its first `Content-Type:` header parameter will not
/// be routed to this handler.
///
/// ### Form Guard
///
/// To deserialize a multipart data field as MessagePack, simply use
/// `MsgPack<T>` as the field's type.
///
/// ```rust
/// # #[macro_use] extern crate rocket;
/// # type Metadata = usize;
/// use rocket::form::{Form, FromForm};
/// use rocket::serde::msgpack::MsgPack;
///
/// #[derive(FromForm)]
/// struct User<'r> {
///     name: &'r str,
///     metadata: MsgPack<Metadata>
/// }
///
/// #[post("/users", data = "<form>")]
/// fn new_user(form: Form<User<'_>>) {
///     /* ... */
/// }
/// ```
///
/// ### Nesting Limit
///
/// Arrays and maps in incoming MessagePack data can be nested at most 192
/// levels deep. Data that is nested any deeper fails to deserialize with a
/// [`DepthLimitExceeded`](Error::DepthLimitExceeded) error. As a data guard,
/// this results in a `400 Bad Request`. As a form field, it results in a `422
/// Unprocessable Entity`, like any other field that fails to parse.
///
/// ### Incoming Data Limits
///
/// The default size limit for incoming MessagePack data is 1MiB. Setting a
/// limit protects your application from denial of service (DOS) attacks and
/// from resource exhaustion through high memory consumption. The limit can be
/// increased by setting the `limits.msgpack` configuration parameter. For
/// instance, to increase the MessagePack limit to 5MiB for all environments,
/// you may add the following to your `Rocket.toml`:
///
/// ```toml
/// [global.limits]
/// msgpack = 5242880
/// ```
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MsgPack<T>(pub T);

impl<T> MsgPack<T> {
    /// Consumes the `MsgPack` wrapper and returns the wrapped item.
    ///
    /// # Example
    ///
    /// ```rust
    /// # use rocket::serde::msgpack::MsgPack;
    /// let string = "Hello".to_string();
    /// let my_msgpack = MsgPack(string);
    /// assert_eq!(my_msgpack.into_inner(), "Hello".to_string());
    /// ```
    #[inline(always)]
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<'r, T: Deserialize<'r>> MsgPack<T> {
    fn from_bytes(buf: &'r [u8]) -> Result<Self, Error> {
        from_slice(buf).map(MsgPack)
    }

    async fn from_data(req: &'r Request<'_>, data: Data<'r>) -> Result<Self, Error> {
        let limit = req.limits().get("msgpack").unwrap_or(Limits::MESSAGE_PACK);
        let bytes = match data.open(limit).into_bytes().await {
            Ok(buf) if buf.is_complete() => buf.into_inner(),
            Ok(_) => {
                let eof = io::ErrorKind::UnexpectedEof;
                return Err(Error::InvalidDataRead(io::Error::new(eof, "data limit exceeded")));
            },
            Err(e) => return Err(Error::InvalidDataRead(e)),
        };

        Self::from_bytes(local_cache!(req, bytes))
    }
}

#[crate::async_trait]
impl<'r, T: Deserialize<'r>> FromData<'r> for MsgPack<T> {
    type Error = Error;

    async fn from_data(req: &'r Request<'_>, data: Data<'r>) -> Outcome<'r, Self> {
        match Self::from_data(req, data).await {
            Ok(value) => Outcome::Success(value),
            Err(Error::InvalidDataRead(e)) if e.kind() == io::ErrorKind::UnexpectedEof => {
                Outcome::Error((Status::PayloadTooLarge, Error::InvalidDataRead(e)))
            },
            | Err(e@Error::TypeMismatch(_))
            | Err(e@Error::OutOfRange)
            | Err(e@Error::LengthMismatch(_))
            => {
                Outcome::Error((Status::UnprocessableEntity, e))
            },
            Err(e) => Outcome::Error((Status::BadRequest, e)),
        }
    }
}

/// Serializes the wrapped value into MessagePack. Returns a response with
/// Content-Type `MsgPack` and a fixed-size body with the serialization. If
/// serialization fails, an `Err` of `Status::InternalServerError` is returned.
impl<'r, T: Serialize> Responder<'r, 'static> for MsgPack<T> {
    fn respond_to(self, req: &'r Request<'_>) -> response::Result<'static> {
        let buf = rmp_serde::to_vec(&self.0)
            .map_err(|e| {
                error_!("MsgPack failed to serialize: {:?}", e);
                Status::InternalServerError
            })?;

        content::RawMsgPack(buf).respond_to(req)
    }
}

#[crate::async_trait]
impl<'v, T: Deserialize<'v> + Send> form::FromFormField<'v> for MsgPack<T> {
    // TODO: To implement `from_value`, we need to the raw string so we can
    // decode it into bytes as opposed to a string as it won't be UTF-8.

    async fn from_data(f: form::DataField<'v, '_>) -> Result<Self, form::Errors<'v>> {
        Self::from_data(f.request, f.data).await.map_err(|e| {
            match e {
                Error::InvalidMarkerRead(e) | Error::InvalidDataRead(e) => e.into(),
                Error::Utf8Error(e) => e.into(),
                _ => form::Error::custom(e).into(),
            }
        })
    }
}

// impl<T: Serialize> fmt::UriDisplay<fmt::Query> for MsgPack<T> {
//     fn fmt(&self, f: &mut fmt::Formatter<'_, fmt::Query>) -> std::fmt::Result {
//         let bytes = to_vec(&self.0).map_err(|_| std::fmt::Error)?;
//         let encoded = crate::http::RawStr::percent_encode_bytes(&bytes);
//         f.write_value(encoded.as_str())
//     }
// }

impl<T> From<T> for MsgPack<T> {
    fn from(value: T) -> Self {
        MsgPack(value)
    }
}

impl<T> Deref for MsgPack<T> {
    type Target = T;

    #[inline(always)]
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for MsgPack<T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

/// Deserialize an instance of type `T` from MessagePack encoded bytes.
///
/// Deserialization is performed in a zero-copy manner whenever possible.
/// Any bytes following the first value are ignored.
///
/// **_Always_ use [`MsgPack`] to deserialize MessagePack request data.**
///
/// # Example
///
/// ```
/// use rocket::serde::{Deserialize, msgpack};
///
/// #[derive(Debug, PartialEq, Deserialize)]
/// #[serde(crate = "rocket::serde")]
/// struct Data<'r> {
///     framework: &'r str,
///     stars: usize,
/// }
///
/// let bytes = &[
///     130, 169, 102, 114, 97, 109, 101, 119, 111, 114, 107, 166, 82, 111,
///     99, 107, 101, 116, 165, 115, 116, 97, 114, 115, 5
/// ];
///
/// let data: Data = msgpack::from_slice(bytes).unwrap();
/// assert_eq!(data, Data { framework: "Rocket", stars: 5, });
/// ```
///
/// # Errors
///
/// Deserialization fails if the first value in `v` isn't a valid MessagePack
/// encoding of a `T`, if arrays and maps in the value are nested more than
/// 192 levels deep, or if `T`'s `Deserialize` implementation fails otherwise.
pub fn from_slice<'a, T>(v: &'a [u8]) -> Result<T, Error>
    where T: Deserialize<'a>,
{
    check_depth(v)?;

    // `rmp_serde` counts an extension as one more level of nesting. Allow
    // one at the innermost level of an otherwise valid array or map.
    let mut deserializer = rmp_serde::Deserializer::from_read_ref(v);
    deserializer.set_max_depth(MAX_DEPTH + 1);
    T::deserialize(&mut deserializer)
}

// The first depth rejected by `check_depth()`. Allow 192 nested arrays and maps.
const MAX_DEPTH: usize = 193;

/// Check the nesting of the first value in `buf` without recursing.
///
/// `rmp_serde` doesn't count the map that an enum variant with a value is
/// encoded as. A type like `enum Expr { Not(Box<Expr>) }` can thus recurse
/// until the stack overflows. Even when it does count, the default limit of
/// 1024 can exhaust a worker thread's stack in a debug build.
///
/// Leave malformed input and trailing bytes to the deserializer.
///
/// FIXME: Remove this extra pass once `rmp_serde` counts each array and map,
/// including those used to encode enum variants, and excludes extensions.
/// See https://github.com/3Hren/msgpack-rust/pull/382.
fn check_depth(mut buf: &[u8]) -> Result<(), Error> {
    // Each container takes at least one byte. Only arrays and maps nest.
    if buf.len() < MAX_DEPTH || !matches!(buf[0], 0x80..=0x9f | 0xdc..=0xdf) {
        return Ok(());
    }

    // Reads the `len`-byte big-endian integer that follows a marker.
    fn uint(buf: &[u8], len: usize) -> Option<usize> {
        Some(buf.get(1..1 + len)?.iter().fold(0, |n, b| n << 8 | *b as usize))
    }

    // The number of values yet to be read in each array and map being read.
    let mut open = [0usize; MAX_DEPTH];
    let mut depth = 0;
    loop {
        // The size in bytes of the marker and what follows it and, for an
        // array or map, the number of values it's made up of.
        let Some(&marker) = buf.first() else { return Ok(()) };
        let (size, values) = match marker {
            // Values in the marker itself: small integers, `nil`, booleans.
            0x00..=0x7f | 0xc0..=0xc3 | 0xe0..=0xff => (1, None),
            // Arrays and maps. A map has a key and a value for each entry.
            0x90..=0x9f => (1, Some((marker & 0x0f) as usize)),
            0x80..=0x8f => (1, Some((marker & 0x0f) as usize * 2)),
            0xdc => match uint(buf, 2) { Some(n) => (3, Some(n)), None => return Ok(()) },
            0xdd => match uint(buf, 4) { Some(n) => (5, Some(n)), None => return Ok(()) },
            0xde => match uint(buf, 2) { Some(n) => (3, Some(n * 2)), None => return Ok(()) },
            0xdf => match uint(buf, 4) {
                Some(n) => (5, Some(n.saturating_mul(2))),
                None => return Ok(()),
            },
            // Strings and binary data.
            0xa0..=0xbf => (1 + (marker & 0x1f) as usize, None),
            0xc4 | 0xd9 => match uint(buf, 1) { Some(n) => (n + 2, None), None => return Ok(()) },
            0xc5 | 0xda => match uint(buf, 2) { Some(n) => (n + 3, None), None => return Ok(()) },
            0xc6 | 0xdb => match uint(buf, 4) {
                Some(n) => (n.saturating_add(5), None),
                None => return Ok(()),
            },
            // Extensions: a length, a type, and data.
            0xc7 => match uint(buf, 1) { Some(n) => (n + 3, None), None => return Ok(()) },
            0xc8 => match uint(buf, 2) { Some(n) => (n + 4, None), None => return Ok(()) },
            0xc9 => match uint(buf, 4) {
                Some(n) => (n.saturating_add(6), None),
                None => return Ok(()),
            },
            0xd4 => (3, None),
            0xd5 => (4, None),
            0xd6 => (6, None),
            0xd7 => (10, None),
            0xd8 => (18, None),
            // Integers and floats of 1, 2, 4, and 8 bytes.
            0xcc | 0xd0 => (2, None),
            0xcd | 0xd1 => (3, None),
            0xca | 0xce | 0xd2 => (5, None),
            0xcb | 0xcf | 0xd3 => (9, None),
        };

        let Some(rest) = buf.get(size..) else { return Ok(()) };
        buf = rest;

        if let Some(values) = values {
            if depth + 1 >= MAX_DEPTH {
                return Err(Error::DepthLimitExceeded);
            }

            // A byte below 128 encodes a complete positive fixint. If all
            // the values are such integers, skip them in one go.
            if buf.get(..values).is_some_and(<[u8]>::is_ascii) {
                buf = &buf[values..];
            } else {
                open[depth] = values;
                depth += 1;
                continue;
            }
        }

        // A value was read in full, and so was every array and map that it
        // was the last value of. The first value is thus done when none are.
        loop {
            if depth == 0 {
                return Ok(());
            }

            open[depth - 1] -= 1;
            if open[depth - 1] > 0 {
                break;
            }

            depth -= 1;
        }
    }
}

/// Serialize a `T` into a MessagePack byte vector with compact representation.
///
/// The compact representation represents structs as arrays.
///
/// **_Always_ use [`MsgPack`] to serialize MessagePack response data.**
///
/// # Example
///
/// ```
/// use rocket::serde::{Deserialize, Serialize, msgpack};
///
/// #[derive(Deserialize, Serialize)]
/// #[serde(crate = "rocket::serde")]
/// struct Data<'r> {
///     framework: &'r str,
///     stars: usize,
/// }
///
/// let bytes = &[146, 166, 82, 111, 99, 107, 101, 116, 5];
/// let data: Data = msgpack::from_slice(bytes).unwrap();
/// let byte_vec = msgpack::to_compact_vec(&data).unwrap();
/// assert_eq!(bytes, &byte_vec[..]);
/// ```
///
/// # Errors
///
/// Serialization fails if `T`'s `Serialize` implementation fails.
#[inline(always)]
pub fn to_compact_vec<T>(value: &T) -> Result<Vec<u8>, rmp_serde::encode::Error>
    where T: Serialize + ?Sized
{
    rmp_serde::to_vec(value)
}

/// Serialize a `T` into a MessagePack byte vector with named representation.
///
/// The named representation represents structs as maps with field names.
///
/// **_Always_ use [`MsgPack`] to serialize MessagePack response data.**
///
/// # Example
///
/// ```
/// use rocket::serde::{Deserialize, Serialize, msgpack};
///
/// #[derive(Deserialize, Serialize)]
/// #[serde(crate = "rocket::serde")]
/// struct Data<'r> {
///     framework: &'r str,
///     stars: usize,
/// }
///
/// let bytes = &[
///     130, 169, 102, 114, 97, 109, 101, 119, 111, 114, 107, 166, 82, 111,
///     99, 107, 101, 116, 165, 115, 116, 97, 114, 115, 5
/// ];
///
/// let data: Data = msgpack::from_slice(bytes).unwrap();
/// let byte_vec = msgpack::to_vec(&data).unwrap();
/// assert_eq!(bytes, &byte_vec[..]);
/// ```
///
/// # Errors
///
/// Serialization fails if `T`'s `Serialize` implementation fails.
#[inline(always)]
pub fn to_vec<T>(value: &T) -> Result<Vec<u8>, rmp_serde::encode::Error>
    where T: Serialize + ?Sized
{
    rmp_serde::to_vec_named(value)
}
