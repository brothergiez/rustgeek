/// Marks a request made with credentials, and the response to it, as belonging
/// to one caller.
///
/// Authentication middleware stores this value in the extensions of both, and
/// shared caches then neither serve nor store them. Middleware of your own that
/// identifies callers should do the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Credentialed;
