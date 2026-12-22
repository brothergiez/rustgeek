# forgeapi-serializer

JSON support for the [ForgeApi](https://github.com/brothergiez/forge-api) framework.

- `Json<T>` response wrapper with `Content-Type: application/json`.
- Strict JSON decoding that maps malformed payloads to `400 Bad Request` and
  structurally invalid payloads to `422 Unprocessable Entity`.
- `Content-Type` checks for JSON media types, including `+json` suffixes.

Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
