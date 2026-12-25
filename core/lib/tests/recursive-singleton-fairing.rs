use rocket::{Rocket, Build, Config};
use rocket::fairing::{self, Fairing, Info, Kind};
use rocket::error::ErrorKind;

struct Singleton(Kind, Kind, bool);

#[rocket::async_trait]
impl Fairing for Singleton {
    fn info(&self) -> Info {
        Info {
            name: "Singleton",
            kind: self.0
        }
    }

    async fn on_ignite(&self, rocket: Rocket<Build>) -> fairing::Result {
        if self.2 {
            Ok(rocket.attach(Singleton(self.1, self.1, false)))
        } else {
            Ok(rocket)
        }
    }
}


// Have => two `Singleton`s. This is okay; we keep the latter.
#[rocket::async_test]
async fn recursive_singleton_ok() {
    let result = rocket::custom(Config::debug_default())
        .attach(Singleton(Kind::Ignite | Kind::Singleton, Kind::Singleton, false))
        .attach(Singleton(Kind::Ignite | Kind::Singleton, Kind::Singleton, false))
        .ignite()
        .await;

    assert!(result.is_ok(), "{:?}", result);

    let result = rocket::custom(Config::debug_default())
        .attach(Singleton(Kind::Ignite | Kind::Singleton, Kind::Singleton, false))
        .attach(Singleton(Kind::Ignite | Kind::Singleton, Kind::Singleton, false))
        .attach(Singleton(Kind::Ignite | Kind::Singleton, Kind::Singleton, false))
        .attach(Singleton(Kind::Ignite | Kind::Singleton, Kind::Singleton, false))
        .ignite()
        .await;

    assert!(result.is_ok(), "{:?}", result);
}

// Have a `Singleton` add itself `on_ignite()`. Since it already ran, the one it
// adds can't be unique, so ensure we error in this case.
#[rocket::async_test]
async fn recursive_singleton_bad() {
    #[track_caller]
    fn assert_err(error: rocket::Error) {
        if let ErrorKind::FailedFairings(v) = error.kind() {
            assert_eq!(v.len(), 1);
            assert_eq!(v[0].name, "Singleton");
        } else {
            panic!("unexpected error: {:?}", error);
        }
    }

    let result = rocket::custom(Config::debug_default())
        .attach(Singleton(Kind::Ignite | Kind::Singleton, Kind::Ignite | Kind::Singleton, true))
        .ignite()
        .await;

    assert_err(result.unwrap_err());

    let result = rocket::custom(Config::debug_default())
        .attach(Singleton(Kind::Ignite | Kind::Singleton, Kind::Singleton, true))
        .ignite()
        .await;

    assert_err(result.unwrap_err());

    let result = rocket::custom(Config::debug_default())
        .attach(Singleton(Kind::Ignite, Kind::Singleton, true))
        .ignite()
        .await;

    assert_err(result.unwrap_err());
}

// A singleton in an `Arc` is the same singleton: only the last one is kept.
#[rocket::async_test]
async fn shared_singleton() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Counter(Arc<AtomicUsize>, usize);

    #[rocket::async_trait]
    impl Fairing for Counter {
        fn info(&self) -> Info {
            Info { name: "Counter", kind: Kind::Ignite | Kind::Singleton }
        }

        async fn on_ignite(&self, rocket: Rocket<Build>) -> fairing::Result {
            self.0.fetch_add(self.1, Ordering::SeqCst);
            Ok(rocket)
        }
    }

    struct Other;

    impl Fairing for Other {
        fn info(&self) -> Info {
            Info { name: "Other", kind: Kind::Singleton }
        }
    }

    let count = Arc::new(AtomicUsize::new(0));
    let rocket = || rocket::custom(Config::debug_default());
    let counter = |n| Counter(count.clone(), n);
    let shared = |n| -> Arc<dyn Fairing> { Arc::new(counter(n)) };
    for (rocket, expected) in [
        (rocket().attach(counter(1)).attach(counter(10)), 10),
        (rocket().attach(counter(1)).attach(Arc::new(counter(10))), 10),
        (rocket().attach(Arc::new(counter(1))).attach(counter(10)), 10),
        (rocket().attach(counter(1)).attach(shared(10)), 10),
        (rocket().attach(shared(1)).attach(Arc::new(counter(10))), 10),
        (rocket().attach(shared(1)).attach(shared(10)), 10),
        // A singleton of another type, shared or not, is another singleton.
        (rocket().attach(counter(1)).attach(Arc::new(Other)), 1),
        (rocket().attach(Arc::new(Other)).attach(shared(1)), 1),
    ] {
        count.store(0, Ordering::SeqCst);
        rocket.ignite().await.unwrap();
        assert_eq!(count.load(Ordering::SeqCst), expected);
    }
}
