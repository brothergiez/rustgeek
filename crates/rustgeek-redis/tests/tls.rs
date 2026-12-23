//! TLS against a real Redis server, started by `scripts/tls-test-servers.sh`.

use rustgeek_redis::Redis;

#[tokio::test]
async fn encrypts_and_checks_the_server() {
    let (Ok(url), Ok(ca)) = (
        std::env::var("RUSTGEEK_TEST_REDIS_TLS_URL"),
        std::env::var("RUSTGEEK_TEST_TLS_CA"),
    ) else {
        eprintln!("RUSTGEEK_TEST_REDIS_TLS_URL is not set; skipping");
        return;
    };

    let redis = Redis::connect_with_root_cert(&url, &ca).await.unwrap();
    redis.ping().await.unwrap();

    // The authority is private, so the certificate is rejected without it.
    assert!(Redis::connect(&url).await.is_err());
    // As is a certificate for another host.
    let by_address = url.replace("localhost", "127.0.0.1");
    assert!(
        Redis::connect_with_root_cert(&by_address, &ca)
            .await
            .is_err()
    );
}
