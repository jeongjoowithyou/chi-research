//! chi-rs: a study port of go-chi/chi's routing core (radix tree, middleware
//! chain, sub-router mounting) to Rust on top of the `http` and `hyper` crates.
//!
//! Go → Rust mapping in one place:
//! - `http.Handler`              → [`Handler`]: `Arc<dyn Fn(Request) -> BoxFuture>`
//! - `func(http.Handler) http.Handler` → [`Middleware`]
//! - `context.WithValue(RouteCtxKey)`  → `http::Extensions` holding [`RouteContext`]
//! - `*Mux` (mutable during setup)     → [`Router`] builder, then an immutable [`Mux`]

mod context;
pub mod middleware;
mod mux;
mod tree;

pub use context::{RouteContext, RouteParams, route_context, url_param};
pub use mux::{Mux, Router, Routes, Scope};
pub use tree::Method;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use std::{convert::Infallible, future::Future, pin::Pin, sync::Arc};

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
/// Request and response body: any `http_body::Body` of `Bytes`, type-erased.
pub type Body = UnsyncBoxBody<Bytes, BoxError>;
pub type Request = http::Request<Body>;
pub type Response = http::Response<Body>;
pub type BoxFuture = Pin<Box<dyn Future<Output = Response> + Send>>;

/// A cloneable, shareable request handler: the Rust counterpart of `http.Handler`.
#[derive(Clone)]
pub struct Handler(Arc<dyn Fn(Request) -> BoxFuture + Send + Sync>);

impl Handler {
    pub fn new<F, Fut>(f: F) -> Self
    where
        F: Fn(Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        Handler(Arc::new(move |req| Box::pin(f(req))))
    }

    /// For closures that already return a [`BoxFuture`] (e.g. `next.call(req)`):
    /// avoids boxing the boxed future a second time.
    pub fn from_boxed<F>(f: F) -> Self
    where
        F: Fn(Request) -> BoxFuture + Send + Sync + 'static,
    {
        Handler(Arc::new(f))
    }

    pub fn call(&self, req: Request) -> BoxFuture {
        (self.0)(req)
    }

    /// Identity comparison, used by tests the way chi compares handler values.
    pub fn ptr_eq(&self, other: &Handler) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Anything that can serve requests: closures, [`Handler`]s and built [`Mux`]es.
pub trait IntoHandler {
    fn into_handler(self) -> Handler;
}

impl IntoHandler for Handler {
    fn into_handler(self) -> Handler {
        self
    }
}

impl<F, Fut> IntoHandler for F
where
    F: Fn(Request) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Response> + Send + 'static,
{
    fn into_handler(self) -> Handler {
        Handler::new(self)
    }
}

/// `func(http.Handler) http.Handler`.
pub type Middleware = Arc<dyn Fn(Handler) -> Handler + Send + Sync>;

pub fn middleware<F>(f: F) -> Middleware
where
    F: Fn(Handler) -> Handler + Send + Sync + 'static,
{
    Arc::new(f)
}

/// chain.go: the first middleware becomes the outermost layer.
pub fn chain(middlewares: &[Middleware], endpoint: Handler) -> Handler {
    middlewares.iter().rev().fold(endpoint, |h, mw| mw(h))
}

pub fn body(data: impl Into<Bytes>) -> Body {
    Full::new(data.into())
        .map_err(|never: Infallible| -> BoxError { match never {} })
        .boxed_unsync()
}

pub fn text(status: u16, data: impl Into<Bytes>) -> Response {
    http::Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(body(data))
        .expect("valid status code")
}

/// Adapt a hyper request (streaming `Incoming` body) to this crate's [`Request`].
pub fn from_hyper(req: http::Request<hyper::body::Incoming>) -> Request {
    req.map(|b| b.map_err(|e| -> BoxError { Box::new(e) }).boxed_unsync())
}

/// chi's BenchmarkTreeGet, exposed for `examples/bench.rs` (the tree is
/// crate-private). Returns the average nanoseconds per lookup.
#[doc(hidden)]
pub fn bench_tree_get(iters: u32) -> f64 {
    let h = Handler::new(|_| async { text(200, "") });
    let mut tr = tree::Node::root();
    for p in ["/", "/ping", "/pingall", "/ping/{id}", "/ping/{id}/woop", "/ping/{id}/{opt}", "/pinggggg", "/hello"] {
        tr.insert_route(Method::GET, p, h.clone());
    }
    let mut rctx = RouteContext::default();
    let t = std::time::Instant::now();
    for _ in 0..iters {
        rctx.url_params.keys.clear();
        rctx.url_params.values.clear();
        rctx.route_patterns.clear();
        std::hint::black_box(tr.find_route(&mut rctx, Method::GET, std::hint::black_box("/ping/123/456")));
    }
    t.elapsed().as_nanos() as f64 / iters as f64
}
