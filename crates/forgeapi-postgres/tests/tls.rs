//! TLS against a real PostgreSQL server, started by
//! `scripts/tls-test-servers.sh`.

use forgeapi_database::{Database, DbError, PoolOptions};

async fn connect(url: &str) -> Result<Database, DbError> {
    forgeapi_postgres::connect(url, PoolOptions::new().max_connections(1)).await
}

async fn encrypted(db: &Database) -> bool {
    db.query("SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()")
        .fetch_one()
        .await
        .unwrap()
}

#[tokio::test]
async fn encrypts_and_checks_the_server() {
    let (Ok(url), Ok(ca)) = (
        std::env::var("FORGEAPI_TEST_POSTGRES_TLS_URL"),
        std::env::var("FORGEAPI_TEST_TLS_CA"),
    ) else {
        eprintln!("FORGEAPI_TEST_POSTGRES_TLS_URL is not set; skipping");
        return;
    };

    for mode in ["require", "verify-full"] {
        let db = connect(&format!("{url}?sslmode={mode}&sslrootcert={ca}"))
            .await
            .unwrap();
        assert!(encrypted(&db).await, "{mode}");
    }

    // The authority is private, so the certificate is rejected without it.
    assert!(connect(&format!("{url}?sslmode=require")).await.is_err());
    // As is a certificate for another host.
    let by_address = url.replace("localhost", "127.0.0.1");
    assert!(
        connect(&format!("{by_address}?sslrootcert={ca}"))
            .await
            .is_err()
    );

    // By default the connection is encrypted, without checking the server.
    assert!(encrypted(&connect(&url).await.unwrap()).await);
    let db = connect(&format!("{url}?sslmode=disable")).await.unwrap();
    assert!(!encrypted(&db).await);
}
