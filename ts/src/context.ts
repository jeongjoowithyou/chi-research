// context.go. A Fetch Request has no context.Context to carry values, so the
// routing context lives in a WeakMap keyed by the Request object. The entry
// disappears when the Request is garbage-collected, with nothing to reset.

export interface RouteParams {
  keys: string[];
  values: string[];
}

export class RouteContext {
  routePath = "";
  routeMethod = "";
  urlParams: RouteParams = { keys: [], values: [] };
  routeParams: RouteParams = { keys: [], values: [] };
  routePattern = "";
  routePatterns: string[] = [];
  methodsAllowed = 0; // bitset, see tree.ts
  methodNotAllowed = false;

  /** Last match wins, so a sub-router can shadow a parent's param name. */
  urlParam(key: string): string {
    const k = this.urlParams.keys;
    for (let i = k.length - 1; i >= 0; i--) if (k[i] === key) return this.urlParams.values[i];
    return "";
  }

  /** The full pattern across routers, e.g. "/admin/users/{id}". */
  pattern(): string {
    let p = this.routePatterns.join("");
    while (p.includes("/*/")) p = p.replaceAll("/*/", "/");
    if (p !== "/") {
      if (p.endsWith("//")) p = p.slice(0, -2);
      if (p.endsWith("/")) p = p.slice(0, -1);
    }
    return p;
  }

  /** A detached copy, safe to keep after the request ends. */
  clone(): RouteContext {
    // structuredClone would drop the prototype (and these methods), so copy
    // field by field; arrays are copied so the clone owns its data.
    return Object.assign(new RouteContext(), {
      ...this,
      urlParams: { keys: [...this.urlParams.keys], values: [...this.urlParams.values] },
      routeParams: { keys: [...this.routeParams.keys], values: [...this.routeParams.values] },
      routePatterns: [...this.routePatterns],
    });
  }
}

const contexts = new WeakMap<Request, RouteContext>();

export function routeContext(req: Request): RouteContext | undefined {
  return contexts.get(req);
}

export function attachContext(req: Request, rctx: RouteContext): void {
  contexts.set(req, rctx);
}

export function urlParam(req: Request, key: string): string {
  return contexts.get(req)?.urlParam(key) ?? "";
}

/**
 * Middlewares that replace the Request (new Request(req, init)) must carry
 * the context over, since the WeakMap is keyed by object identity.
 */
export function derive(from: Request, to: Request): Request {
  const rctx = contexts.get(from);
  if (rctx) contexts.set(to, rctx);
  return to;
}
