//! Each queue is four keys sharing a hash tag, so that they stay on one node of
//! a cluster: sorted sets of ready, reserved and failed job identifiers, scored
//! by time, and a hash per job. Scripts make every operation atomic.

use std::fmt;
use std::sync::LazyLock;
use std::time::Duration;

use forgeapi_core::BoxFuture;
use forgeapi_jobs::{
    FailedJob, NewJob, QueueError, QueueSize, QueueStore, ReservedJob, lease_deadline,
};
use redis::aio::ConnectionManager;
use redis::{FromRedisValue, Script, ScriptInvocation};

/// `KEYS`: ready, reserved, failed. `ARGV[1]`: the prefix of job hashes.
macro_rules! script {
    ($name:ident, $body:literal) => {
        static $name: LazyLock<Script> = LazyLock::new(|| Script::new($body));
    };
}

script!(
    PUSH,
    r"
local job = ARGV[1] .. ARGV[2]
redis.call('HSET', job, 'name', ARGV[3], 'payload', ARGV[4], 'max_attempts', ARGV[5],
    'timeout', ARGV[6], 'available_at', ARGV[7], 'attempts', 0)
redis.call('ZADD', KEYS[1], ARGV[7], ARGV[2])
return 1
"
);

script!(
    RESERVE,
    r"
local now = ARGV[2]
-- Jobs whose lease ended are ready again.
for _, id in ipairs(redis.call('ZRANGEBYSCORE', KEYS[2], '-inf', now, 'LIMIT', 0, 100)) do
    redis.call('ZREM', KEYS[2], id)
    redis.call('HDEL', ARGV[1] .. id, 'token')
    redis.call('ZADD', KEYS[1], redis.call('HGET', ARGV[1] .. id, 'available_at'), id)
end
local id = redis.call('ZRANGEBYSCORE', KEYS[1], '-inf', now, 'LIMIT', 0, 1)[1]
if not id then
    return false
end
local job = ARGV[1] .. id
local attempts = redis.call('HINCRBY', job, 'attempts', 1)
local fields = redis.call('HMGET', job, 'name', 'payload', 'max_attempts', 'timeout')
local token = id .. '-' .. attempts .. '-' .. now
redis.call('HSET', job, 'token', token)
redis.call('ZREM', KEYS[1], id)
redis.call('ZADD', KEYS[2], now + fields[4] + ARGV[3], id)
return { id, fields[1], fields[2], attempts, fields[3], fields[4], token }
"
);

script!(
    COMPLETE,
    r"
local job = ARGV[1] .. ARGV[2]
if redis.call('HGET', job, 'token') ~= ARGV[3] then
    return 0
end
redis.call('ZREM', KEYS[2], ARGV[2])
redis.call('DEL', job)
return 1
"
);

script!(
    RELEASE,
    r"
local job = ARGV[1] .. ARGV[2]
if redis.call('HGET', job, 'token') ~= ARGV[3] then
    return 0
end
redis.call('ZREM', KEYS[2], ARGV[2])
redis.call('HDEL', job, 'token')
redis.call('HSET', job, 'available_at', ARGV[4], 'error', ARGV[5])
redis.call('ZADD', KEYS[1], ARGV[4], ARGV[2])
return 1
"
);

script!(
    POSTPONE,
    r"
local job = ARGV[1] .. ARGV[2]
if redis.call('HGET', job, 'token') ~= ARGV[3] then
    return 0
end
redis.call('ZREM', KEYS[2], ARGV[2])
redis.call('HDEL', job, 'token')
redis.call('HINCRBY', job, 'attempts', -1)
redis.call('HSET', job, 'available_at', ARGV[4], 'error', ARGV[5])
redis.call('ZADD', KEYS[1], ARGV[4], ARGV[2])
return 1
"
);

script!(
    FAIL,
    r"
local job = ARGV[1] .. ARGV[2]
if redis.call('HGET', job, 'token') ~= ARGV[3] then
    return 0
end
redis.call('ZREM', KEYS[2], ARGV[2])
redis.call('HDEL', job, 'token')
redis.call('HSET', job, 'error', ARGV[4])
redis.call('ZADD', KEYS[3], ARGV[5], ARGV[2])
return 1
"
);

script!(
    FAILED,
    r"
local jobs = {}
local ids = redis.call('ZREVRANGE', KEYS[3], 0, ARGV[2] - 1, 'WITHSCORES')
for index = 1, #ids, 2 do
    local fields = redis.call('HMGET', ARGV[1] .. ids[index],
        'name', 'payload', 'attempts', 'error')
    jobs[#jobs + 1] = { ids[index], fields[1], fields[2], fields[3], fields[4], ids[index + 1] }
end
return jobs
"
);

script!(
    RETRY,
    r"
if redis.call('ZREM', KEYS[3], ARGV[2]) == 0 then
    return 0
end
local job = ARGV[1] .. ARGV[2]
redis.call('HSET', job, 'attempts', 0, 'available_at', ARGV[3])
redis.call('HDEL', job, 'error')
redis.call('ZADD', KEYS[1], ARGV[3], ARGV[2])
return 1
"
);

script!(
    FORGET,
    r"
if redis.call('ZREM', KEYS[3], ARGV[2]) == 0 then
    return 0
end
redis.call('DEL', ARGV[1] .. ARGV[2])
return 1
"
);

script!(
    SIZE,
    r"
local expired = redis.call('ZCOUNT', KEYS[2], '-inf', ARGV[2])
return {
    redis.call('ZCARD', KEYS[1]) + expired,
    redis.call('ZCARD', KEYS[2]) - expired,
    redis.call('ZCARD', KEYS[3]),
}
"
);

/// A [`QueueStore`] in Redis. Whether queued jobs survive a restart of the
/// server depends on its persistence settings.
#[derive(Clone)]
pub struct RedisQueue {
    connection: ConnectionManager,
    prefix: String,
}

type Reserved = (String, String, String, u32, u32, u64, String);
type Failed = (String, String, String, u32, String, u64);

impl RedisQueue {
    pub(crate) fn new(connection: ConnectionManager, prefix: &str) -> Self {
        Self {
            connection,
            prefix: prefix.to_owned(),
        }
    }

    /// An invocation with the keys of `queue` and the prefix of its job hashes.
    fn script<'a>(&self, script: &'a Script, queue: &str) -> ScriptInvocation<'a> {
        let base = format!("{}:queue:{{{queue}}}", self.prefix);
        let mut invocation = script.prepare_invoke();
        invocation
            .key(format!("{base}:ready"))
            .key(format!("{base}:reserved"))
            .key(format!("{base}:failed"))
            .arg(format!("{base}:job:"));
        invocation
    }

    async fn invoke<T: FromRedisValue>(
        &self,
        invocation: ScriptInvocation<'_>,
    ) -> Result<T, QueueError> {
        invocation
            .invoke_async(&mut self.connection.clone())
            .await
            .map_err(QueueError::store)
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

impl QueueStore for RedisQueue {
    fn push<'a>(&'a self, queue: &'a str, job: NewJob) -> BoxFuture<'a, Result<(), QueueError>> {
        Box::pin(async move {
            let mut invocation = self.script(&PUSH, queue);
            invocation
                .arg(job.id)
                .arg(job.name)
                .arg(job.payload)
                .arg(job.max_attempts)
                .arg(millis(job.timeout))
                .arg(job.available_at);
            self.invoke::<u64>(invocation).await.map(drop)
        })
    }

    fn reserve<'a>(
        &'a self,
        queue: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<Option<ReservedJob>, QueueError>> {
        Box::pin(async move {
            let mut invocation = self.script(&RESERVE, queue);
            // The lease beyond the timeout of the job.
            invocation.arg(now).arg(lease_deadline(0, Duration::ZERO));
            let job: Option<Reserved> = self.invoke(invocation).await?;
            Ok(job.map(
                |(id, name, payload, attempts, max_attempts, timeout, token)| ReservedJob {
                    id,
                    name,
                    payload,
                    attempts,
                    max_attempts,
                    timeout: Duration::from_millis(timeout),
                    token,
                },
            ))
        })
    }

    fn complete<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let mut invocation = self.script(&COMPLETE, queue);
            invocation.arg(id).arg(token);
            self.invoke(invocation).await
        })
    }

    fn release<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let mut invocation = self.script(&RELEASE, queue);
            invocation.arg(id).arg(token).arg(available_at).arg(error);
            self.invoke(invocation).await
        })
    }

    fn postpone<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        available_at: u64,
        error: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let mut invocation = self.script(&POSTPONE, queue);
            invocation.arg(id).arg(token).arg(available_at).arg(error);
            self.invoke(invocation).await
        })
    }

    fn fail<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        token: &'a str,
        error: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let mut invocation = self.script(&FAIL, queue);
            invocation.arg(id).arg(token).arg(error).arg(now);
            self.invoke(invocation).await
        })
    }

    fn failed<'a>(
        &'a self,
        queue: &'a str,
        limit: usize,
    ) -> BoxFuture<'a, Result<Vec<FailedJob>, QueueError>> {
        Box::pin(async move {
            // To Redis, an end of -1 would mean everything.
            if limit == 0 {
                return Ok(Vec::new());
            }
            let mut invocation = self.script(&FAILED, queue);
            invocation.arg(limit);
            let jobs: Vec<Failed> = self.invoke(invocation).await?;
            Ok(jobs
                .into_iter()
                .map(
                    |(id, name, payload, attempts, error, failed_at)| FailedJob {
                        id,
                        name,
                        payload,
                        attempts,
                        error,
                        failed_at,
                    },
                )
                .collect())
        })
    }

    fn retry<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let mut invocation = self.script(&RETRY, queue);
            invocation.arg(id).arg(now);
            self.invoke(invocation).await
        })
    }

    fn forget<'a>(
        &'a self,
        queue: &'a str,
        id: &'a str,
    ) -> BoxFuture<'a, Result<bool, QueueError>> {
        Box::pin(async move {
            let mut invocation = self.script(&FORGET, queue);
            invocation.arg(id);
            self.invoke(invocation).await
        })
    }

    fn size<'a>(
        &'a self,
        queue: &'a str,
        now: u64,
    ) -> BoxFuture<'a, Result<QueueSize, QueueError>> {
        Box::pin(async move {
            let mut invocation = self.script(&SIZE, queue);
            invocation.arg(now);
            let (pending, reserved, failed) = self.invoke(invocation).await?;
            Ok(QueueSize {
                pending,
                reserved,
                failed,
            })
        })
    }
}

impl fmt::Debug for RedisQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RedisQueue")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}
