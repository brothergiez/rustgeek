# Security policy

## Supported versions

Security fixes are released for the latest `1.x` version. Upgrading within `1.x`
does not break your code, as described in [stability](docs/stability.md).

## Reporting a vulnerability

Please do not open a public issue. Report it privately through
[GitHub security advisories](https://github.com/brothergiez/forge-api/security/advisories/new),
with the affected version, the impact and, if you can, a way to reproduce it.
You will get an answer within a week.

## What ForgeApi does by default

- Limits request bodies (2 MiB), request time (30 s), connections (10,000),
  HTTP/2 streams per connection (100), header read time, idle connections (60 s)
  and clients that stop reading (30 s).
- Turns panics into `500` responses and never sends internal error messages to
  clients.
- Normalizes request paths and rejects dot segments, so that routing and path
  checks see the same path.
- Escapes request data in error logs.
- Redacts secrets read with `Secret` in `Debug` output.
- Binds query parameters; the query builder rejects `UPDATE` and `DELETE`
  without a condition.
- Verifies TLS certificates when TLS is required, and never silently serves or
  connects in plain text when TLS was configured.

Opt in to `SecurityHeaders`, `Cors`, `CrossOriginProtection`, `RateLimit` and
authentication as your API needs them.

## What you should know

- **Database encryption.** PostgreSQL connections encrypt when the server offers
  it but, by default, without verifying the certificate: set `sslmode=require` or
  `sslrootcert`. MySQL connections are plain text unless you set
  `require_ssl=true` or `ssl_ca`. Redis needs a `rediss://` URL.
- **MongoDB filters.** `Document` filters are passed to the server as they are.
  Never build one from client JSON, which can contain operators such as `$ne`
  or `$where`; take typed fields and build the filter yourself.
- **Public endpoints.** `/metrics` and `/health*` have no authentication of their
  own. Protect them or block them at your proxy.
- **Reverse proxies.** Rate limits identify clients by the peer address, which
  behind a proxy is the proxy. Use `RateLimit::key_by` with a header that your
  proxy sets and overwrites.
- **Rate limits are per process**, so several instances allow a multiple of the
  limit.
- **HTTP/2 flow control.** A client that keeps a connection alive but stops
  accepting response data on its streams can hold them, up to the limits above.
  A proxy in front limits this further.
- **WebSockets at shutdown** are asked to close, but not cut off when the
  shutdown timeout passes.
- **Development tools.** Setting `FORGEAPI_INTROSPECT` makes an application
  write its route table and exit instead of serving. Do not set it in
  production.
