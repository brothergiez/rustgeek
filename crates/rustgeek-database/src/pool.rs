use std::collections::VecDeque;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, timeout_at};

use crate::dialect::Dialect;
use crate::driver::{Connection, Driver};
use crate::error::DbError;

/// Connection pool settings.
///
/// ```
/// use std::time::Duration;
/// use rustgeek_database::PoolOptions;
///
/// let options = PoolOptions::new()
///     .max_connections(20)
///     .acquire_timeout(Duration::from_secs(5))
///     .idle_timeout(Some(Duration::from_secs(300)));
/// assert_eq!(options.get_max_connections(), 20);
/// ```
#[derive(Debug, Clone)]
pub struct PoolOptions {
    max_connections: u32,
    min_connections: u32,
    acquire_timeout: Duration,
    idle_timeout: Option<Duration>,
    max_lifetime: Option<Duration>,
    test_before_acquire: bool,
}

impl Default for PoolOptions {
    fn default() -> Self {
        Self {
            max_connections: 10,
            min_connections: 0,
            acquire_timeout: Duration::from_secs(30),
            idle_timeout: Some(Duration::from_secs(600)),
            max_lifetime: Some(Duration::from_secs(1800)),
            test_before_acquire: true,
        }
    }
}

impl PoolOptions {
    /// The default options: up to 10 connections, a 30 second acquire timeout,
    /// connections closed after 10 idle minutes or 30 minutes of age, and a ping
    /// before reusing an idle connection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Maximum number of open connections. Values below 1 are raised to 1.
    pub fn max_connections(mut self, max: u32) -> Self {
        self.max_connections = max.max(1);
        self
    }

    /// Number of connections opened by [`Pool::warm_up`].
    pub fn min_connections(mut self, min: u32) -> Self {
        self.min_connections = min;
        self
    }

    /// How long [`Pool::acquire`] waits for a connection.
    pub fn acquire_timeout(mut self, timeout: Duration) -> Self {
        self.acquire_timeout = timeout;
        self
    }

    /// How long a connection may stay idle before it is closed. `None` keeps idle
    /// connections open.
    pub fn idle_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.idle_timeout = timeout;
        self
    }

    /// How long a connection may live before it is closed. `None` disables the
    /// limit.
    pub fn max_lifetime(mut self, lifetime: Option<Duration>) -> Self {
        self.max_lifetime = lifetime;
        self
    }

    /// Whether to ping idle connections before handing them out.
    pub fn test_before_acquire(mut self, test: bool) -> Self {
        self.test_before_acquire = test;
        self
    }

    /// Maximum number of open connections.
    pub fn get_max_connections(&self) -> u32 {
        self.max_connections
    }

    /// Number of connections opened by [`Pool::warm_up`].
    pub fn get_min_connections(&self) -> u32 {
        self.min_connections
    }

    /// How long [`Pool::acquire`] waits for a connection.
    pub fn get_acquire_timeout(&self) -> Duration {
        self.acquire_timeout
    }
}

struct Idle {
    connection: Box<dyn Connection>,
    created: Instant,
    since: Instant,
}

struct Inner {
    driver: Box<dyn Driver>,
    options: PoolOptions,
    semaphore: Arc<Semaphore>,
    idle: Mutex<VecDeque<Idle>>,
    size: AtomicU32,
    closed: AtomicBool,
}

impl Inner {
    fn idle(&self) -> MutexGuard<'_, VecDeque<Idle>> {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn expired(&self, created: Instant, idle_since: Option<Instant>) -> bool {
        let now = Instant::now();
        let too_old = self
            .options
            .max_lifetime
            .is_some_and(|lifetime| now.duration_since(created) >= lifetime);
        let too_idle = match (self.options.idle_timeout, idle_since) {
            (Some(timeout), Some(since)) => now.duration_since(since) >= timeout,
            _ => false,
        };
        too_old || too_idle
    }

    fn discard(&self, connection: Box<dyn Connection>) {
        self.size.fetch_sub(1, Ordering::Relaxed);
        drop(connection);
    }
}

/// A pool of database connections.
///
/// Connections are opened lazily, up to the configured maximum, and reused.
/// Acquiring waits until a connection is free or the acquire timeout elapses.
/// Idle connections that are too old, idle for too long or fail a ping are
/// replaced transparently. The pool is cheap to clone.
#[derive(Clone)]
pub struct Pool {
    inner: Arc<Inner>,
}

impl Pool {
    /// Creates a pool. No connection is opened until one is needed; see
    /// [`Pool::warm_up`].
    pub fn new(driver: impl Driver, options: PoolOptions) -> Self {
        Self {
            inner: Arc::new(Inner {
                driver: Box::new(driver),
                semaphore: Arc::new(Semaphore::new(options.max_connections as usize)),
                options,
                idle: Mutex::new(VecDeque::new()),
                size: AtomicU32::new(0),
                closed: AtomicBool::new(false),
            }),
        }
    }

    /// The SQL dialect of the database.
    pub fn dialect(&self) -> Dialect {
        self.inner.driver.dialect()
    }

    /// The driver name, such as `postgres`.
    pub fn driver_name(&self) -> &'static str {
        self.inner.driver.name()
    }

    /// The pool settings.
    pub fn options(&self) -> &PoolOptions {
        &self.inner.options
    }

    /// Number of open connections, in use or idle.
    pub fn size(&self) -> u32 {
        self.inner.size.load(Ordering::Relaxed)
    }

    /// Number of idle connections.
    pub fn num_idle(&self) -> usize {
        self.inner.idle().len()
    }

    /// Whether the pool was closed.
    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::Acquire)
    }

    /// Opens connections until at least `min_connections` (and at least one) are
    /// open, verifying that the database is reachable.
    pub async fn warm_up(&self) -> Result<(), DbError> {
        let options = &self.inner.options;
        let target = options.min_connections.clamp(1, options.max_connections);
        let mut connections = Vec::new();
        while self.size() < target {
            connections.push(self.acquire().await?);
        }
        if connections.is_empty() {
            let mut connection = self.acquire().await?;
            connection.ping().await?;
        }
        Ok(())
    }

    /// Takes a connection from the pool, opening one if needed.
    ///
    /// The connection returns to the pool when the guard is dropped.
    pub async fn acquire(&self) -> Result<PooledConnection, DbError> {
        if self.is_closed() {
            return Err(DbError::PoolClosed);
        }
        let deadline = Instant::now() + self.inner.options.acquire_timeout;
        let permit = match timeout_at(deadline, self.inner.semaphore.clone().acquire_owned()).await
        {
            Ok(Ok(permit)) => permit,
            Ok(Err(_)) => return Err(DbError::PoolClosed),
            Err(_) => return Err(DbError::PoolTimedOut),
        };

        loop {
            let idle = self.inner.idle().pop_back();
            let Some(mut idle) = idle else {
                break;
            };
            if idle.connection.is_closed() || self.inner.expired(idle.created, Some(idle.since)) {
                self.inner.discard(idle.connection);
                continue;
            }
            if self.inner.options.test_before_acquire {
                match timeout_at(deadline, idle.connection.ping()).await {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => {
                        tracing::debug!(%error, "discarding a broken database connection");
                        self.inner.discard(idle.connection);
                        continue;
                    }
                    Err(_) => {
                        self.inner.discard(idle.connection);
                        return Err(DbError::PoolTimedOut);
                    }
                }
            }
            return Ok(self.guard(idle.connection, idle.created, permit));
        }

        let connection = match timeout_at(deadline, self.inner.driver.connect()).await {
            Ok(result) => result?,
            Err(_) => return Err(DbError::PoolTimedOut),
        };
        self.inner.size.fetch_add(1, Ordering::Relaxed);
        tracing::debug!(
            driver = self.driver_name(),
            size = self.size(),
            "opened a database connection"
        );
        Ok(self.guard(connection, Instant::now(), permit))
    }

    fn guard(
        &self,
        connection: Box<dyn Connection>,
        created: Instant,
        permit: OwnedSemaphorePermit,
    ) -> PooledConnection {
        PooledConnection {
            connection: Some(connection),
            created,
            pool: self.inner.clone(),
            discard: false,
            _permit: permit,
        }
    }

    /// Closes the pool: idle connections are closed now, connections in use when
    /// they are released, and further acquisitions fail.
    pub fn close(&self) {
        self.inner.closed.store(true, Ordering::Release);
        self.inner.semaphore.close();
        let idle: Vec<Idle> = self.inner.idle().drain(..).collect();
        for idle in idle {
            self.inner.discard(idle.connection);
        }
    }
}

impl fmt::Debug for Pool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pool")
            .field("driver", &self.driver_name())
            .field("size", &self.size())
            .field("idle", &self.num_idle())
            .field("max_connections", &self.inner.options.max_connections)
            .finish()
    }
}

/// A connection borrowed from a [`Pool`]. It returns to the pool when dropped.
pub struct PooledConnection {
    connection: Option<Box<dyn Connection>>,
    created: Instant,
    pool: Arc<Inner>,
    discard: bool,
    _permit: OwnedSemaphorePermit,
}

impl PooledConnection {
    /// Closes the connection on release instead of returning it to the pool, for
    /// example when its session state is unknown.
    pub fn discard(&mut self) {
        self.discard = true;
    }

    /// Undoes [`discard`](Self::discard). Together they cover an operation that
    /// leaves the session unusable if it is cancelled or fails halfway.
    pub(crate) fn keep(&mut self) {
        self.discard = false;
    }
}

impl Deref for PooledConnection {
    type Target = dyn Connection;

    fn deref(&self) -> &Self::Target {
        self.connection
            .as_deref()
            .expect("connection is present until dropped")
    }
}

impl DerefMut for PooledConnection {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.connection
            .as_deref_mut()
            .expect("connection is present until dropped")
    }
}

impl Drop for PooledConnection {
    fn drop(&mut self) {
        let Some(connection) = self.connection.take() else {
            return;
        };
        let pool = &self.pool;
        if self.discard
            || connection.is_closed()
            || pool.closed.load(Ordering::Acquire)
            || pool.expired(self.created, None)
        {
            pool.discard(connection);
        } else {
            pool.idle().push_back(Idle {
                connection,
                created: self.created,
                since: Instant::now(),
            });
        }
    }
}

impl fmt::Debug for PooledConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PooledConnection")
            .field("discard", &self.discard)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{MockDriver, MockState};

    fn pool(state: &Arc<MockState>, options: PoolOptions) -> Pool {
        Pool::new(MockDriver::new(state.clone()), options)
    }

    #[tokio::test]
    async fn reuses_connections() {
        let state = MockState::new();
        let pool = pool(&state, PoolOptions::new());

        drop(pool.acquire().await.unwrap());
        drop(pool.acquire().await.unwrap());
        assert_eq!(state.connects.load(Ordering::SeqCst), 1);
        assert_eq!(pool.size(), 1);
        assert_eq!(pool.num_idle(), 1);
    }

    #[tokio::test]
    async fn limits_open_connections() {
        let state = MockState::new();
        let pool = pool(
            &state,
            PoolOptions::new()
                .max_connections(2)
                .acquire_timeout(Duration::from_millis(50)),
        );

        let first = pool.acquire().await.unwrap();
        let _second = pool.acquire().await.unwrap();
        assert!(matches!(
            pool.acquire().await.unwrap_err(),
            DbError::PoolTimedOut
        ));

        let waiter = {
            let pool = pool.clone();
            tokio::spawn(async move { pool.acquire().await.map(|_| ()) })
        };
        tokio::time::sleep(Duration::from_millis(10)).await;
        drop(first);
        waiter.await.unwrap().unwrap();
        assert_eq!(state.connects.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn replaces_broken_and_expired_connections() {
        let state = MockState::new();
        let pool = pool(&state, PoolOptions::new());

        let connection = pool.acquire().await.unwrap();
        state.fail_pings.store(true, Ordering::SeqCst);
        drop(connection);
        let _replacement = pool.acquire().await.unwrap();
        assert_eq!(state.connects.load(Ordering::SeqCst), 2);
        assert_eq!(pool.size(), 1);

        let state = MockState::new();
        let pool = pool_with_lifetime(&state);
        drop(pool.acquire().await.unwrap());
        tokio::time::sleep(Duration::from_millis(30)).await;
        drop(pool.acquire().await.unwrap());
        assert_eq!(state.connects.load(Ordering::SeqCst), 2);
    }

    fn pool_with_lifetime(state: &Arc<MockState>) -> Pool {
        pool(
            state,
            PoolOptions::new().max_lifetime(Some(Duration::from_millis(20))),
        )
    }

    #[tokio::test]
    async fn discards_marked_connections() {
        let state = MockState::new();
        let pool = pool(&state, PoolOptions::new());

        let mut connection = pool.acquire().await.unwrap();
        connection.discard();
        drop(connection);
        assert_eq!(pool.size(), 0);
        assert_eq!(pool.num_idle(), 0);
    }

    #[tokio::test]
    async fn warms_up_and_closes() {
        let state = MockState::new();
        let pool = pool(&state, PoolOptions::new().min_connections(3));
        pool.warm_up().await.unwrap();
        assert_eq!(pool.size(), 3);
        assert_eq!(pool.num_idle(), 3);

        pool.close();
        assert_eq!(pool.size(), 0);
        assert!(matches!(
            pool.acquire().await.unwrap_err(),
            DbError::PoolClosed
        ));
    }

    #[tokio::test]
    async fn reports_connection_failures() {
        let state = MockState::new();
        state.fail_connects.store(true, Ordering::SeqCst);
        let pool = pool(&state, PoolOptions::new());
        assert!(matches!(
            pool.warm_up().await.unwrap_err(),
            DbError::Connect { .. }
        ));
        assert_eq!(pool.size(), 0);
    }
}
