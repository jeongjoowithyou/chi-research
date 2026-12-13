//! A few of chi's middlewares, chosen because each one leans on a different
//! Rust mechanism: RAII permits (Throttle), future cancellation (Timeout),
//! unwinding (Recoverer), atomics (RequestID) and typed extensions (WithValue).

use crate::{Handler, Middleware, Request, Response, body, middleware as mw, text};
use futures_util::FutureExt;
use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
    panic::AssertUnwindSafe,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

fn status(code: u16) -> Response {
    http::Response::builder().status(code).body(body("")).expect("valid status")
}

/// Logs method, path, status and latency after the response is produced.
pub fn logger() -> Middleware {
    mw(|next: Handler| {
        Handler::new(move |req: Request| {
            let start = Instant::now();
            let line = format!(
                "{}{} {}",
                get_req_id(&req).map(|id| format!("[{id}] ")).unwrap_or_default(),
                req.method(),
                req.uri().path()
            );
            let fut = next.call(req);
            async move {
                let res = fut.await;
                eprintln!("{line} -> {} in {:?}", res.status().as_u16(), start.elapsed());
                res
            }
        })
    })
}

/// Turns a panic inside the handler (or its future) into a 500.
pub fn recoverer() -> Middleware {
    mw(|next: Handler| {
        Handler::new(move |req: Request| {
            let next = next.clone();
            // Call inside the async block so a panic while *creating* the
            // future is caught too, not only one while polling it.
            AssertUnwindSafe(async move { next.call(req).await })
                .catch_unwind()
                .map(|result| match result {
                    Ok(res) => res,
                    Err(payload) => {
                        let msg = payload
                            .downcast_ref::<&str>()
                            .map(|s| s.to_string())
                            .or_else(|| payload.downcast_ref::<String>().cloned())
                            .unwrap_or_else(|| "non-string panic payload".into());
                        eprintln!("panic recovered: {msg}");
                        status(500)
                    }
                })
        })
    })
}

/// Request ID stored in the request's extensions.
#[derive(Clone, Debug)]
pub struct RequestId(pub String);

pub static REQUEST_ID_HEADER: &str = "x-request-id";

static PREFIX: LazyLock<String> = LazyLock::new(|| {
    // std has no RNG; RandomState is seeded randomly per process.
    let mut n = RandomState::new().build_hasher().finish();
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut s = String::new();
    for _ in 0..10 {
        s.push(ALPHABET[(n % 62) as usize] as char);
        n /= 62;
    }
    let host = std::env::var("HOSTNAME").unwrap_or_else(|_| "localhost".into());
    format!("{host}/{s}")
});
static REQ_ID: AtomicU64 = AtomicU64::new(0);

pub fn request_id() -> Middleware {
    mw(|next: Handler| {
        Handler::from_boxed(move |mut req: Request| {
            let id = match req.headers().get(REQUEST_ID_HEADER).and_then(|v| v.to_str().ok()) {
                Some(v) if !v.is_empty() => v.to_string(),
                _ => {
                    // Relaxed: only uniqueness matters, not ordering with other memory.
                    let n = REQ_ID.fetch_add(1, Ordering::Relaxed) + 1;
                    format!("{}-{n:06}", *PREFIX)
                }
            };
            req.extensions_mut().insert(RequestId(id));
            next.call(req)
        })
    })
}

pub fn get_req_id(req: &Request) -> Option<&str> {
    req.extensions().get::<RequestId>().map(|r| r.0.as_str())
}

/// Responds 504 after `limit`. Unlike Go, the handler's future is dropped at
/// that point, so its work stops at its next `.await`.
pub fn timeout(limit: Duration) -> Middleware {
    mw(move |next: Handler| {
        Handler::new(move |req: Request| {
            let fut = next.call(req);
            async move {
                match tokio::time::timeout(limit, fut).await {
                    Ok(res) => res,
                    Err(_) => status(504),
                }
            }
        })
    })
}

/// At most `limit` requests in flight; the rest get 429 at once.
pub fn throttle(limit: usize) -> Middleware {
    throttle_backlog(limit, 0, Duration::from_secs(60))
}

/// `limit` in flight, up to `backlog` more waiting for at most `wait`.
/// Permits are returned when dropped (RAII), the role `defer` plays in Go.
pub fn throttle_backlog(limit: usize, backlog: usize, wait: Duration) -> Middleware {
    assert!(limit > 0, "chi/middleware: Throttle expects limit > 0");
    let tokens = Arc::new(Semaphore::new(limit));
    let backlog_tokens = Arc::new(Semaphore::new(limit + backlog));
    mw(move |next: Handler| {
        let (tokens, backlog_tokens) = (tokens.clone(), backlog_tokens.clone());
        Handler::new(move |req: Request| {
            let next = next.clone();
            let (tokens, backlog_tokens) = (tokens.clone(), backlog_tokens.clone());
            async move {
                let Ok(_in_backlog) = backlog_tokens.try_acquire_owned() else {
                    return text(429, "Server capacity exceeded.");
                };
                let _running = match tokio::time::timeout(wait, tokens.acquire_owned()).await {
                    Ok(Ok(permit)) => permit,
                    _ => return text(429, "Timed out while waiting for a pending request to complete."),
                };
                next.call(req).await
            }
        })
    })
}

/// Puts a value in the request's extensions (chi's `WithValue`), keyed by
/// its type rather than by a context key.
pub fn with_value<T: Clone + Send + Sync + 'static>(value: T) -> Middleware {
    mw(move |next: Handler| {
        let value = value.clone();
        Handler::from_boxed(move |mut req: Request| {
            req.extensions_mut().insert(value.clone());
            next.call(req)
        })
    })
}
