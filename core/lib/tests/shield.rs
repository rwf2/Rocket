#[macro_use] extern crate rocket;

use rocket::Config;
use rocket::http::Status;
use rocket::local::blocking::{Client, LocalResponse};
use rocket::shield::*;

use time::Duration;

#[get("/")] fn hello() { }

macro_rules! assert_header {
    ($response:ident, $name:expr, $value:expr) => {
        match $response.headers().get_one($name) {
            Some(value) => assert_eq!(value, $value),
            None => panic!("missing header '{}' with value '{}'", $name, $value)
        }
    };
}

macro_rules! assert_no_header {
    ($response:ident, $name:expr) => {
        if let Some(value) = $response.headers().get_one($name) {
            panic!("unexpected header: '{}={}", $name, value);
        }
    };
}

macro_rules! dispatch {
    ($shield:expr, $closure:expr) => {{
        let rocket = rocket::build().mount("/", routes![hello]).attach($shield);
        let client = Client::debug(rocket).unwrap();
        let response = client.get("/").dispatch();
        assert_eq!(response.status(), Status::Ok);
        $closure(response)
    }}
}

#[test]
fn default_shield() {
    let client = Client::debug(rocket::build()).unwrap();
    let response = client.get("/").dispatch();
    assert_header!(response, "Permissions-Policy", "interest-cohort=()");
    assert_header!(response, "X-Frame-Options", "SAMEORIGIN");
    assert_header!(response, "X-Content-Type-Options", "nosniff");

    let client = Client::debug(rocket::custom(Config::debug_default())).unwrap();
    let response = client.get("/").dispatch();
    assert_header!(response, "Permissions-Policy", "interest-cohort=()");
    assert_header!(response, "X-Frame-Options", "SAMEORIGIN");
    assert_header!(response, "X-Content-Type-Options", "nosniff");
}

#[test]
fn shield_singleton() {
    let rocket = rocket::build().attach(Shield::new());
    let client = Client::debug(rocket).unwrap();
    let response = client.get("/").dispatch();
    assert_no_header!(response, "Permissions-Policy");
    assert_no_header!(response, "X-Frame-Options");
    assert_no_header!(response, "X-Content-Type-Options");

    let rocket = rocket::custom(Config::debug_default()).attach(Shield::new());
    let client = Client::debug(rocket).unwrap();
    let response = client.get("/").dispatch();
    assert_no_header!(response, "Permissions-Policy");
    assert_no_header!(response, "X-Frame-Options");
    assert_no_header!(response, "X-Content-Type-Options");
}

#[test]
fn default_headers_test() {
    dispatch!(Shield::default(), |response: LocalResponse<'_>| {
        assert_header!(response, "Permissions-Policy", "interest-cohort=()");
        assert_header!(response, "X-Frame-Options", "SAMEORIGIN");
        assert_header!(response, "X-Content-Type-Options", "nosniff");
    })
}

#[test]
fn disable_headers_test() {
    let shield = Shield::default().disable::<Permission>();
    dispatch!(shield, |response: LocalResponse<'_>| {
        assert_header!(response, "X-Frame-Options", "SAMEORIGIN");
        assert_header!(response, "X-Content-Type-Options", "nosniff");
        assert_no_header!(response, "Permissions-Policy");
    });

    let shield = Shield::default().disable::<Frame>();
    dispatch!(shield, |response: LocalResponse<'_>| {
        assert_header!(response, "Permissions-Policy", "interest-cohort=()");
        assert_header!(response, "X-Content-Type-Options", "nosniff");
        assert_no_header!(response, "X-Frame-Options");
    });

    let shield = Shield::default()
        .disable::<Frame>()
        .disable::<Permission>()
        .disable::<NoSniff>();

    dispatch!(shield, |response: LocalResponse<'_>| {
        assert_no_header!(response, "X-Frame-Options");
        assert_no_header!(response, "Permissions-Policy");
        assert_no_header!(response, "X-Content-Type-Options");
    });

    dispatch!(Shield::new(), |response: LocalResponse<'_>| {
        assert_no_header!(response, "X-Frame-Options");
        assert_no_header!(response, "Permissions-Policy");
        assert_no_header!(response, "X-Content-Type-Options");
    });
}

#[test]
fn additional_headers_test() {
    let shield = Shield::default()
        .enable(Hsts::default())
        .enable(ExpectCt::default())
        .enable(Referrer::default());

    dispatch!(shield, |response: LocalResponse<'_>| {
        assert_header!(
            response,
            "Strict-Transport-Security",
            format!("max-age={}", Duration::days(365).whole_seconds())
        );

        assert_header!(
            response,
            "Expect-CT",
            format!("max-age={}, enforce", Duration::days(30).whole_seconds())
        );

        assert_header!(response, "Referrer-Policy", "no-referrer");
    })
}

#[test]
fn uri_test() {
    let enforce_uri = uri!("https://rocket.rs");
    let shield = Shield::default()
        .enable(ExpectCt::ReportAndEnforce(Duration::seconds(30), enforce_uri));

    dispatch!(shield, |response: LocalResponse<'_>| {
        assert_header!(response, "Expect-CT",
            "max-age=30, enforce, report-uri=\"https://rocket.rs\"");
    });
}

#[test]
fn prefetch_test() {
    let shield = Shield::default().enable(Prefetch::default());
    dispatch!(shield, |response: LocalResponse<'_>| {
        assert_header!(response, "X-DNS-Prefetch-Control", "off");
    });

    let shield = Shield::default().enable(Prefetch::Off);
    dispatch!(shield, |response: LocalResponse<'_>| {
        assert_header!(response, "X-DNS-Prefetch-Control", "off");
    });

    let shield = Shield::default().enable(Prefetch::On);
    dispatch!(shield, |response: LocalResponse<'_>| {
        assert_header!(response, "X-DNS-Prefetch-Control", "on");
    });
}

#[test]
#[should_panic]
fn bad_uri_permission_test() {
    let uri = uri!("http://:200");
    Permission::allowed(Feature::Usb, Allow::Origin(uri));
}

#[test]
#[should_panic]
fn bad_uri_permission_test2() {
    let uri = uri!("http://:200");
    Permission::default().allow(Feature::Camera, Allow::Origin(uri));
}

#[test]
fn permission_test() {
    let shield = Shield::default().enable(Permission::default());
    dispatch!(shield, |response: LocalResponse<'_>| {
        assert_header!(response, "Permissions-Policy", "interest-cohort=()");
    });

    let shield = Shield::default().enable(Permission::blocked(Feature::Usb));
    dispatch!(shield, |response: LocalResponse<'_>| {
        assert_header!(response, "Permissions-Policy", "usb=()");
    });

    let permission = Permission::blocked(Feature::Usb)
        .block(Feature::Camera)
        .block(Feature::WebShare);

    let shield = Shield::default().enable(permission);
    dispatch!(shield, |r: LocalResponse<'_>| {
        assert_header!(r, "Permissions-Policy", "usb=(), camera=(), web-share=()");
    });

    let permission = Permission::blocked(Feature::Usb)
        .allow(Feature::Camera, [Allow::Any, Allow::This])
        .block(Feature::WebShare);

    let shield = Shield::default().enable(permission);
    dispatch!(shield, |r: LocalResponse<'_>| {
        assert_header!(r, "Permissions-Policy", "usb=(), camera=(*), web-share=()");
    });

    let permission = Permission::blocked(Feature::Usb)
        .allow(Feature::Camera, [Allow::This])
        .block(Feature::WebShare);

    let shield = Shield::default().enable(permission);
    dispatch!(shield, |r: LocalResponse<'_>| {
        assert_header!(r, "Permissions-Policy", "usb=(), camera=(self), web-share=()");
    });

    let uri = uri!("http://rocket.rs");
    let permission = Permission::allowed(Feature::Usb, Allow::Origin(uri))
        .allow(Feature::Camera, [Allow::This])
        .block(Feature::WebShare);

    let shield = Shield::default().enable(permission);
    dispatch!(shield, |r: LocalResponse<'_>| {
        assert_header!(r, "Permissions-Policy",
            "usb=(\"http://rocket.rs\"), camera=(self), web-share=()");
    });

    let origin1 = Allow::Origin(uri!("http://rocket.rs"));
    let origin2 = Allow::Origin(uri!("https://rocket.rs"));
    let shield = Shield::default()
        .enable(Permission::allowed(Feature::Camera, [origin1, origin2]));

    dispatch!(shield, |r: LocalResponse<'_>| {
        assert_header!(r, "Permissions-Policy",
            "camera=(\"http://rocket.rs\" \"https://rocket.rs\")");
    });

    let origin1 = Allow::Origin(uri!("http://rocket.rs"));
    let origin2 = Allow::Origin(uri!("https://rocket.rs"));
    let perm = Permission::allowed(Feature::Accelerometer, [origin1, origin2])
        .block(Feature::Usb);

    let shield = Shield::default().enable(perm);
    dispatch!(shield, |r: LocalResponse<'_>| {
        assert_header!(r, "Permissions-Policy",
            "accelerometer=(\"http://rocket.rs\" \"https://rocket.rs\"), usb=()");
    });
}

#[cfg(feature = "tls")]
mod hsts {
    use std::sync::Arc;

    use rocket::{Build, Rocket};
    use rocket::figment::Figment;
    use rocket::http::Header;
    use super::*;

    const DEFAULT: &str = "max-age=31536000";

    #[derive(Responder)]
    struct Custom((), Header<'static>);

    #[get("/custom")]
    fn custom() -> Custom {
        Custom((), Header::new("strict-transport-security", "max-age=23"))
    }

    fn rocket(profile: &'static str) -> Rocket<Build> {
        let figment = Figment::from(Config::debug_default()).select(profile);
        #[cfg(feature = "secrets")]
        let figment = figment.merge(("secret_key", vec![1u8; 64]));
        rocket::custom(figment).mount("/", routes![hello, custom])
    }

    fn secure(rocket: Rocket<Build>) -> Client {
        let tls = rocket::config::TlsConfig::from_bytes(&[1], &[1]);
        let figment = rocket.figment().clone().merge(("tls", tls));
        Client::untracked(rocket.configure(figment)).unwrap()
    }

    fn hsts(client: &Client, uri: &'static str) -> Vec<String> {
        let response = client.get(uri).dispatch();
        response.headers().get("Strict-Transport-Security").map(|v| v.into()).collect()
    }

    #[test]
    fn enabled_with_tls_outside_debug() {
        // The default `Shield`, one without any policies, and a shared one.
        for rocket in [
            rocket("release"),
            rocket("release").attach(Shield::new()),
            rocket("release").attach(Shield::default().disable::<Hsts>()),
            rocket("release").attach(Arc::new(Shield::default())),
        ] {
            let client = secure(rocket);
            assert_eq!(hsts(&client, "/"), [DEFAULT]);
            assert_eq!(hsts(&client, "/unknown"), [DEFAULT]);

            // A header that's already in the response isn't overwritten.
            assert_eq!(hsts(&client, "/custom"), ["max-age=23"]);
        }

        // It's not enabled without TLS or in the debug profile.
        assert!(hsts(&Client::untracked(rocket("release")).unwrap(), "/").is_empty());
        assert!(hsts(&secure(rocket("debug")), "/").is_empty());
        assert!(hsts(&secure(rocket("debug").attach(Shield::new())), "/").is_empty());
    }

    #[test]
    fn explicit_policy_is_used() {
        let zero = || Shield::default().enable(Hsts::Enable(Duration::ZERO));
        let shared: Arc<dyn rocket::fairing::Fairing> = Arc::new(zero());
        for rocket in [
            rocket("release").attach(zero()),
            rocket("release").attach(Arc::new(zero())),
            rocket("release").attach(shared),
            rocket("release").attach(Arc::new(Shield::default())).attach(zero()),
        ] {
            assert_eq!(hsts(&secure(rocket), "/"), ["max-age=0"]);
        }

        // An explicit policy is used with or without TLS.
        let client = Client::untracked(rocket("debug").attach(zero())).unwrap();
        assert_eq!(hsts(&client, "/"), ["max-age=0"]);
    }

    #[test]
    fn one_shield_on_many_rockets() {
        // Whether HSTS is enabled depends on the `Rocket` that's serving.
        let shield = Arc::new(Shield::default());
        let tls = secure(rocket("release").attach(shield.clone()));
        assert_eq!(hsts(&tls, "/"), [DEFAULT]);

        let plain = Client::untracked(rocket("release").attach(shield.clone())).unwrap();
        assert!(hsts(&plain, "/").is_empty());
        assert!(hsts(&secure(rocket("debug").attach(shield.clone())), "/").is_empty());

        assert_eq!(hsts(&tls, "/"), [DEFAULT]);

        let other = Arc::new(Shield::new());
        let plain = Client::untracked(rocket("release").attach(other.clone())).unwrap();
        assert!(hsts(&plain, "/").is_empty());
        let tls = secure(rocket("release").attach(other));
        assert_eq!(hsts(&tls, "/"), [DEFAULT]);
        assert!(hsts(&plain, "/").is_empty());
    }
}
