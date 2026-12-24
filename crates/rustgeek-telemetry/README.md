# rustgeek-telemetry

OTLP metric export for the [RustGeek](https://github.com/brothergiez/rustgeek)
framework. Datadog, New Relic, Grafana and other collectors accept this format.

```rust,ignore
let exporter = OtlpExporter::datadog(api_key)?;
exporter.export("orders-api", &metrics.render()).await?;
```

```rust,ignore
let exporter = OtlpExporter::new_relic(license_key)?;
exporter.export("orders-api", &metrics.render()).await?;
```

`OtlpExporter::new(endpoint, header, value)` sends to any OTLP HTTP collector.
`export` reads the Prometheus text from `Metrics::render` and posts OTLP JSON
to `/v1/metrics`.

The facade feature is `telemetry`.
