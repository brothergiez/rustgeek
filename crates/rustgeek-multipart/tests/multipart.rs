#![allow(missing_docs)]

use rustgeek_context::RequestContext;
use rustgeek_controller::FromContext;
use rustgeek_core::{Body, ForgeError, Request, StatusCode};
use rustgeek_multipart::Multipart;

const BODY: &str = "--XYZ\r\n\
    Content-Disposition: form-data; name=\"title\"\r\n\r\n\
    Liburan\r\n\
    --XYZ\r\n\
    Content-Disposition: form-data; name=\"photo\"; filename=\"../beach.txt\"\r\n\
    Content-Type: text/plain\r\n\r\n\
    sand and sea\r\n\
    --XYZ--\r\n";

fn context(content_type: &str, body: Body) -> RequestContext {
    let request = Request::builder()
        .method("POST")
        .header("content-type", content_type)
        .body(body)
        .unwrap();
    RequestContext::new(request, Default::default())
}

async fn form(ctx: &mut RequestContext) -> Result<Multipart, ForgeError> {
    Multipart::from_context(ctx).await
}

/// A body whose length is unknown, as with chunked requests.
fn streamed(body: &'static str) -> Body {
    let chunks = body
        .as_bytes()
        .chunks(7)
        .map(Ok::<_, std::io::Error>)
        .collect::<Vec<_>>();
    Body::from_stream(futures_util::stream::iter(chunks))
}

#[tokio::test]
async fn reads_fields_and_files() {
    let mut ctx = context("multipart/form-data; boundary=XYZ", streamed(BODY));
    let mut form = form(&mut ctx).await.unwrap();

    let title = form.next_field().await.unwrap().unwrap();
    assert_eq!(title.name(), Some("title"));
    assert_eq!(title.file_name(), None);
    assert_eq!(title.text().await.unwrap(), "Liburan");

    let photo = form.next_field().await.unwrap().unwrap();
    assert_eq!(photo.file_name(), Some("../beach.txt"));
    assert_eq!(photo.safe_file_name().as_deref(), Some("beach.txt"));
    assert_eq!(photo.content_type(), Some("text/plain"));
    assert_eq!(photo.into_body().collect().await.unwrap(), "sand and sea");

    assert!(form.next_field().await.unwrap().is_none());
}

#[tokio::test]
async fn enforces_the_body_limit() {
    for body in [Body::from(BODY), streamed(BODY)] {
        let mut ctx = context("multipart/form-data; boundary=XYZ", body);
        ctx.set_body_limit(40);
        let error = match form(&mut ctx).await {
            Err(error) => error,
            Ok(mut form) => loop {
                match form.next_field().await {
                    Err(error) => break error,
                    Ok(field) => assert!(field.is_some(), "the limit was not enforced"),
                }
            },
        };
        assert_eq!(error.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
}

#[tokio::test]
async fn limits_the_number_of_parts() {
    let mut ctx = context("multipart/form-data; boundary=XYZ", Body::from(BODY));
    let mut form = form(&mut ctx).await.unwrap();
    form.max_fields(1);
    form.next_field().await.unwrap().unwrap();
    let error = form.next_field().await.unwrap_err();
    assert_eq!(error.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn rejects_other_and_broken_requests() {
    for (content_type, status) in [
        ("application/json", StatusCode::UNSUPPORTED_MEDIA_TYPE),
        ("multipart/form-data", StatusCode::BAD_REQUEST),
    ] {
        let mut ctx = context(content_type, Body::from(BODY));
        assert_eq!(form(&mut ctx).await.unwrap_err().status(), status);
    }

    let truncated = &BODY[..BODY.find("sea").unwrap()];
    let mut ctx = context("multipart/form-data; boundary=XYZ", Body::from(truncated));
    let mut form = form(&mut ctx).await.unwrap();
    form.next_field().await.unwrap().unwrap();
    let file = form.next_field().await.unwrap().unwrap();
    assert_eq!(
        file.bytes().await.unwrap_err().status(),
        StatusCode::BAD_REQUEST
    );
}
