use std::net::SocketAddr;

/// The address of the peer that sent a request.
///
/// The HTTP transport stores this value in the request extensions of every
/// request it accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RemoteAddr(pub SocketAddr);
