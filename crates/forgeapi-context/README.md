# forgeapi-context

The request-scoped `RequestContext` of the [ForgeApi](https://github.com/brothergiez/forge-api)
framework.

A context owns everything known about a single request: method, URI, headers, path
parameters, the (lazily buffered) body, the matched route, request-scoped extensions and
a shared handle to the read-only application state. Contexts are never global and are
owned by exactly one request at a time.

Most applications should depend on the [`forgeapi`](../forgeapi) facade instead.
