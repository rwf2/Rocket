pub mod oid {
    //! Lower-level OID types re-exported from
    //! [`oid_registry`](https://docs.rs/oid-registry/0.4) and
    //! [`der-parser`](https://docs.rs/der-parser/7).

    pub use x509_parser::oid_registry::*;
    pub use x509_parser::objects::*;
}

pub mod bigint {
    //! Signed and unsigned big integer types re-exported from
    //! [`num_bigint`](https://docs.rs/num-bigint/0.4).
    pub use x509_parser::der_parser::num_bigint::*;
}

pub mod x509 {
    //! Lower-level X.509 types re-exported from
    //! [`x509_parser`](https://docs.rs/x509-parser/0.13).
    //!
    //! Lack of documentation is directly inherited from the source crate.
    //! Prefer to use Rocket's wrappers when possible.

    pub use x509_parser::certificate::*;
    pub use x509_parser::cri_attributes::*;
    pub use x509_parser::error::*;
    pub use x509_parser::extensions::*;
    pub use x509_parser::revocation_list::*;
    pub use x509_parser::time::*;
    pub use x509_parser::x509::*;
    pub use x509_parser::der_parser::der;
    pub use x509_parser::der_parser::ber;
    pub use x509_parser::traits::*;
}

use std::fmt;
use std::ops::Deref;
use std::num::NonZeroUsize;

use ref_cast::RefCast;
use x509_parser::nom;
use x509::{X509Name, X509Certificate, TbsCertificate, X509Error, FromDer};

use crate::listener::CertificateData;

/// A type alias for [`Result`](std::result::Result) with the error type set to
/// [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A request guard for validated, verified client certificates.
///
/// This type is a wrapper over [`x509::TbsCertificate`] with convenient
/// methods and complete documentation. Should the data exposed by the inherent
/// methods not suffice, this type derefs to [`x509::TbsCertificate`].
///
/// # Request Guard
///
/// The request guard implementation succeeds if:
///
///   * The client presents certificates.
///   * The certificates are active and not yet expired.
///   * The client's certificate chain was signed by the CA identified by the
///     configured `ca_certs` and with respect to SNI, if any. See [module level
///     docs](crate::mtls) for configuration details.
///   * If the subject is empty, the certificate has exactly one Subject
///     Alternative Name extension. The extension is critical, contains at
///     least one name, and all of its names parse successfully.
///
/// If the client does not present certificates, the guard _forwards_ with a
/// status of 401 Unauthorized.
///
/// If the certificate chain fails to validate or verify, the guard _fails_ with
/// the respective [`Error`].
///
/// # Wrapping
///
/// To implement roles, the `Certificate` guard can be wrapped with a more
/// semantically meaningful type with extra validation. For example, if a
/// certificate with a specific serial number is known to belong to an
/// administrator, a `CertifiedAdmin` type can authorize as follow:
///
/// ```rust
/// # #[macro_use] extern crate rocket;
/// use rocket::mtls::{self, bigint::BigUint, Certificate};
/// use rocket::request::{Request, FromRequest, Outcome};
/// use rocket::outcome::try_outcome;
/// use rocket::http::Status;
///
/// // The serial number for the certificate issued to the admin.
/// const ADMIN_SERIAL: &str = "65828378108300243895479600452308786010218223563";
///
/// // A request guard that authenticates and authorizes an administrator.
/// struct CertifiedAdmin<'r>(Certificate<'r>);
///
/// #[rocket::async_trait]
/// impl<'r> FromRequest<'r> for CertifiedAdmin<'r> {
///     type Error = mtls::Error;
///
///     async fn from_request(req: &'r Request<'_>) -> Outcome<Self, Self::Error> {
///         let cert = try_outcome!(req.guard::<Certificate<'r>>().await);
///         if let Some(true) = cert.has_serial(ADMIN_SERIAL) {
///             Outcome::Success(CertifiedAdmin(cert))
///         } else {
///             Outcome::Forward(Status::Unauthorized)
///         }
///     }
/// }
///
/// #[get("/admin")]
/// fn admin(admin: CertifiedAdmin<'_>) {
///     // This handler can only execute if an admin is authenticated.
/// }
///
/// #[get("/admin", rank = 2)]
/// fn unauthorized(user: Option<Certificate<'_>>) {
///     // This handler always executes, whether there's a non-admin user that's
///     // authenticated (user = Some()) or not (user = None).
/// }
/// ```
///
/// # Example
///
/// To retrieve certificate data in a route, use `Certificate` as a guard:
///
/// ```rust
/// # extern crate rocket;
/// # use rocket::get;
/// use rocket::mtls::{self, Certificate};
///
/// #[get("/auth")]
/// fn auth(cert: Certificate<'_>) {
///     // This handler only runs when a valid certificate was presented.
/// }
///
/// #[get("/maybe")]
/// fn maybe_auth(cert: Option<Certificate<'_>>) {
///     // This handler runs even if no certificate was presented or an invalid
///     // certificate was presented.
/// }
///
/// #[get("/ok")]
/// fn ok_auth(cert: mtls::Result<Certificate<'_>>) {
///     // This handler does not run if a certificate was not presented but
///     // _does_ run if a valid (Ok) or invalid (Err) one was presented.
/// }
/// ```
#[derive(Debug, PartialEq)]
pub struct Certificate<'a> {
    x509: X509Certificate<'a>,
    data: &'a CertificateData,
}

/// An X.509 Distinguished Name (DN) found in a [`Certificate`].
///
/// This type is a wrapper over [`x509::X509Name`] with convenient methods and
/// complete documentation. Should the data exposed by the inherent methods not
/// suffice, this type derefs to [`x509::X509Name`].
#[repr(transparent)]
#[derive(Debug, PartialEq, RefCast)]
pub struct Name<'a>(X509Name<'a>);

/// An error returned by the [`Certificate`] request guard.
///
/// To retrieve this error in a handler, use an `mtls::Result<Certificate>`
/// guard type:
///
/// ```rust
/// # extern crate rocket;
/// # use rocket::get;
/// use rocket::mtls::{self, Certificate};
///
/// #[get("/auth")]
/// fn auth(cert: mtls::Result<Certificate<'_>>) {
///     match cert {
///         Ok(cert) => { /* do something with the client cert */ },
///         Err(e) => { /* do something with the error */ },
///     }
/// }
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Error {
    /// The certificate chain presented by the client had no certificates.
    Empty,
    /// The certificate contained neither a subject nor a subjectAlt extension.
    NoSubject,
    /// There is no subject and the subjectAlt is not marked as critical.
    NonCriticalSubjectAlt,
    /// An error occurred while parsing the certificate.
    Parse(X509Error),
    /// The certificate parsed partially but is incomplete.
    ///
    /// If `Some(n)`, then `n` more bytes were expected. Otherwise, the number
    /// of expected bytes is unknown.
    Incomplete(Option<NonZeroUsize>),
    /// The certificate contained `.0` bytes of trailing data.
    Trailing(usize),
}

impl<'a> Certificate<'a> {
    fn parse_one(raw: &[u8]) -> Result<X509Certificate<'_>> {
        let (left, x509) = X509Certificate::from_der(raw)?;
        if !left.is_empty() {
            return Err(Error::Trailing(left.len()));
        }

        // With an empty subject, the subjectAlt must identify the client
        // (RFC 5280 §4.1.2.6).
        if Name::ref_cast(x509.subject()).is_empty() {
            let subject_alt = x509.subject_alternative_name()
                .map_err(Error::Parse)?
                .ok_or(Error::NoSubject)?;

            if !subject_alt.critical {
                return Err(Error::NonCriticalSubjectAlt);
            }

            if subject_alt.value.general_names.is_empty() {
                return Err(Error::Parse(X509Error::InvalidExtensions));
            }
        }

        Ok(x509)
    }

    #[inline(always)]
    fn inner(&self) -> &TbsCertificate<'a> {
        &self.x509.tbs_certificate
    }

    /// PRIVATE: For internal Rocket use only!
    #[doc(hidden)]
    pub fn parse(chain: &[CertificateData]) -> Result<Certificate<'_>> {
        let data = chain.first().ok_or_else(|| Error::Empty)?;
        let x509 = Certificate::parse_one(&data.0)?;
        Ok(Certificate { x509, data })
    }

    /// Returns the serial number of the X.509 certificate.
    ///
    /// # Example
    ///
    /// ```rust
    /// # extern crate rocket;
    /// # use rocket::get;
    /// use rocket::mtls::Certificate;
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     let cert = cert.serial();
    /// }
    /// ```
    pub fn serial(&self) -> &bigint::BigUint {
        &self.inner().serial
    }

    /// Returns the version of the X.509 certificate.
    ///
    /// # Example
    ///
    /// ```rust
    /// # extern crate rocket;
    /// # use rocket::get;
    /// use rocket::mtls::Certificate;
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     let cert = cert.version();
    /// }
    /// ```
    pub fn version(&self) -> u32 {
        self.inner().version.0
    }

    /// Returns the subject (a "DN" or "Distinguished Name") of the X.509
    /// certificate.
    ///
    /// # Example
    ///
    /// ```rust
    /// # extern crate rocket;
    /// # use rocket::get;
    /// use rocket::mtls::Certificate;
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     if let Some(name) = cert.subject().common_name() {
    ///         println!("Hello, {}!", name);
    ///     }
    /// }
    /// ```
    pub fn subject(&self) -> &Name<'a> {
        Name::ref_cast(&self.inner().subject)
    }

    /// Returns the issuer (a "DN" or "Distinguished Name") of the X.509
    /// certificate.
    ///
    /// # Example
    ///
    /// ```rust
    /// # extern crate rocket;
    /// # use rocket::get;
    /// use rocket::mtls::Certificate;
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     if let Some(name) = cert.issuer().common_name() {
    ///         println!("Issued by: {}", name);
    ///     }
    /// }
    /// ```
    pub fn issuer(&self) -> &Name<'a> {
        Name::ref_cast(&self.inner().issuer)
    }

    /// Returns a slice of the extensions in the X.509 certificate.
    ///
    /// # Example
    ///
    /// ```rust
    /// # extern crate rocket;
    /// # use rocket::get;
    /// use rocket::mtls::{oid, x509, Certificate};
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     let subject_alt = cert.extensions().iter()
    ///         .find(|e| e.oid == oid::OID_X509_EXT_SUBJECT_ALT_NAME)
    ///         .and_then(|e| match e.parsed_extension() {
    ///             x509::ParsedExtension::SubjectAlternativeName(s) => Some(s),
    ///             _ => None
    ///         });
    ///
    ///     if let Some(subject_alt) = subject_alt {
    ///         for name in &subject_alt.general_names {
    ///             if let x509::GeneralName::RFC822Name(name) = name {
    ///                 println!("An email, perhaps? {}", name);
    ///             }
    ///         }
    ///     }
    /// }
    /// ```
    pub fn extensions(&self) -> &[x509::X509Extension<'a>] {
        &self.inner().extensions()
    }

    /// Checks if the certificate has the serial number `number`.
    ///
    /// If `number` is not a valid unsigned integer in base 10, returns `None`.
    ///
    /// Otherwise, returns `Some(true)` if it does and `Some(false)` if it does
    /// not.
    ///
    /// ```rust
    /// # extern crate rocket;
    /// # use rocket::get;
    /// use rocket::mtls::Certificate;
    ///
    /// const SERIAL: &str = "65828378108300243895479600452308786010218223563";
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     if cert.has_serial(SERIAL).unwrap_or(false) {
    ///         println!("certificate has the expected serial number");
    ///     }
    /// }
    /// ```
    pub fn has_serial(&self, number: &str) -> Option<bool> {
        let uint: bigint::BigUint = number.parse().ok()?;
        Some(&uint == self.serial())
    }

    /// Returns the raw, unmodified, DER-encoded X.509 certificate data bytes.
    ///
    /// # Example
    ///
    /// ```rust
    /// # extern crate rocket;
    /// # use rocket::get;
    /// use rocket::mtls::Certificate;
    ///
    /// const SHA256_FINGERPRINT: &str =
    ///     "CE C2 4E 01 00 FF F7 78 CB A4 AA CB D2 49 DD 09 \
    ///      02 EF 0E 9B DA 89 2A E4 0D F4 09 83 97 C1 97 0D";
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     # fn sha256_fingerprint(bytes: &[u8]) -> String { todo!() }
    ///     if sha256_fingerprint(cert.as_bytes()) == SHA256_FINGERPRINT {
    ///         println!("certificate fingerprint matched");
    ///     }
    /// }
    /// ```
    pub fn as_bytes(&self) -> &'a [u8] {
        &self.data.0
    }
}

impl<'a> Deref for Certificate<'a> {
    type Target = TbsCertificate<'a>;

    fn deref(&self) -> &Self::Target {
        self.inner()
    }
}

impl<'a> Name<'a> {
    /// Returns the _first_ UTF-8 _string_ common name, if any.
    ///
    /// Note that common names need not be UTF-8 strings, or strings at all.
    /// This method returns the first common name attribute that is.
    ///
    /// # Example
    ///
    /// ```rust
    /// # #[macro_use] extern crate rocket;
    /// use rocket::mtls::Certificate;
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     if let Some(name) = cert.subject().common_name() {
    ///         println!("Hello, {}!", name);
    ///     }
    /// }
    /// ```
    pub fn common_name(&self) -> Option<&'a str> {
        self.common_names().next()
    }

    /// Returns an iterator over all of the UTF-8 _string_ common names in
    /// `self`.
    ///
    /// Note that common names need not be UTF-8 strings, or strings at all.
    /// This method filters the common names in `self` to those that are. Use
    /// the raw [`iter_common_name()`](#method.iter_common_name) to iterate over
    /// all value types.
    ///
    /// # Example
    ///
    /// ```rust
    /// # #[macro_use] extern crate rocket;
    /// use rocket::mtls::Certificate;
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     for name in cert.issuer().common_names() {
    ///         println!("Issued by {}.", name);
    ///     }
    /// }
    /// ```
    pub fn common_names(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.iter_by_oid(&oid::OID_X509_COMMON_NAME).filter_map(|n| n.as_str().ok())
    }

    /// Returns the _first_ UTF-8 _string_ email address, if any.
    ///
    /// Note that email addresses need not be UTF-8 strings, or strings at all.
    /// This method returns the first email address attribute that is.
    ///
    /// # Example
    ///
    /// ```rust
    /// # #[macro_use] extern crate rocket;
    /// use rocket::mtls::Certificate;
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     if let Some(email) = cert.subject().email() {
    ///         println!("Hello, {}!", email);
    ///     }
    /// }
    /// ```
    pub fn email(&self) -> Option<&'a str> {
        self.emails().next()
    }

    /// Returns an iterator over all of the UTF-8 _string_ email addresses in
    /// `self`.
    ///
    /// Note that email addresses need not be UTF-8 strings, or strings at all.
    /// This method filters the email address in `self` to those that are. Use
    /// the raw [`iter_email()`](#method.iter_email) to iterate over all value
    /// types.
    ///
    /// # Example
    ///
    /// ```rust
    /// # #[macro_use] extern crate rocket;
    /// use rocket::mtls::Certificate;
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     for email in cert.subject().emails() {
    ///         println!("Reach me at: {}", email);
    ///     }
    /// }
    /// ```
    pub fn emails(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.iter_by_oid(&oid::OID_PKCS9_EMAIL_ADDRESS).filter_map(|n| n.as_str().ok())
    }

    /// Returns `true` if `self` has no relative distinguished names.
    ///
    /// If the subject of a validated [`Certificate`] is empty, the certificate
    /// identifies the client in a critical Subject Alternative Name extension.
    ///
    /// # Example
    ///
    /// ```rust
    /// # #[macro_use] extern crate rocket;
    /// use rocket::mtls::Certificate;
    ///
    /// #[get("/auth")]
    /// fn auth(cert: Certificate<'_>) {
    ///     let no_data = cert.subject().is_empty();
    /// }
    /// ```
    pub fn is_empty(&self) -> bool {
        self.0.iter_rdn().next().is_none()
    }
}

impl<'a> Deref for Name<'a> {
    type Target = X509Name<'a>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Parse(e) => write!(f, "parse error: {}", e),
            Error::Incomplete(_) => write!(f, "incomplete certificate data"),
            Error::Trailing(n) => write!(f, "found {} trailing bytes", n),
            Error::Empty => write!(f, "empty certificate chain"),
            Error::NoSubject => write!(f, "empty subject without subjectAlt"),
            Error::NonCriticalSubjectAlt => write!(f, "empty subject without critical subjectAlt"),
        }
    }
}

impl From<nom::Err<X509Error>> for Error {
    fn from(e: nom::Err<X509Error>) -> Self {
        match e {
            nom::Err::Incomplete(nom::Needed::Unknown) => Error::Incomplete(None),
            nom::Err::Incomplete(nom::Needed::Size(n)) => Error::Incomplete(Some(n)),
            nom::Err::Error(e) | nom::Err::Failure(e) => Error::Parse(e),
        }
    }
}

impl std::error::Error for Error {
    // fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
    //     match self {
    //         Error::Parse(e) => Some(e),
    //         _ => None
    //     }
    // }
}

#[cfg(test)]
mod tests {
    use rustls_pki_types::{CertificateDer, pem::PemObject};
    use super::*;

    // The certificates below are self-signed, have an empty subject, and were
    // generated with `openssl req -x509 -subj "/" -addext "subjectAltName=..."`.

    // Empty subject and no subjectAlt.
    const NO_SUBJECT_ALT: &str = "\
        -----BEGIN CERTIFICATE-----\n\
        MIHkMIGXoAMCAQICAQEwBQYDK2VwMAAwHhcNMjYxMTIyMDQyMjAyWhcNMzYxMTE5\n\
        MDQyMjAyWjAAMCowBQYDK2VwAyEArxUStgrK4ngrYsqe4RCYZCjCPIuFtddfOtGA\n\
        YvF206CjNjA0MBMGA1UdJQQMMAoGCCsGAQUFBwMCMB0GA1UdDgQWBBSWeSwf0+y4\n\
        oGQNw8BzdewRHd+VkjAFBgMrZXADQQCrfj2NwwBhx3Kdili1x/mq4ZktikJH4nLq\n\
        NKb44adwhuY+yNvTiBPiXpDGy5KizQKxSeHSWjsy027atodSvEMC\n\
        -----END CERTIFICATE-----";

    // Empty subject and a critical subjectAlt that doesn't parse.
    const BAD_SUBJECT_ALT: &str = "\
        -----BEGIN CERTIFICATE-----\n\
        MIHyMIGloAMCAQICAQEwBQYDK2VwMAAwHhcNMjYxMTIyMDQyMjAyWhcNMzYxMTE5\n\
        MDQyMjAyWjAAMCowBQYDK2VwAyEArxUStgrK4ngrYsqe4RCYZCjCPIuFtddfOtGA\n\
        YvF206CjRDBCMAwGA1UdEQEB/wQCBQAwEwYDVR0lBAwwCgYIKwYBBQUHAwIwHQYD\n\
        VR0OBBYEFJZ5LB/T7LigZA3DwHN17BEd35WSMAUGAytlcANBAHlrXinVdwXQeOIW\n\
        VDYWxZweYP4Rv2oncIqOAhTRaTwd8d1XgW+6Fg6GgRihcQjPIauvVNbFh/1Lfom5\n\
        s7EpTgs=\n\
        -----END CERTIFICATE-----";

    // Empty subject and a non-critical subjectAlt.
    const NON_CRITICAL_SUBJECT_ALT: &str = "\
        -----BEGIN CERTIFICATE-----\n\
        MIIBDjCBwaADAgECAgEBMAUGAytlcDAAMB4XDTI2MTEyMjA0MjIwMloXDTM2MTEx\n\
        OTA0MjIwMlowADAqMAUGAytlcAMhAK8VErYKyuJ4K2LKnuEQmGQowjyLhbXXXzrR\n\
        gGLxdtOgo2AwXjAoBgNVHREEITAfhh1zcGlmZmU6Ly9leGFtcGxlLm9yZy93b3Jr\n\
        bG9hZDATBgNVHSUEDDAKBggrBgEFBQcDAjAdBgNVHQ4EFgQUlnksH9PsuKBkDcPA\n\
        c3XsER3flZIwBQYDK2VwA0EA9unqdaL6a9w5E2stxjwSO9itBzWILdbBmLRziAeJ\n\
        5gH+BGr4OtLmGBZW8Xbsirk3hIK2V3XQx4hQD//16HtkCQ==\n\
        -----END CERTIFICATE-----";

    // Empty subject and a critical subjectAlt.
    const CRITICAL_SUBJECT_ALT: &str = "\
        -----BEGIN CERTIFICATE-----\n\
        MIIBETCBxKADAgECAgEBMAUGAytlcDAAMB4XDTI2MTEyMjA0MjIwMloXDTM2MTEx\n\
        OTA0MjIwMlowADAqMAUGAytlcAMhAK8VErYKyuJ4K2LKnuEQmGQowjyLhbXXXzrR\n\
        gGLxdtOgo2MwYTArBgNVHREBAf8EITAfhh1zcGlmZmU6Ly9leGFtcGxlLm9yZy93\n\
        b3JrbG9hZDATBgNVHSUEDDAKBggrBgEFBQcDAjAdBgNVHQ4EFgQUlnksH9PsuKBk\n\
        DcPAc3XsER3flZIwBQYDK2VwA0EAtsQe2QxZxpPcIn+pig5TkjZwVExe0VS6CFTX\n\
        1rg8nv2251v7T/hJLnmSl5LC5Oo1JKOXNIAZPtFFymyr2a/QCQ==\n\
        -----END CERTIFICATE-----";

    // Empty subject and a critical subjectAlt without any names.
    const EMPTY_SUBJECT_ALT: &str = "\
        -----BEGIN CERTIFICATE-----\n\
        MIIBIjCB1aADAgECAhQ37RkVH46RafpAQnEA/o2dmAn5jDAFBgMrZXAwADAeFw0y\n\
        NjExMjMwNzUzMzhaFw0zNjExMjAwNzUzMzhaMAAwKjAFBgMrZXADIQCjxeLz2IGi\n\
        gJBAyFnRlW4TyQzt7oUFxmkAs925vLBCOKNhMF8wHQYDVR0OBBYEFCdKXanKlZID\n\
        etJhiSy20HBPZWulMB8GA1UdIwQYMBaAFCdKXanKlZIDetJhiSy20HBPZWulMA8G\n\
        A1UdEwEB/wQFMAMBAf8wDAYDVR0RAQH/BAIwADAFBgMrZXADQQDGt/wAKoG22Vm6\n\
        xTE0Q2uEzYUhp2nAu1weVKXpuKPJ36cn3HjsbHpQwhFIB4ut8fjD3nncbBMpg6GQ\n\
        odDS/hMA\n\
        -----END CERTIFICATE-----";

    // Empty subject and a critical subjectAlt with an invalid DNS name.
    const INVALID_SUBJECT_ALT_NAME: &str = "\
        -----BEGIN CERTIFICATE-----\n\
        MIIBJTCB2KADAgECAhR1HQVXxkjYXKWo8UDrgTCoqgcOJjAFBgMrZXAwADAeFw0y\n\
        NjExMjMwNzUzMzhaFw0zNjExMjAwNzUzMzhaMAAwKjAFBgMrZXADIQCjxeLz2IGi\n\
        gJBAyFnRlW4TyQzt7oUFxmkAs925vLBCOKNkMGIwHQYDVR0OBBYEFCdKXanKlZID\n\
        etJhiSy20HBPZWulMB8GA1UdIwQYMBaAFCdKXanKlZIDetJhiSy20HBPZWulMA8G\n\
        A1UdEwEB/wQFMAMBAf8wDwYDVR0RAQH/BAUwA4IB/zAFBgMrZXADQQDr+CdvQ0jo\n\
        i3ZAizvVsFgbhUALY4JvQ3qS0pxcp5xe55vBf3FRv0+bOS9Xgs0+8IjtvERt3LmO\n\
        K7dV1Cxw06cF\n\
        -----END CERTIFICATE-----";

    // Empty subject and a critical subjectAlt with a URI and an invalid DNS name.
    const INVALID_SUBJECT_ALT_NAMES: &str = "\
        -----BEGIN CERTIFICATE-----\n\
        MIIBOzCB7qADAgECAhRSe1KXyiyYt4kfvYP8fCFYoPnIUTAFBgMrZXAwADAeFw0y\n\
        NjExMjMwNzUzMzhaFw0zNjExMjAwNzUzMzhaMAAwKjAFBgMrZXADIQCjxeLz2IGi\n\
        gJBAyFnRlW4TyQzt7oUFxmkAs925vLBCOKN6MHgwHQYDVR0OBBYEFCdKXanKlZID\n\
        etJhiSy20HBPZWulMB8GA1UdIwQYMBaAFCdKXanKlZIDetJhiSy20HBPZWulMA8G\n\
        A1UdEwEB/wQFMAMBAf8wJQYDVR0RAQH/BBswGYYUc3BpZmZlOi8vZXhhbXBsZS5v\n\
        cmeCAf8wBQYDK2VwA0EAU91TwVJfhYfxXvAqldaFSvqjBQogKaAb8LJJuKGcI5xI\n\
        4w0dkkkUZHTsp8sq6BuDbzL2Uzz+jBt8VccBXMMZAg==\n\
        -----END CERTIFICATE-----";

    // Empty subject and a critical subjectAlt with a DNS name.
    const DNS_SUBJECT_ALT: &str = "\
        -----BEGIN CERTIFICATE-----\n\
        MIIBODCB66ADAgECAhQJN8jzaAnB05vdbYsF9oxX/QpeVTAFBgMrZXAwADAeFw0y\n\
        NjExMjMwNzUzMzhaFw0zNjExMjAwNzUzMzhaMAAwKjAFBgMrZXADIQCjxeLz2IGi\n\
        gJBAyFnRlW4TyQzt7oUFxmkAs925vLBCOKN3MHUwHQYDVR0OBBYEFCdKXanKlZID\n\
        etJhiSy20HBPZWulMB8GA1UdIwQYMBaAFCdKXanKlZIDetJhiSy20HBPZWulMA8G\n\
        A1UdEwEB/wQFMAMBAf8wIgYDVR0RAQH/BBgwFoIUd29ya2xvYWQuZXhhbXBsZS5v\n\
        cmcwBQYDK2VwA0EAgBe/lxP71TpkFzk3rCeyq/7MOrBNXBxaxapqq8y/WKngRbDu\n\
        6j1NDSgli9boMFGUFhENtShnr4BwY5cfaidvAQ==\n\
        -----END CERTIFICATE-----";

    // `DNS_SUBJECT_ALT` with its subjectAlt extension repeated. The signature
    // doesn't match: the guard's parser doesn't check it.
    const DUPLICATE_SUBJECT_ALT: &str = "\
        -----BEGIN CERTIFICATE-----\n\
        MIIBXzCCARGgAwIBAgIUCTfI82gJwdOb3W2LBfaMV/0KXlUwBQYDK2VwMAAwHhcN\n\
        MjYxMTIzMDc1MzM4WhcNMzYxMTIwMDc1MzM4WjAAMCowBQYDK2VwAyEAo8Xi89iB\n\
        ooCQQMhZ0ZVuE8kM7e6FBcZpALPdubywQjijgZwwgZkwHQYDVR0OBBYEFCdKXanK\n\
        lZIDetJhiSy20HBPZWulMB8GA1UdIwQYMBaAFCdKXanKlZIDetJhiSy20HBPZWul\n\
        MA8GA1UdEwEB/wQFMAMBAf8wIgYDVR0RAQH/BBgwFoIUd29ya2xvYWQuZXhhbXBs\n\
        ZS5vcmcwIgYDVR0RAQH/BBgwFoIUd29ya2xvYWQuZXhhbXBsZS5vcmcwBQYDK2Vw\n\
        A0EAgBe/lxP71TpkFzk3rCeyq/7MOrBNXBxaxapqq8y/WKngRbDu6j1NDSgli9bo\n\
        MFGUFhENtShnr4BwY5cfaidvAQ==\n\
        -----END CERTIFICATE-----";

    fn parse(pem: &[u8]) -> Result<bool> {
        let cert = CertificateDer::from_pem_slice(pem).unwrap();
        let chain = [CertificateData(cert.to_vec())];
        Certificate::parse(&chain).map(|cert| cert.subject().is_empty())
    }

    #[test]
    fn empty_subject() {
        assert!(matches!(parse(NO_SUBJECT_ALT.as_bytes()), Err(Error::NoSubject)));
        assert!(matches!(parse(BAD_SUBJECT_ALT.as_bytes()), Err(Error::Parse(_))));
        assert!(matches!(parse(EMPTY_SUBJECT_ALT.as_bytes()), Err(Error::Parse(_))));
        assert!(matches!(parse(INVALID_SUBJECT_ALT_NAME.as_bytes()), Err(Error::Parse(_))));
        assert!(matches!(parse(INVALID_SUBJECT_ALT_NAMES.as_bytes()), Err(Error::Parse(_))));
        assert!(matches!(
            parse(NON_CRITICAL_SUBJECT_ALT.as_bytes()),
            Err(Error::NonCriticalSubjectAlt)
        ));

        assert!(matches!(
            parse(DUPLICATE_SUBJECT_ALT.as_bytes()),
            Err(Error::Parse(X509Error::DuplicateExtensions))
        ));

        assert!(matches!(parse(CRITICAL_SUBJECT_ALT.as_bytes()), Ok(true)));
        assert!(matches!(parse(DNS_SUBJECT_ALT.as_bytes()), Ok(true)));
    }

    #[test]
    fn non_empty_subject() {
        let client = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"), "/../../examples/tls/private/ed25519_cert.pem"
        ));

        assert!(matches!(parse(client), Ok(false)));
    }
}
