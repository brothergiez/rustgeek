# forgeapi-controller

Handler abstraction and typed extractors for the
[ForgeApi](https://github.com/brothergiez/forge-api) framework.

Any `async fn` whose arguments implement `FromContext` and whose return type implements
`IntoResponse` is a handler:

```rust,ignore
async fn show(Path(id): Path<u64>, State(db): State<Database>) -> ForgeResult<Json<User>> {
    db.find(id).await.map(Json)
}
```

Built-in extractors: `Path`, `Query`, `Json`, `State`, `Extension`, `HeaderMap`,
`Method`, `Uri`, `Version`, `PathParams`, `Bytes`, `String`, `Body`, plus `Option<T>`
and `Result<T, ForgeError>` wrappers.

Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
