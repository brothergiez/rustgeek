//! In-process benchmarks of the request path, without sockets.
//!
//! ```text
//! cargo bench -p rustgeek --features auth,postgres
//! ```
//!
//! The database benchmarks run when `RUSTGEEK_BENCH_POSTGRES_URL` is set.

#![allow(missing_docs)]

use std::hint::black_box;
use std::sync::Arc;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use rustgeek::auth::{Authenticate, Claims, Jwt, Require};
use rustgeek::middleware::{Logger, Metrics, RequestIdMiddleware, SecurityHeaders};
use rustgeek::prelude::*;
use rustgeek::{HeaderName, HeaderValue};
use tokio::runtime::{Builder, Runtime};

#[derive(Clone, Serialize, Deserialize)]
struct Item {
    id: u64,
    name: String,
    tags: Vec<String>,
    active: bool,
}

fn items(count: u64) -> Vec<Item> {
    (0..count)
        .map(|id| Item {
            id,
            name: format!("item-{id}"),
            tags: vec!["a".to_owned(), "b".to_owned()],
            active: id % 2 == 0,
        })
        .collect()
}

/// Serialized without copying, so that the benchmark measures serialization
/// rather than cloning the list.
#[derive(Clone)]
struct Shared(Arc<Vec<Item>>);

impl Serialize for Shared {
    fn serialize<S: rustgeek::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

fn runtime() -> Runtime {
    Builder::new_multi_thread().enable_all().build().unwrap()
}

fn get(path: &str) -> Request {
    Request::builder().uri(path).body(Body::empty()).unwrap()
}

fn post(path: &str, body: Bytes) -> Request {
    Request::builder()
        .method(Method::POST)
        .uri(path)
        .header("content-type", "application/json")
        .body(Body::from(body))
        .unwrap()
}

/// Handles the request and reads the whole response.
async fn run(service: &ForgeService, request: Request) -> usize {
    let response = service.handle(request).await;
    assert!(response.status().is_success(), "{}", response.status());
    response.into_body().collect().await.unwrap().len()
}

fn bench(c: &mut Criterion, name: &str, service: &ForgeService, request: impl Fn() -> Request) {
    let runtime = runtime();
    c.bench_function(name, |b| {
        b.to_async(&runtime)
            .iter(|| run(service, black_box(request())));
    });
}

fn routing(c: &mut Criterion) {
    let mut app = ForgeApp::new();
    app.get("/", || async { "Hello, World!" });
    for index in 0..200 {
        app.get(&format!("/api/resource{index}/list"), || async { "ok" });
    }
    app.get(
        "/users/:user/posts/:post",
        |Path(ids): Path<(u64, u64)>| async move { (ids.0 + ids.1).to_string() },
    );
    let service = app.into_service();

    bench(c, "hello_world", &service, || get("/"));
    bench(c, "routing/static_among_200", &service, || {
        get("/api/resource150/list")
    });
    bench(c, "routing/dynamic", &service, || get("/users/42/posts/7"));
}

fn bodies(c: &mut Criterion) {
    let list = Shared(Arc::new(items(100)));
    let large = Bytes::from(vec![b'x'; 1 << 20]);
    let mut app = ForgeApp::new();
    app.get("/items", move || {
        let list = list.clone();
        async move { Json(list) }
    });
    app.post("/items", |Json(list): Json<Vec<Item>>| async move {
        list.len().to_string()
    });
    let response = large.clone();
    app.get("/large", move || {
        let response = response.clone();
        async move { response }
    });
    app.post(
        "/large",
        |body: Bytes| async move { body.len().to_string() },
    );
    let service = app.into_service();

    bench(c, "json/serialize_100_items", &service, || get("/items"));
    let body = Bytes::from(rustgeek::serde_json::to_vec(&items(1000)).unwrap());
    bench(c, "json/deserialize_1000_items", &service, || {
        post("/items", body.clone())
    });
    bench(c, "body/response_1mib", &service, || get("/large"));
    bench(c, "body/request_1mib", &service, || {
        post("/large", large.clone())
    });
}

fn layers(c: &mut Criterion) {
    let mut app = ForgeApp::new();
    app.middleware(Metrics::new())
        .middleware(RequestIdMiddleware::new())
        .middleware(Logger::new())
        .middleware(SecurityHeaders::new());
    app.get("/", || async { "ok" });
    let service = app.into_service();
    bench(c, "middleware/four_built_in", &service, || get("/"));

    let jwt = Jwt::hs256("a benchmark secret of at least 32 bytes").unwrap();
    let token = jwt.sign(Claims::new("42").role("admin")).unwrap();
    let authorization = HeaderValue::try_from(format!("Bearer {token}")).unwrap();
    let mut app = ForgeApp::new();
    app.middleware(Authenticate::new(jwt));
    app.get("/", || async { "ok" })
        .middleware(Require::role("admin"));
    let service = app.into_service();
    bench(c, "auth/jwt_hs256_and_role", &service, || {
        let mut request = get("/");
        request.headers_mut().insert(
            HeaderName::from_static("authorization"),
            authorization.clone(),
        );
        request
    });
}

fn concurrency(c: &mut Criterion) {
    let mut app = ForgeApp::new();
    app.get("/", || async { "Hello, World!" });
    let service = app.into_service();
    let runtime = runtime();

    let mut group = c.benchmark_group("concurrency");
    for tasks in [100_u64, 1000] {
        group.throughput(Throughput::Elements(tasks));
        group.bench_function(BenchmarkId::from_parameter(tasks), |b| {
            b.to_async(&runtime).iter(|| async {
                let mut set = tokio::task::JoinSet::new();
                for _ in 0..tasks {
                    let service = service.clone();
                    set.spawn(async move { run(&service, get("/")).await });
                }
                while let Some(result) = set.join_next().await {
                    result.unwrap();
                }
            });
        });
    }
    group.finish();
}

fn database(c: &mut Criterion) {
    let Ok(url) = std::env::var("RUSTGEEK_BENCH_POSTGRES_URL") else {
        return;
    };
    let runtime = runtime();
    let db = runtime
        .block_on(rustgeek::database::postgres::connect(
            &url,
            rustgeek::database::PoolOptions::new().max_connections(10),
        ))
        .unwrap();
    let mut app = ForgeApp::new();
    app.state(db);
    app.get(
        "/:id",
        |State(db): State<rustgeek::database::Database>, Path(id): Path<i64>| async move {
            let row: (i64,) = db.query("SELECT $1::bigint").bind(id).fetch_one().await?;
            Ok::<_, ForgeError>(row.0.to_string())
        },
    );
    let service = app.into_service();

    c.bench_function("database/postgres_round_trip", |b| {
        b.to_async(&runtime)
            .iter(|| run(&service, black_box(get("/42"))));
    });
}

criterion_group!(benches, routing, bodies, layers, concurrency, database);
criterion_main!(benches);
