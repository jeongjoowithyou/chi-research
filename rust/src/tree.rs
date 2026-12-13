//! tree.go: radix tree with static, regexp, param and catch-all nodes.
//!
//! Children are owned (`Vec<Node>`), not pointers, so splitting a node moves
//! it with `std::mem::replace` instead of rewiring parent pointers.

use crate::{Handler, context::RouteContext};
use regex::Regex;
use std::collections::BTreeMap;
use std::ops::BitOr;
use std::sync::Arc;

/// HTTP method bitset (tree.go `methodTyp`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Method(u16);

impl Method {
    pub const NONE: Method = Method(0);
    pub const STUB: Method = Method(1 << 0);
    pub const CONNECT: Method = Method(1 << 1);
    pub const DELETE: Method = Method(1 << 2);
    pub const GET: Method = Method(1 << 3);
    pub const HEAD: Method = Method(1 << 4);
    pub const OPTIONS: Method = Method(1 << 5);
    pub const PATCH: Method = Method(1 << 6);
    pub const POST: Method = Method(1 << 7);
    pub const PUT: Method = Method(1 << 8);
    pub const QUERY: Method = Method(1 << 9);
    pub const TRACE: Method = Method(1 << 10);
    pub const ALL: Method = Method(0b111_1111_1110);

    const NAMED: [(Method, &'static str); 10] = [
        (Method::CONNECT, "CONNECT"),
        (Method::DELETE, "DELETE"),
        (Method::GET, "GET"),
        (Method::HEAD, "HEAD"),
        (Method::OPTIONS, "OPTIONS"),
        (Method::PATCH, "PATCH"),
        (Method::POST, "POST"),
        (Method::PUT, "PUT"),
        (Method::QUERY, "QUERY"),
        (Method::TRACE, "TRACE"),
    ];

    /// Exact, case-sensitive lookup for a request's method. chi's
    /// `methodMap[r.Method]` is case-sensitive too, so "get" gets a 405.
    pub fn from_request(name: &str) -> Option<Method> {
        Self::NAMED.iter().find(|(_, n)| *n == name).map(|(m, _)| *m)
    }

    /// Case-insensitive lookup for registration, like chi's `strings.ToUpper`.
    pub fn from_name(name: &str) -> Option<Method> {
        Self::NAMED
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(name))
            .map(|(m, _)| *m)
    }

    pub fn contains(self, other: Method) -> bool {
        self.0 & other.0 == other.0
    }

    /// Names of the single methods in this set, in a fixed order.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        Self::NAMED
            .into_iter()
            .filter(move |(m, _)| self.contains(*m))
            .map(|(_, n)| n)
    }
}

impl BitOr for Method {
    type Output = Method;
    fn bitor(self, rhs: Method) -> Method {
        Method(self.0 | rhs.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum NodeTyp {
    Static = 0,   // /home
    Regexp = 1,   // /{id:[0-9]+}
    Param = 2,    // /{user}
    CatchAll = 3, // /api/v1/*
}

pub(crate) struct Endpoint {
    pub handler: Handler,
    pub pattern: Arc<str>,
    pub param_keys: Vec<Arc<str>>,
}

pub(crate) struct Node {
    pub typ: NodeTyp,
    /// First character of the prefix. chi uses the first *byte*; a char keeps
    /// every split on a UTF-8 boundary, which a Rust `String` requires.
    pub label: char,
    pub tail: u8,
    pub prefix: String,
    pub rex: Option<Regex>,
    /// BTreeMap rather than HashMap: iteration order is defined, so the
    /// Allow header and debug output never depend on hash seeds.
    pub endpoints: BTreeMap<Method, Endpoint>,
    pub children: [Vec<Node>; 4],
}

impl Node {
    pub fn root() -> Node {
        Node::new(NodeTyp::Static, '\0', 0, String::new())
    }

    fn new(typ: NodeTyp, label: char, tail: u8, prefix: String) -> Node {
        Node {
            typ,
            label,
            tail,
            prefix,
            rex: None,
            endpoints: BTreeMap::new(),
            children: Default::default(),
        }
    }

    fn new_static(prefix: &str) -> Node {
        Node::new(NodeTyp::Static, first_char(prefix), 0, prefix.to_string())
    }

    pub fn is_leaf(&self) -> bool {
        !self.endpoints.is_empty()
    }

    // ---------------------------------------------------------------- insert

    pub fn insert_route(&mut self, method: Method, pattern: &str, handler: Handler) {
        let keys = pat_param_keys(pattern);
        self.insert(pattern).set_endpoint(method, handler, pattern, keys);
    }

    /// Walks/creates nodes for `search` and returns the node where it ends.
    fn insert(&mut self, search: &str) -> &mut Node {
        if search.is_empty() {
            return self;
        }
        let label = first_char(search);
        let seg = if label == '{' || label == '*' {
            pat_next_segment(search)
        } else {
            Segment::static_all(search)
        };
        let group = seg.typ as usize;
        let found = self.children[group].iter().position(|n| {
            n.label == label
                && n.tail == seg.tail
                && (seg.typ != NodeTyp::Regexp || n.prefix == seg.rexpat)
        });

        let Some(i) = found else {
            return self.add_child(Node::chain(search));
        };

        if seg.typ != NodeTyp::Static {
            // The param segment is already in the tree: skip past it.
            return self.children[group][i].insert(&search[seg.end..]);
        }

        let common = longest_prefix(search, &self.children[group][i].prefix);
        if common == self.children[group][i].prefix.len() {
            return self.children[group][i].insert(&search[common..]);
        }

        // Split: the shared part becomes a new parent of the old node.
        let mid = Node::new_static(&search[..common]);
        let mut old = std::mem::replace(&mut self.children[group][i], mid);
        old.prefix = old.prefix[common..].to_string();
        old.label = first_char(&old.prefix);
        let mid = &mut self.children[group][i];
        mid.children[NodeTyp::Static as usize].push(old);

        let rest = &search[common..];
        if rest.is_empty() {
            return mid;
        }
        mid.add_child(Node::chain(rest))
    }

    /// Builds the chain of nodes for a fresh `search`: static text, then a
    /// param, then static text again, and so on.
    fn chain(search: &str) -> Node {
        let seg = pat_next_segment(search);
        if seg.typ == NodeTyp::Static {
            return Node::new_static(search);
        }
        if seg.start > 0 {
            let mut n = Node::new_static(&search[..seg.start]);
            n.add_child(Node::chain(&search[seg.start..]));
            return n;
        }
        let mut n = Node::new(seg.typ, first_char(search), seg.tail, String::new());
        if seg.typ == NodeTyp::Regexp {
            n.rex = Some(Regex::new(&seg.rexpat).unwrap_or_else(|_| {
                panic!("chi: invalid regexp pattern '{}' in route param", seg.rexpat)
            }));
            n.prefix = seg.rexpat;
        } else {
            n.prefix = search[..seg.end].to_string();
        }
        if seg.typ != NodeTyp::CatchAll && seg.end < search.len() {
            n.add_child(Node::chain(&search[seg.end..]));
        }
        n
    }

    /// Adds `child`, keeps the group sorted, and returns the end of its chain.
    fn add_child(&mut self, child: Node) -> &mut Node {
        let group = child.typ as usize;
        let key = (child.label, child.tail, child.prefix.clone());
        self.children[group].push(child);
        sort_nodes(&mut self.children[group]);
        let i = self.children[group]
            .iter()
            .position(|n| (n.label, n.tail, &n.prefix) == (key.0, key.1, &key.2))
            .expect("child just inserted");
        self.children[group][i].chain_end()
    }

    fn chain_end(&mut self) -> &mut Node {
        if self.children.iter().any(|g| !g.is_empty()) {
            let next = self.children.iter_mut().find_map(|g| g.first_mut());
            next.expect("checked non-empty").chain_end()
        } else {
            self
        }
    }

    fn set_endpoint(&mut self, method: Method, handler: Handler, pattern: &str, keys: Vec<String>) {
        let pattern: Arc<str> = Arc::from(pattern);
        let keys: Vec<Arc<str>> = keys.into_iter().map(Arc::from).collect();
        let ep = |h: &Handler| Endpoint {
            handler: h.clone(),
            pattern: pattern.clone(),
            param_keys: keys.clone(),
        };
        if method.contains(Method::STUB) {
            self.endpoints.insert(
                Method::STUB,
                Endpoint { handler: handler.clone(), pattern: Arc::from(""), param_keys: vec![] },
            );
        }
        if method.contains(Method::ALL) {
            self.endpoints.insert(Method::ALL, ep(&handler));
            for (m, _) in Method::NAMED {
                self.endpoints.insert(m, ep(&handler));
            }
        } else {
            self.endpoints.insert(method, ep(&handler));
        }
    }

    // ------------------------------------------------------------------ find

    /// tree.go `FindRoute`. Params are pushed straight onto the request-wide
    /// list; `params_start` marks where this router's share begins.
    pub fn find_route(&self, rctx: &mut RouteContext, method: Method, path: &str) -> Option<Handler> {
        let start = rctx.url_params.values.len();
        rctx.params_start = start;
        rctx.matched_mount = false;

        let Some(node) = self.find(rctx, method, path) else {
            rctx.url_params.keys.truncate(start);
            rctx.url_params.values.truncate(start);
            return None;
        };
        let ep = node.endpoints.get(&method)?;
        rctx.matched_mount = node.endpoints.contains_key(&Method::STUB);
        if !ep.pattern.is_empty() {
            rctx.route_patterns.push(ep.pattern.clone());
        }
        Some(ep.handler.clone())
    }

    /// Depth-first search over the four child groups, backtracking param values.
    fn find<'a>(&'a self, rctx: &mut RouteContext, method: Method, search: &str) -> Option<&'a Node> {
        for (t, nds) in self.children.iter().enumerate() {
            if nds.is_empty() {
                continue;
            }
            let label = first_char(search);
            let mut xsearch = search;
            let xn: &Node;

            if t == NodeTyp::Static as usize {
                match find_edge(nds, label) {
                    Some(n) if xsearch.starts_with(&n.prefix) => {
                        xsearch = &xsearch[n.prefix.len()..];
                        xn = n;
                    }
                    _ => continue,
                }
            } else if t == NodeTyp::CatchAll as usize {
                rctx.url_params.values.push(search.to_string());
                xn = &nds[0];
                xsearch = "";
            } else {
                // Param or regexp group: an empty value never matches.
                if xsearch.is_empty() {
                    continue;
                }
                let is_regexp = t == NodeTyp::Regexp as usize;
                let mut last = &nds[0];
                for n in nds {
                    last = n;
                    let p = match xsearch.bytes().position(|b| b == n.tail) {
                        Some(0) if is_regexp => continue,
                        Some(p) => p,
                        None if n.tail == b'/' => xsearch.len(),
                        None => continue,
                    };
                    let value = &xsearch[..p];
                    if value.contains('/') {
                        continue; // never match across path segments
                    }
                    if let Some(rx) = &n.rex {
                        if !rx.is_match(value) {
                            continue;
                        }
                    }
                    let prevlen = rctx.url_params.values.len();
                    rctx.url_params.values.push(value.to_string());
                    xsearch = &xsearch[p..];

                    if xsearch.is_empty() && n.leaf_match(rctx, method) {
                        return Some(n);
                    }
                    if let Some(fin) = n.find(rctx, method, xsearch) {
                        return Some(fin);
                    }
                    rctx.url_params.values.truncate(prevlen);
                    xsearch = search;
                }
                // As in chi: retry the last node's children with an empty value.
                // This is what lets "//test" match "/{param:[0-9]*}/test".
                rctx.url_params.values.push(String::new());
                xn = last;
            }

            if xsearch.is_empty() && xn.leaf_match(rctx, method) {
                return Some(xn);
            }
            if let Some(fin) = xn.find(rctx, method, xsearch) {
                return Some(fin);
            }
            if xn.typ > NodeTyp::Static {
                rctx.url_params.values.pop();
            }
        }
        None
    }

    /// True if this node serves `method`. Otherwise, if it is a leaf, records
    /// the methods it does serve so a 405 can list them.
    fn leaf_match(&self, rctx: &mut RouteContext, method: Method) -> bool {
        if !self.is_leaf() {
            return false;
        }
        if let Some(ep) = self.endpoints.get(&method) {
            rctx.url_params.keys.extend(ep.param_keys.iter().cloned());
            return true;
        }
        for m in self.endpoints.keys() {
            if *m != Method::ALL && *m != Method::STUB {
                rctx.methods_allowed = rctx.methods_allowed | *m;
            }
        }
        rctx.method_not_allowed = true;
        false
    }

    /// tree.go `findPattern`: is this exact pattern already routed?
    pub fn find_pattern(&self, pattern: &str) -> bool {
        if pattern.is_empty() {
            return false;
        }
        let first = first_char(pattern);
        for nds in &self.children {
            if nds.is_empty() {
                continue;
            }
            let n = if nds[0].typ == NodeTyp::CatchAll {
                &nds[0]
            } else {
                match find_edge(nds, first) {
                    Some(n) => n,
                    None => continue,
                }
            };
            let idx = match n.typ {
                NodeTyp::Static => {
                    let i = longest_prefix(pattern, &n.prefix);
                    if i < n.prefix.len() {
                        continue;
                    }
                    i
                }
                NodeTyp::Param | NodeTyp::Regexp => pattern.find('}').map_or(0, |i| i + 1),
                NodeTyp::CatchAll => longest_prefix(pattern, "*"),
            };
            let rest = &pattern[idx..];
            if rest.is_empty() {
                return true;
            }
            return n.find_pattern(rest);
        }
        false
    }

    /// Debug view of the tree, one node per line.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        self.dump_into(&mut out, 0);
        out
    }

    fn dump_into(&self, out: &mut String, depth: usize) {
        for group in &self.children {
            for n in group {
                let methods: Vec<&str> = n
                    .endpoints
                    .keys()
                    .copied()
                    .fold(Method::NONE, |a, m| if m == Method::ALL { a } else { a | m })
                    .names()
                    .collect();
                out.push_str(&format!(
                    "{}{} [{:?}]{}\n",
                    "  ".repeat(depth),
                    n.prefix,
                    n.typ,
                    if methods.is_empty() { String::new() } else { format!(" {}", methods.join(",")) }
                ));
                n.dump_into(out, depth + 1);
            }
        }
    }
}

/// Binary search by first character (children are kept sorted by label).
fn find_edge(nds: &[Node], label: char) -> Option<&Node> {
    nds.binary_search_by_key(&label, |n| n.label).ok().map(|i| &nds[i])
}

/// Sort by label (stable, like Go's insertion sort for short slices), then
/// move a param node whose tail is '/' to the end so it is tried last.
fn sort_nodes(nds: &mut [Node]) {
    nds.sort_by_key(|n| n.label);
    if let Some(i) = nds.iter().rposition(|n| n.typ > NodeTyp::Static && n.tail == b'/') {
        let last = nds.len() - 1;
        nds.swap(i, last);
    }
}

fn first_char(s: &str) -> char {
    s.chars().next().unwrap_or('\0')
}

/// Length in bytes of the common prefix, backed off to a char boundary so
/// that both halves of a split stay valid UTF-8 ("/é" and "/è" share the
/// byte 0xC3 but no character).
fn longest_prefix(a: &str, b: &str) -> usize {
    let mut i = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub(crate) struct Segment {
    pub typ: NodeTyp,
    pub key: String,
    pub rexpat: String,
    pub tail: u8,
    pub start: usize,
    pub end: usize,
}

impl Segment {
    fn static_all(s: &str) -> Segment {
        Segment { typ: NodeTyp::Static, key: String::new(), rexpat: String::new(), tail: 0, start: 0, end: s.len() }
    }
}

/// tree.go `patNextSegment`, returning a struct instead of six values.
pub(crate) fn pat_next_segment(pattern: &str) -> Segment {
    let ps = pattern.find('{');
    let ws = pattern.find('*');
    if ps.is_none() && ws.is_none() {
        return Segment::static_all(pattern);
    }
    if let (Some(ps), Some(ws)) = (ps, ws) {
        if ws < ps {
            panic!("chi: wildcard '*' must be the last pattern in a route, otherwise use a '{{param}}'");
        }
    }

    if let Some(ps) = ps {
        // Find the matching '}' counting nested braces, as in "{id:\d{3}}".
        let mut depth = 0;
        let mut pe = ps;
        for (i, c) in pattern[ps..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        pe = ps + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        if pe == ps {
            panic!("chi: route param closing delimiter '}}' is missing");
        }
        let inner = &pattern[ps + 1..pe];
        let pe = pe + 1;
        let tail = pattern.as_bytes().get(pe).copied().unwrap_or(b'/');
        let (key, rexpat, is_regexp) = match inner.split_once(':') {
            Some((k, r)) => (k, r.to_string(), true),
            None => (inner, String::new(), false),
        };
        let mut rexpat = rexpat;
        if !rexpat.is_empty() {
            if !rexpat.starts_with('^') {
                rexpat.insert(0, '^');
            }
            if !rexpat.ends_with('$') {
                rexpat.push('$');
            }
        }
        let typ = if is_regexp { NodeTyp::Regexp } else { NodeTyp::Param };
        return Segment { typ, key: key.to_string(), rexpat, tail, start: ps, end: pe };
    }

    let ws = ws.expect("checked above");
    if ws < pattern.len() - 1 {
        panic!("chi: wildcard '*' must be the last value in a route. trim trailing text or use a '{{param}}' instead");
    }
    Segment { typ: NodeTyp::CatchAll, key: "*".into(), rexpat: String::new(), tail: 0, start: ws, end: pattern.len() }
}

pub(crate) fn pat_param_keys(pattern: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let mut pat = pattern;
    loop {
        let seg = pat_next_segment(pat);
        if seg.typ == NodeTyp::Static {
            return keys;
        }
        if keys.contains(&seg.key) {
            panic!("chi: routing pattern '{pattern}' contains duplicate param key, '{}'", seg.key);
        }
        keys.push(seg.key);
        pat = &pat[seg.end..];
    }
}

#[cfg(test)]
mod tests;
