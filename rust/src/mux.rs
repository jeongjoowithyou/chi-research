//! mux.go: registration API, sub-routers and request dispatch.
//!
//! chi mutates one `*Mux` during setup and then serves from it. Here setup
//! happens on a [`Router`] (needs `&mut`), and [`Router::build`] freezes it
//! into a [`Mux`] that is `Clone + Send + Sync` and never mutated again. The
//! compiler, not a runtime check, rules out adding routes while serving.

use crate::{
    BoxFuture, Handler, IntoHandler, Middleware, Request, Response, body, chain,
    context::RouteContext,
    text,
    tree::{Method, Node},
};
use std::{borrow::Cow, future::Future, sync::Arc, sync::LazyLock};

/// Route registration shared by [`Router`] and [`Scope`] (chi's `Router`
/// interface without the serving half).
pub trait Routes {
    /// Registers `handler` for a method bitset at `pattern`.
    fn handle_method(&mut self, method: Method, pattern: &str, handler: Handler);

    /// Whether `pattern` is already routed (used to reject double mounts).
    fn pattern_exists(&self, pattern: &str) -> bool;

    /// All methods, or "METHOD /path" as in Go 1.22's ServeMux patterns.
    fn handle(&mut self, pattern: &str, h: impl IntoHandler) {
        if let Some((m, rest)) = pattern.split_once([' ', '\t']) {
            return self.method(m, rest.trim_start(), h);
        }
        self.handle_method(Method::ALL, pattern, h.into_handler());
    }

    fn method(&mut self, method: &str, pattern: &str, h: impl IntoHandler) {
        let m = Method::from_name(method)
            .unwrap_or_else(|| panic!("chi: '{method}' http method is not supported."));
        self.handle_method(m, pattern, h.into_handler());
    }

    fn get<F, Fut>(&mut self, pattern: &str, f: F)
    where
        F: Fn(Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        self.handle_method(Method::GET, pattern, Handler::new(f));
    }

    fn post<F, Fut>(&mut self, pattern: &str, f: F)
    where
        F: Fn(Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        self.handle_method(Method::POST, pattern, Handler::new(f));
    }

    fn put<F, Fut>(&mut self, pattern: &str, f: F)
    where
        F: Fn(Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        self.handle_method(Method::PUT, pattern, Handler::new(f));
    }

    fn patch<F, Fut>(&mut self, pattern: &str, f: F)
    where
        F: Fn(Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        self.handle_method(Method::PATCH, pattern, Handler::new(f));
    }

    fn delete<F, Fut>(&mut self, pattern: &str, f: F)
    where
        F: Fn(Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        self.handle_method(Method::DELETE, pattern, Handler::new(f));
    }

    /// Attaches another handler (usually a built [`Mux`]) at `pattern/*`.
    fn mount(&mut self, pattern: &str, h: impl IntoHandler) {
        mount(self, pattern, h.into_handler());
    }

    /// Builds a sub-router with `f` and mounts it, like chi's `Route`.
    fn route(&mut self, pattern: &str, f: impl FnOnce(&mut Router)) {
        let mut sub = Router::new();
        f(&mut sub);
        self.mount(pattern, sub.build());
    }
}

// --------------------------------------------------------------------- Router

/// The mutable, setup-time half of chi's `Mux`.
#[derive(Default)]
pub struct Router {
    tree: Node,
    middlewares: Vec<Middleware>,
    not_found: Option<Handler>,
    method_not_allowed: Option<Handler>,
    has_routes: bool,
}

impl Default for Node {
    fn default() -> Node {
        Node::root()
    }
}

impl Router {
    pub fn new() -> Router {
        Router::default()
    }

    /// chi's `Use`. Same rule as chi: all middlewares before the first route.
    pub fn middleware(&mut self, mw: Middleware) -> &mut Self {
        if self.has_routes {
            panic!("chi: all middlewares must be defined before routes on a mux");
        }
        self.middlewares.push(mw);
        self
    }

    pub fn not_found(&mut self, h: impl IntoHandler) {
        self.not_found = Some(h.into_handler());
    }

    pub fn method_not_allowed(&mut self, h: impl IntoHandler) {
        self.method_not_allowed = Some(h.into_handler());
    }

    /// Inline middlewares for the routes registered through the returned
    /// scope. The scope borrows the router, so it cannot outlive setup.
    pub fn with(&mut self, mws: impl IntoIterator<Item = Middleware>) -> Scope<'_> {
        Scope { router: self, middlewares: mws.into_iter().collect(), has_routes: false }
    }

    pub fn group(&mut self, f: impl FnOnce(&mut Scope<'_>)) {
        f(&mut self.with([]));
    }

    /// Debug dump of the routing tree.
    pub fn dump_tree(&self) -> String {
        self.tree.dump()
    }

    /// Freezes the router: folds the middleware stack around the tree lookup
    /// once (chi's `updateRouteHandler`) and shares everything behind `Arc`.
    pub fn build(self) -> Mux {
        let core = Arc::new(Core {
            tree: self.tree,
            not_found: self.not_found,
            method_not_allowed: self.method_not_allowed,
        });
        let route = Handler::new(move |req| route_http(core.clone(), req));
        Mux { handler: chain(&self.middlewares, route) }
    }
}

impl Routes for Router {
    fn handle_method(&mut self, method: Method, pattern: &str, handler: Handler) {
        if !pattern.starts_with('/') {
            panic!("chi: routing pattern must begin with '/' in '{pattern}'");
        }
        self.has_routes = true;
        self.tree.insert_route(method, pattern, handler);
    }

    fn pattern_exists(&self, pattern: &str) -> bool {
        self.tree.find_pattern(pattern)
    }
}

// ---------------------------------------------------------------------- Scope

/// chi's inline mux (`With`/`Group`): same tree, extra middlewares wrapped
/// around each endpoint registered through it.
pub struct Scope<'r> {
    router: &'r mut Router,
    middlewares: Vec<Middleware>,
    has_routes: bool,
}

impl Scope<'_> {
    pub fn middleware(&mut self, mw: Middleware) -> &mut Self {
        if self.has_routes {
            panic!("chi: all middlewares must be defined before routes on a mux");
        }
        self.middlewares.push(mw);
        self
    }

    pub fn with(&mut self, mws: impl IntoIterator<Item = Middleware>) -> Scope<'_> {
        let mut all = self.middlewares.clone();
        all.extend(mws);
        Scope { router: &mut *self.router, middlewares: all, has_routes: false }
    }

    pub fn group(&mut self, f: impl FnOnce(&mut Scope<'_>)) {
        f(&mut self.with([]));
    }
}

impl Routes for Scope<'_> {
    fn handle_method(&mut self, method: Method, pattern: &str, handler: Handler) {
        self.has_routes = true;
        let h = chain(&self.middlewares, handler);
        self.router.handle_method(method, pattern, h);
    }

    fn pattern_exists(&self, pattern: &str) -> bool {
        self.router.pattern_exists(pattern)
    }
}

// ---------------------------------------------------------------------- Mount

fn mount<R: Routes + ?Sized>(r: &mut R, pattern: &str, handler: Handler) {
    if r.pattern_exists(&format!("{pattern}*")) || r.pattern_exists(&format!("{pattern}/*")) {
        panic!("chi: attempting to Mount() a handler on an existing path, '{pattern}'");
    }

    let mount_handler = Handler::from_boxed(move |mut req: Request| {
        if let Some(rctx) = req.extensions_mut().get_mut::<RouteContext>() {
            // Shift the path past this router, then blank the "*" param that
            // connected it, as mux.go's mountHandler does.
            rctx.route_path = Some(next_route_path(rctx));
            if rctx.url_params.keys.last().map(|k| &**k) == Some("*") {
                if let Some(v) = rctx.url_params.values.last_mut() {
                    v.clear();
                }
            }
        }
        handler.call(req)
    });

    let stub = Method::ALL | Method::STUB;
    let mut p = pattern.to_string();
    if !p.ends_with('/') {
        r.handle_method(stub, &p, mount_handler.clone());
        r.handle_method(stub, &format!("{p}/"), mount_handler.clone());
        p.push('/');
    }
    r.handle_method(stub, &format!("{p}*"), mount_handler);
}

fn next_route_path(rctx: &RouteContext) -> String {
    let (keys, vals) = (rctx.route_keys(), rctx.route_values());
    match keys.len() {
        n if n > 0 && &*keys[n - 1] == "*" && vals.len() >= n => format!("/{}", vals[n - 1]),
        _ => "/".to_string(),
    }
}

// ------------------------------------------------------------------------ Mux

/// A built router: cheap to clone, safe to share across threads.
#[derive(Clone)]
pub struct Mux {
    handler: Handler,
}

struct Core {
    tree: Node,
    not_found: Option<Handler>,
    method_not_allowed: Option<Handler>,
}

impl Mux {
    /// chi's `ServeHTTP`. A top-level call attaches a fresh [`RouteContext`];
    /// a mounted sub-router finds its parent's and keeps using it.
    pub fn serve(&self, mut req: Request) -> BoxFuture {
        if req.extensions().get::<RouteContext>().is_none() {
            req.extensions_mut().insert(RouteContext::default());
        }
        self.handler.call(req)
    }
}

impl IntoHandler for Mux {
    fn into_handler(self) -> Handler {
        Handler::from_boxed(move |req| self.serve(req))
    }
}

async fn route_http(core: Arc<Core>, req: Request) -> Response {
    // Split the request so the URI and the extensions can be borrowed at once.
    let (mut parts, body) = req.into_parts();
    let method = Method::from_request(parts.method.as_str());
    let rctx = parts
        .extensions
        .get_mut::<RouteContext>()
        .expect("RouteContext missing: serve requests through Mux::serve");

    // Borrow the path instead of copying it: the sub-router path is taken out
    // of the context for the lookup and put back afterwards; the URI path is
    // a disjoint field of `parts`, so it can be borrowed next to `rctx`.
    let owned = rctx.route_path.take();
    let uri_path: Cow<str>;
    let path: &str = match owned.as_deref() {
        Some(p) if !p.is_empty() => p,
        _ => {
            uri_path = go_route_path(parts.uri.path());
            if uri_path.is_empty() { "/" } else { &uri_path }
        }
    };

    let target = match method {
        None => core.method_not_allowed_handler(rctx),
        Some(m) => match core.tree.find_route(rctx, m, path) {
            Some(h) if rctx.matched_mount => {
                // Hand our handlers to a mounted sub-router, as chi's Mount does.
                if let Some(nf) = &core.not_found {
                    rctx.inherited_not_found = Some(nf.clone());
                }
                if let Some(mna) = &core.method_not_allowed {
                    rctx.inherited_method_not_allowed = Some(mna.clone());
                }
                h
            }
            Some(h) => h,
            None if rctx.method_not_allowed => core.method_not_allowed_handler(rctx),
            None => core.not_found_handler(rctx),
        },
    };
    rctx.route_path = owned;
    target.call(Request::from_parts(parts, body)).await
}

/// The path chi routes on. Go's `r.URL.Path` is the *decoded* path, and
/// `r.URL.RawPath` is kept (and preferred by chi) only when re-encoding the
/// decoded path would not reproduce the original, as with "%2F". The `http`
/// crate only has the raw form, so decode here and fall back exactly when Go
/// would. Invalid escapes or non-UTF-8 bytes also fall back to the raw form.
pub(crate) fn go_route_path(raw: &str) -> Cow<'_, str> {
    if !raw.contains('%') {
        return Cow::Borrowed(raw);
    }
    let Some(decoded) = percent_decode(raw) else {
        return Cow::Borrowed(raw);
    };
    if escape_path(&decoded) == raw { Cow::Owned(decoded) } else { Cow::Borrowed(raw) }
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Go's `url.PathEscape`-style escaping for a whole path (`encodePath` mode).
fn escape_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b'$' | b'&' | b'+' | b',' | b'/' | b':' | b';' | b'=' | b'@' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

static DEFAULT_NOT_FOUND: LazyLock<Handler> =
    LazyLock::new(|| Handler::new(|_| async { text(404, "404 page not found\n") }));

impl Core {
    fn not_found_handler(&self, rctx: &RouteContext) -> Handler {
        self.not_found
            .clone()
            .or_else(|| rctx.inherited_not_found.clone())
            .unwrap_or_else(|| DEFAULT_NOT_FOUND.clone())
    }

    fn method_not_allowed_handler(&self, rctx: &RouteContext) -> Handler {
        if let Some(h) = self.method_not_allowed.clone().or_else(|| rctx.inherited_method_not_allowed.clone()) {
            return h;
        }
        // RFC 9110 15.5.6: a 405 must list the allowed methods.
        let allowed = rctx.methods_allowed;
        Handler::new(move |_| async move {
            let mut res = http::Response::builder().status(405);
            for name in allowed.names() {
                res = res.header(http::header::ALLOW, name);
            }
            res.body(body("")).expect("valid response")
        })
    }
}
