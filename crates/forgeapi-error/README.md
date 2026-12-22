# forgeapi-error

Unified error type for the [ForgeApi](https://github.com/brothergiez/forge-api) framework.

`ForgeError` carries an HTTP status, a stable machine-readable code, a human-readable
message and optional structured details. Every error is rendered as a consistent JSON
document, and server errors never leak their internal cause to clients.

This crate is an internal building block. Most applications should depend on the
[`forgeapi`](../forgeapi) facade instead.
