//! An in-memory driver for unit tests.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::dialect::Dialect;
use crate::driver::{BoxFuture, Connection, Driver, ExecResult};
use crate::error::DbError;
use crate::row::Row;
use crate::statement::Statement;

#[derive(Default)]
pub(crate) struct MockState {
    pub(crate) connects: AtomicUsize,
    pub(crate) fail_connects: AtomicBool,
    pub(crate) fail_pings: AtomicBool,
    pub(crate) log: Mutex<Vec<String>>,
    pub(crate) results: Mutex<VecDeque<Result<Vec<Row>, DbError>>>,
    /// Batches containing this text fail.
    pub(crate) fail_batch: Mutex<Option<String>>,
    /// Statements containing this text never finish.
    pub(crate) hang: Mutex<Option<String>>,
}

impl MockState {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub(crate) fn push_rows(&self, rows: Vec<Row>) {
        self.results.lock().unwrap().push_back(Ok(rows));
    }

    pub(crate) fn push_error(&self, error: DbError) {
        self.results.lock().unwrap().push_back(Err(error));
    }

    pub(crate) fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn record(&self, entry: String) {
        self.log.lock().unwrap().push(entry);
    }

    async fn hang_on(&self, sql: &str) {
        let hangs = self
            .hang
            .lock()
            .unwrap()
            .as_deref()
            .is_some_and(|needle| sql.contains(needle));
        if hangs {
            std::future::pending::<()>().await;
        }
    }

    fn next(&self) -> Result<Vec<Row>, DbError> {
        self.results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(Vec::new()))
    }
}

pub(crate) struct MockDriver {
    state: Arc<MockState>,
    dialect: Dialect,
}

impl MockDriver {
    pub(crate) fn new(state: Arc<MockState>) -> Self {
        Self {
            state,
            dialect: Dialect::Postgres,
        }
    }

    pub(crate) fn mysql(state: Arc<MockState>) -> Self {
        Self {
            state,
            dialect: Dialect::MySql,
        }
    }
}

impl Driver for MockDriver {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn dialect(&self) -> Dialect {
        self.dialect
    }

    fn connect(&self) -> BoxFuture<'_, Result<Box<dyn Connection>, DbError>> {
        Box::pin(async move {
            if self.state.fail_connects.load(Ordering::SeqCst) {
                return Err(DbError::connect("connection refused", "mock"));
            }
            let id = self.state.connects.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(Box::new(MockConnection {
                id,
                state: self.state.clone(),
            }) as Box<dyn Connection>)
        })
    }
}

struct MockConnection {
    id: usize,
    state: Arc<MockState>,
}

impl Connection for MockConnection {
    fn query<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<Vec<Row>, DbError>> {
        Box::pin(async move {
            self.state
                .record(format!("{}: query {}", self.id, statement.sql()));
            self.state.hang_on(statement.sql()).await;
            self.state.next()
        })
    }

    fn execute<'a>(
        &'a mut self,
        statement: &'a Statement,
    ) -> BoxFuture<'a, Result<ExecResult, DbError>> {
        Box::pin(async move {
            self.state
                .record(format!("{}: execute {}", self.id, statement.sql()));
            self.state.hang_on(statement.sql()).await;
            self.state
                .next()
                .map(|rows| ExecResult::new(rows.len() as u64, None))
        })
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<(), DbError>> {
        Box::pin(async move {
            self.state.record(format!("{}: batch {sql}", self.id));
            self.state.hang_on(sql).await;
            match self.state.fail_batch.lock().unwrap().as_deref() {
                Some(needle) if sql.contains(needle) => Err(DbError::Query {
                    code: Some("42601".to_owned()),
                    message: "syntax error".to_owned(),
                }),
                _ => Ok(()),
            }
        })
    }

    fn ping(&mut self) -> BoxFuture<'_, Result<(), DbError>> {
        Box::pin(async move {
            if self.state.fail_pings.load(Ordering::SeqCst) {
                Err(DbError::Driver("connection reset".into()))
            } else {
                Ok(())
            }
        })
    }

    fn is_closed(&self) -> bool {
        false
    }
}
