#![cfg(feature = "testing")]
#![allow(missing_docs)]

use forgeapi::prelude::*;
use forgeapi::serde_json::{Value, json};

#[derive(Serialize, Deserialize)]
struct Note {
    title: String,
}

fn app() -> ForgeApp {
    let mut app = ForgeApp::new();
    app.post("/notes", |Json(note): Json<Note>| async move {
        (StatusCode::CREATED, Json(note))
    });
    app.get(
        "/whoami",
        |headers: HeaderMap, Query(query): Query<Note>| async move {
            let token = headers
                .get("authorization")
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default();
            format!("{token} {}", query.title)
        },
    );
    app
}

#[tokio::test]
async fn drives_the_whole_application() {
    let app = app().into_test_client().bearer("token-1");

    let response = app
        .post("/notes")
        .json(&json!({ "title": "a" }))
        .send()
        .await;
    response.assert_status(201);
    assert_eq!(response.json::<Value>(), json!({ "title": "a" }));
    assert_eq!(response.header("content-type"), Some("application/json"));

    let response = app.get("/whoami").query(&[("title", "b c")]).send().await;
    assert_eq!(response.assert_success().text(), "Bearer token-1 b c");

    app.get("/missing").send().await.assert_status(404);
}
