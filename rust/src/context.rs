use crate::{Handler, Request, tree::Method};
use std::sync::Arc;

/// Parallel key/value vectors, as in chi: a handful of params is faster to
/// scan linearly than to hash. Keys are `Arc<str>` shared with the routing
/// tree, so recording a key is a reference-count increment, not a copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteParams {
    pub keys: Vec<Arc<str>>,
    pub values: Vec<String>,
}

impl RouteParams {
    pub fn add(&mut self, key: &str, value: impl Into<String>) {
        self.keys.push(Arc::from(key));
        self.values.push(value.into());
    }
}

/// context.go `Context`. Stored in `http::Extensions` instead of
/// `context.Context`, so lookup is a type-keyed map access rather than a walk
/// up a chain of context nodes.
#[derive(Clone, Default)]
pub struct RouteContext {
    /// Remaining path for the current (sub-)router. `None` means "use the URI",
    /// where Go uses the empty string as that sentinel.
    pub route_path: Option<String>,
    /// Params accumulated across the whole stack of routers.
    pub url_params: RouteParams,
    /// Where the current router's params start in `url_params`. chi keeps a
    /// second `routeParams` list and copies it over; a start index gives the
    /// same view without the copy.
    pub(crate) params_start: usize,
    /// Every pattern matched along the way, e.g. ["/admin/*", "/users/{id}"].
    pub route_patterns: Vec<Arc<str>>,
    /// A bitset instead of Go's `[]methodTyp`: union is one OR, and the Allow
    /// header comes out in a fixed order.
    pub(crate) methods_allowed: Method,
    pub(crate) method_not_allowed: bool,
    /// Whether the last match was a `mount` point (a node with a STUB endpoint).
    pub(crate) matched_mount: bool,
    /// Handlers a parent router hands down, so a sub-router without its own
    /// NotFound/MethodNotAllowed uses the parent's (chi copies them at Mount).
    pub(crate) inherited_not_found: Option<Handler>,
    pub(crate) inherited_method_not_allowed: Option<Handler>,
}

impl RouteContext {
    /// Last match wins, so a sub-router can shadow a parent's param name.
    pub fn url_param(&self, key: &str) -> Option<&str> {
        let i = self.url_params.keys.iter().rposition(|k| &**k == key)?;
        Some(self.url_params.values[i].as_str())
    }

    /// Keys matched by the current router (chi's `routeParams.Keys`).
    pub fn route_keys(&self) -> &[Arc<str>] {
        &self.url_params.keys[self.params_start.min(self.url_params.keys.len())..]
    }

    /// Values matched by the current router (chi's `routeParams.Values`).
    pub fn route_values(&self) -> &[String] {
        &self.url_params.values[self.params_start.min(self.url_params.values.len())..]
    }

    /// The full pattern across routers, e.g. "/admin/users/{id}".
    pub fn route_pattern(&self) -> String {
        let mut p = self.route_patterns.concat();
        while p.contains("/*/") {
            p = p.replace("/*/", "/");
        }
        if p != "/" {
            if let Some(s) = p.strip_suffix("//") {
                p = s.to_string();
            }
            if let Some(s) = p.strip_suffix('/') {
                p = s.to_string();
            }
        }
        p
    }
}

pub fn route_context(req: &Request) -> Option<&RouteContext> {
    req.extensions().get::<RouteContext>()
}

pub fn url_param<'a>(req: &'a Request, key: &str) -> Option<&'a str> {
    route_context(req)?.url_param(key)
}
