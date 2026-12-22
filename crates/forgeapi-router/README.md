# forgeapi-router

The routing engine of the [ForgeApi](https://github.com/brothergiez/forge-api) framework.

- Segment trie with `O(segments)` static lookups.
- Static, parameter (`:id`), constrained parameter (`:id<int>`) and wildcard (`*path`) segments.
- Deterministic precedence: static > parameter > wildcard, with backtracking.
- `404 Not Found` vs `405 Method Not Allowed` detection with the allowed method list.
- Automatic `HEAD` support for `GET` routes.
- Named routes and URL generation.

The router is generic over the endpoint type, so it can be used independently of the
rest of the framework. Most applications should depend on the [`forgeapi`](../forgeapi)
facade instead.
