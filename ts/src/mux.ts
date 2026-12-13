// mux.go. Kept close to the Go shape: a mutable Mux, inline muxes from
// with()/group() sharing the parent's tree, mount() via a catch-all node.

import { RouteContext, attachContext, routeContext } from "./context.ts";
import { type Handler, type Middleware, chain } from "./types.ts";
import {
  Node, mALL, mCONNECT, mDELETE, mGET, mHEAD, mOPTIONS, mPATCH, mPOST, mPUT, mQUERY, mSTUB, mTRACE,
  methodMap, reverseMethodMap,
} from "./tree.ts";

export class Mux {
  private handler: Handler | null = null;
  private tree: Node;
  private middlewares: Middleware[];
  private parent: Mux | null;
  private inline: boolean;
  private notFoundHandler: Handler | null;
  private methodNotAllowedHandler: Handler | null;

  constructor(opts: Partial<{
    tree: Node; middlewares: Middleware[]; parent: Mux; inline: boolean;
    notFound: Handler | null; methodNotAllowed: Handler | null;
  }> = {}) {
    this.tree = opts.tree ?? new Node();
    this.middlewares = opts.middlewares ?? [];
    this.parent = opts.parent ?? null;
    this.inline = opts.inline ?? false;
    this.notFoundHandler = opts.notFound ?? null;
    this.methodNotAllowedHandler = opts.methodNotAllowed ?? null;
  }

  /**
   * ServeHTTP. An arrow-function property, so it can be passed around
   * unbound: Bun.serve({ fetch: mux.fetch }).
   */
  fetch = (req: Request): Response | Promise<Response> => {
    if (this.handler === null) return this.notFound_()(req);
    if (routeContext(req) !== undefined) return this.handler(req); // mounted sub-router
    attachContext(req, new RouteContext());
    return this.handler(req);
  };

  use(...middlewares: Middleware[]): this {
    if (this.handler !== null) throw new Error("chi: all middlewares must be defined before routes on a mux");
    this.middlewares.push(...middlewares);
    return this;
  }

  handle(pattern: string, handler: Handler): void {
    const m = /^(\S+)[ \t]+(.*)$/.exec(pattern);
    if (m) return this.method(m[1], m[2], handler);
    this.handle_(mALL, pattern, handler);
  }

  method(method: string, pattern: string, handler: Handler): void {
    const m = methodMap.get(method.toUpperCase());
    if (m === undefined) throw new Error(`chi: '${method}' http method is not supported.`);
    this.handle_(m, pattern, handler);
  }

  connect(p: string, h: Handler) { this.handle_(mCONNECT, p, h); }
  delete(p: string, h: Handler) { this.handle_(mDELETE, p, h); }
  get(p: string, h: Handler) { this.handle_(mGET, p, h); }
  head(p: string, h: Handler) { this.handle_(mHEAD, p, h); }
  options(p: string, h: Handler) { this.handle_(mOPTIONS, p, h); }
  patch(p: string, h: Handler) { this.handle_(mPATCH, p, h); }
  post(p: string, h: Handler) { this.handle_(mPOST, p, h); }
  put(p: string, h: Handler) { this.handle_(mPUT, p, h); }
  query(p: string, h: Handler) { this.handle_(mQUERY, p, h); }
  trace(p: string, h: Handler) { this.handle_(mTRACE, p, h); }

  notFound(h: Handler): void {
    let m: Mux = this;
    let hFn = h;
    if (this.inline && this.parent) {
      m = this.parent;
      hFn = chain(this.middlewares, h);
    }
    m.notFoundHandler = hFn;
    for (const sub of m.subMuxes()) if (sub.notFoundHandler === null) sub.notFound(hFn);
  }

  methodNotAllowed(h: Handler): void {
    let m: Mux = this;
    let hFn = h;
    if (this.inline && this.parent) {
      m = this.parent;
      hFn = chain(this.middlewares, h);
    }
    m.methodNotAllowedHandler = hFn;
    for (const sub of m.subMuxes()) if (sub.methodNotAllowedHandler === null) sub.methodNotAllowed(hFn);
  }

  with(...middlewares: Middleware[]): Mux {
    if (!this.inline && this.handler === null) this.updateRouteHandler();
    const mws = this.inline ? [...this.middlewares, ...middlewares] : [...middlewares];
    return new Mux({
      tree: this.tree, middlewares: mws, parent: this, inline: true,
      notFound: this.notFoundHandler, methodNotAllowed: this.methodNotAllowedHandler,
    });
  }

  group(fn: (r: Mux) => void): Mux {
    const im = this.with();
    fn(im);
    return im;
  }

  route(pattern: string, fn: (r: Mux) => void): Mux {
    const sub = new Mux();
    fn(sub);
    this.mount(pattern, sub);
    return sub;
  }

  mount(pattern: string, handler: Mux | Handler): void {
    if (this.tree.findPattern(pattern + "*") || this.tree.findPattern(pattern + "/*")) {
      throw new Error(`chi: attempting to Mount() a handler on an existing path, '${pattern}'`);
    }
    if (handler instanceof Mux) {
      if (handler.tree === this.tree) throw new Error(`chi: attempting to Mount() a router onto itself on '${pattern}'`);
      if (handler.notFoundHandler === null && this.notFoundHandler !== null) handler.notFound(this.notFoundHandler);
      if (handler.methodNotAllowedHandler === null && this.methodNotAllowedHandler !== null) {
        handler.methodNotAllowed(this.methodNotAllowedHandler);
      }
    }
    const target: Handler = handler instanceof Mux ? handler.fetch : handler;

    const mountHandler: Handler = (req) => {
      const rctx = routeContext(req)!;
      rctx.routePath = nextRoutePath(rctx);
      const n = rctx.urlParams.keys.length - 1;
      if (n >= 0 && rctx.urlParams.keys[n] === "*" && rctx.urlParams.values.length > n) rctx.urlParams.values[n] = "";
      return target(req);
    };

    let p = pattern;
    if (p === "" || !p.endsWith("/")) {
      this.handle_(mALL | mSTUB, p, mountHandler);
      this.handle_(mALL | mSTUB, p + "/", mountHandler);
      p += "/";
    }
    const node = this.handle_(mALL | (handler instanceof Mux ? mSTUB : 0), p + "*", mountHandler);
    if (handler instanceof Mux) node.subroutes = handler;
  }

  /**
   * Mounted sub-routers, found by walking the shared tree (chi's
   * updateSubRoutes), so muxes mounted through nested with()/group()
   * scopes are reached too.
   */
  private *subMuxes(): Generator<Mux> {
    for (const n of this.tree.walk()) if (n.subroutes instanceof Mux) yield n.subroutes;
  }

  /** Debug listing of every routed pattern. */
  routes(): string[] {
    const out = new Set<string>();
    for (const n of this.tree.walk()) for (const e of n.endpoints?.values() ?? []) if (e.pattern) out.add(e.pattern);
    return [...out];
  }

  private handle_(method: number, pattern: string, handler: Handler): Node {
    if (pattern.length === 0 || pattern[0] !== "/") {
      throw new Error(`chi: routing pattern must begin with '/' in '${pattern}'`);
    }
    if (!this.inline && this.handler === null) this.updateRouteHandler();
    let h = handler;
    if (this.inline) {
      this.handler = this.routeHTTP;
      h = chain(this.middlewares, handler);
    }
    return this.tree.insertRoute(method, pattern, h);
  }

  private routeHTTP = (req: Request): Response | Promise<Response> => {
    const rctx = routeContext(req)!;
    let routePath = rctx.routePath;
    if (routePath === "") routePath = goRoutePath(pathOf(req.url));

    if (rctx.routeMethod === "") rctx.routeMethod = req.method;
    const method = methodMap.get(rctx.routeMethod);
    if (method === undefined) return this.methodNotAllowed_(0)(req);

    const h = this.tree.findRoute(rctx, method, routePath);
    if (h !== null) return h(req);
    if (rctx.methodNotAllowed) return this.methodNotAllowed_(rctx.methodsAllowed)(req);
    return this.notFound_()(req);
  };

  private updateRouteHandler(): void {
    this.handler = chain(this.middlewares, this.routeHTTP);
  }

  private notFound_(): Handler {
    return this.notFoundHandler ?? defaultNotFound;
  }

  private methodNotAllowed_(allowed: number): Handler {
    if (this.methodNotAllowedHandler !== null) return this.methodNotAllowedHandler;
    return () => {
      const headers = new Headers();
      for (const [bit, name] of reverseMethodMap) if (allowed & bit) headers.append("Allow", name);
      return new Response(null, { status: 405, headers });
    };
  }
}

export function newRouter(): Mux {
  return new Mux();
}

const defaultNotFound: Handler = () =>
  new Response("404 page not found\n", { status: 404, headers: { "content-type": "text/plain; charset=utf-8" } });

function nextRoutePath(rctx: RouteContext): string {
  const nx = rctx.routeParams.keys.length - 1;
  if (nx >= 0 && rctx.routeParams.keys[nx] === "*" && rctx.routeParams.values.length > nx) {
    return "/" + rctx.routeParams.values[nx];
  }
  return "/";
}

/**
 * The path chi routes on. Go's r.URL.Path is the *decoded* path, and
 * r.URL.RawPath is kept (and preferred by chi) only when re-encoding the
 * decoded path would not give back the original, as with "%2F". Request.url
 * is always percent-encoded, so decode here and fall back exactly when Go
 * would. Malformed escapes and invalid UTF-8 also fall back to the raw form.
 */
export function goRoutePath(raw: string): string {
  if (!raw.includes("%")) return raw;
  let decoded: string;
  try {
    decoded = decodeURIComponent(raw);
  } catch {
    return raw;
  }
  return escapePath(decoded) === raw ? decoded : raw;
}

const utf8 = new TextEncoder();
const keep = /[A-Za-z0-9\-_.~$&+,/:;=@]/;
/** Go's url escaping in encodePath mode, upper-case hex. */
function escapePath(s: string): string {
  let out = "";
  for (const b of utf8.encode(s)) {
    const c = String.fromCharCode(b);
    out += b < 0x80 && keep.test(c) ? c : "%" + b.toString(16).toUpperCase().padStart(2, "0");
  }
  return out;
}

/**
 * Path of an absolute URL without building a URL object. Request.url is
 * already WHATWG-normalised: percent-encoding is kept (like Go's RawPath)
 * and "." / ".." segments are resolved.
 */
function pathOf(url: string): string {
  const start = url.indexOf("/", url.indexOf("//") + 2);
  if (start < 0) return "/";
  let end = url.length;
  const q = url.indexOf("?", start);
  if (q >= 0) end = q;
  const h = url.indexOf("#", start);
  if (h >= 0 && h < end) end = h;
  return url.slice(start, end) || "/";
}
