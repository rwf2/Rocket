use std::fmt;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::data::ByteUnit;

/// HTTP/2 configuration. See [`Config::http2`](crate::Config::http2).
///
/// ```toml
/// [default.http2]
/// max_streams = 200
/// header_limit = "32KiB"
/// ping_timeout = 20
/// ```
#[cfg_attr(nightly, doc(cfg(feature = "http2")))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Http2 {
    /// Maximum number of concurrent streams per connection. A value of `0`
    /// removes the limit. **(default: `200`)**
    pub max_streams: u32,
    /// Limit on the combined size of a request's headers after decompression.
    /// **(default: `32KiB`)**
    ///
    /// Each header, including pseudo-headers like `:path`, counts as the
    /// length of its name and value in bytes plus 32 bytes. The sum must be
    /// less than `header_limit`, which must be nonzero and less than 4GiB.
    #[serde(deserialize_with = "header_limit")]
    pub header_limit: ByteUnit,
    /// Time in seconds to wait for a reply to a keep-alive ping. Has no effect
    /// when [`keep_alive`](crate::Config::keep_alive) is `0`. **(default: `20`)**
    pub ping_timeout: NonZeroU32,
    #[doc(hidden)]
    #[serde(skip)]
    pub __non_exhaustive: (),
}

fn header_limit<'de, D>(de: D) -> Result<ByteUnit, D::Error>
    where D: serde::Deserializer<'de>
{
    let limit = ByteUnit::deserialize(de)?;
    if !(1..=u32::MAX as u64).contains(&limit.as_u64()) {
        return Err(serde::de::Error::custom("expected a nonzero size less than 4GiB"));
    }

    Ok(limit)
}

impl Default for Http2 {
    fn default() -> Self {
        Http2 {
            max_streams: 200,
            header_limit: ByteUnit::Kibibyte(32),
            ping_timeout: NonZeroU32::new(20).unwrap(),
            __non_exhaustive: (),
        }
    }
}

impl fmt::Display for Http2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.max_streams {
            0 => write!(f, "max_streams = unlimited, ")?,
            n => write!(f, "max_streams = {}, ", n)?,
        }

        write!(f, "header_limit = {}, ping_timeout = {}s", self.header_limit, self.ping_timeout)
    }
}
