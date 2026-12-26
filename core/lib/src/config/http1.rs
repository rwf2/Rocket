use std::fmt;

use serde::{Deserialize, Serialize};

/// HTTP/1 configuration. See [`Config::http1`](crate::Config::http1).
///
/// ```toml
/// [default.http1]
/// header_timeout = 30
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Http1 {
    /// Time in seconds allowed to read a request's headers. On a kept-alive
    /// connection, this includes the wait for the next request. A value of
    /// `0` disables the timeout. **(default: `30`)**
    pub header_timeout: u32,
    #[doc(hidden)]
    #[serde(skip)]
    pub __non_exhaustive: (),
}

impl Default for Http1 {
    fn default() -> Self {
        Http1 {
            header_timeout: 30,
            __non_exhaustive: (),
        }
    }
}

impl fmt::Display for Http1 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.header_timeout {
            0 => write!(f, "header_timeout = disabled"),
            s => write!(f, "header_timeout = {}s", s),
        }
    }
}
