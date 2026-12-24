#![allow(missing_docs)]

use rustgeek::prelude::*;
use rustgeek::session::{MemorySessions, Session, Sessions};

const SECRET: &str = "0123456789abcdef0123456789abcdef";

#[tokio::test]
async fn keeps_a_value_across_requests() {
    let mut app = GeekApp::new();
    app.middleware(Sessions::new(MemorySessions::new(), SECRET).unwrap());
    app.get("/count", |session: Session| async move {
        let count = session.get::<u32>("count").unwrap().unwrap_or(0) + 1;
        session.set("count", &count).unwrap();
        count.to_string()
    });
    let client = app.into_test_client();

    let first = client.get("/count").send().await;
    first.assert_status(200);
    assert_eq!(first.text(), "1");
    let cookie = first
        .header("set-cookie")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();

    let second = client.get("/count").header("cookie", cookie).send().await;
    second.assert_status(200);
    assert_eq!(second.text(), "2");
}

#[tokio::test]
async fn keeps_a_cookie_session_payload() {
    let mut app = GeekApp::new();
    app.middleware(Sessions::cookie(SECRET).unwrap());
    app.get("/name", |session: Session| async move {
        session.set("name", &"ana").unwrap();
        session.get::<String>("name").unwrap().unwrap()
    });
    let client = app.into_test_client();
    let first = client.get("/name").send().await;
    let cookie = first
        .header("set-cookie")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let second = client.get("/name").header("cookie", cookie).send().await;
    assert_eq!(second.text(), "ana");
}
