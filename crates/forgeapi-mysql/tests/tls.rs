//! TLS against a real MySQL server, started by `scripts/tls-test-servers.sh`.

use forgeapi_database::{Database, DbError, PoolOptions};

async fn connect(url: &str) -> Result<Database, DbError> {
    forgeapi_mysql::connect(url, PoolOptions::new().max_connections(1)).await
}

#[tokio::test]
async fn encrypts_and_checks_the_server() {
    let (Ok(url), Ok(ca)) = (
        std::env::var("FORGEAPI_TEST_MYSQL_TLS_URL"),
        std::env::var("FORGEAPI_TEST_TLS_CA"),
    ) else {
        eprintln!("FORGEAPI_TEST_MYSQL_TLS_URL is not set; skipping");
        return;
    };

    let db = connect(&format!("{url}?ssl_ca={ca}")).await.unwrap();
    let cipher: String = db
        .query("SELECT VARIABLE_VALUE FROM performance_schema.session_status WHERE VARIABLE_NAME = 'Ssl_cipher'")
        .fetch_one()
        .await
        .unwrap();
    assert!(!cipher.is_empty());

    // The authority is private, so the certificate is rejected without it.
    assert!(connect(&format!("{url}?require_ssl=true")).await.is_err());
    // As is a certificate for another host.
    let by_address = url.replace("localhost", "127.0.0.1");
    assert!(connect(&format!("{by_address}?ssl_ca={ca}")).await.is_err());
    // This server refuses plaintext, the default.
    assert!(connect(&url).await.is_err());
}
