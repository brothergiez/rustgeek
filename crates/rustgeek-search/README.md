# rustgeek-search

## Install

Most applications enable the facade feature and pin this crate:

```toml
[dependencies]
rustgeek = { version = "=1.2.4", features = ["meilisearch"] }
rustgeek-search = "=1.2.1"
```

Use feature `elasticsearch` for Elasticsearch and OpenSearch. The crate pin stays the same.

The crate versions can differ from `rustgeek`. See [Install each crate](../../docs/wiki/Install.md).

Search for the [RustGeek](https://github.com/brothergiez/rustgeek) framework.

| Feature | Type | Server |
|---|---|---|
| `meilisearch` | `Meilisearch` | Meilisearch |
| `elasticsearch` | `Elasticsearch` | Elasticsearch and OpenSearch |

```rust,ignore
let search = Meilisearch::new("http://127.0.0.1:7700", "master-key")?;
search.add("products", &product).await?;
let hits = search.search("products", "blue shirt").await?;
```

Documents are JSON objects. A search returns the raw hits so the application
can decode them into its own types.

The facade features are `meilisearch` and `elasticsearch`.
