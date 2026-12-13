import { Mux, newRouter, routeContext, urlParam, middleware, type Handler, type Middleware } from "../src/index.ts";
import { test, eq, throws, run } from "./harness.ts";

const req = (method: string, path: string) => new Request(`http://x${path}`, { method });
async function call(m: Mux, method: string, path: string) {
  const res = await m.fetch(req(method, path));
  return { status: res.status, body: await res.text(), allow: res.headers.get("allow"), res };
}
const echo = (key: string): Handler => (r) => new Response(`${key}=${urlParam(r, key)}`);

function articles() {
  const r = newRouter();
  r.get("/articles", () => new Response("list"));
  r.post("/articles", () => new Response("created", { status: 201 }));
  r.get("/articles/{slug:[a-z-]+}", echo("slug"));
  r.get("/articles/{id}", echo("id"));
  r.get("/articles/{id}/comments", echo("id"));
  return r;
}

test("regexp beats param, then backtracks", async () => {
  const m = articles();
  eq((await call(m, "GET", "/articles/hello")).body, "slug=hello");
  eq((await call(m, "GET", "/articles/42")).body, "id=42");
  eq((await call(m, "GET", "/articles/hello/comments")).body, "id=hello");
});

test("405 lists Allow", async () => {
  const m = articles();
  const a = await call(m, "DELETE", "/articles/42");
  eq([a.status, a.allow], [405, "GET"]);
  const b = await call(m, "PUT", "/articles");
  eq([b.status, b.allow], [405, "GET, POST"]); // Headers joins repeated fields with ", "
});

test("default 404", async () => eq(Object.values(await call(articles(), "GET", "/nope")).slice(0, 2), [404, "404 page not found\n"]));

test("middleware order is outermost first", async () => {
  const log: string[] = [];
  const tag = (n: string): Middleware => (next) => async (r) => { log.push(`${n}>`); const res = await next(r); log.push(`<${n}`); return res; };
  const r = newRouter();
  r.use(tag("A"), tag("B"));
  r.get("/", () => { log.push("h"); return new Response(""); });
  await call(r, "GET", "/");
  eq(log, ["A>", "B>", "h", "<B", "<A"]);
});

test("use() after a route throws", () => {
  const r = newRouter();
  r.get("/", () => new Response(""));
  throws(() => r.use(middleware.logger), "all middlewares must be defined before routes");
});

const addHeader = (name: string): Middleware => (next) => async (r) => {
  const res = await next(r);
  const out = new Response(res.body, res); // Response headers can be immutable; copy
  out.headers.set(name, "yes");
  return out;
};

test("group() and with() scope middlewares", async () => {
  const r = newRouter();
  r.get("/public", () => new Response(""));
  r.group((g) => { g.use(addHeader("x-auth")); g.get("/private", () => new Response("")); });
  r.with(addHeader("x-once")).get("/once", () => new Response(""));
  eq((await call(r, "GET", "/public")).res.headers.has("x-auth"), false);
  eq((await call(r, "GET", "/private")).res.headers.has("x-auth"), true);
  eq((await call(r, "GET", "/once")).res.headers.has("x-once"), true);
  eq((await call(r, "GET", "/private")).res.headers.has("x-once"), false);
});

test("route() mounts a sub-router and stacks patterns", async () => {
  const r = newRouter();
  r.route("/admin", (a) => a.get("/users/{id}", (q) => new Response(`${routeContext(q)!.pattern()} ${urlParam(q, "id")}`)));
  eq((await call(r, "GET", "/admin/users/7")).body, "/admin/users/{id} 7");
  eq((await call(r, "GET", "/admin")).status, 404);
});

test("sub-router inherits NotFound, even when set after mounting", async () => {
  const r = newRouter();
  r.route("/admin", (a) => a.get("/", () => new Response("admin")));
  r.notFound(() => new Response("custom", { status: 404 }));
  eq((await call(r, "GET", "/admin/nope")).body, "custom");
  eq((await call(r, "GET", "/admin")).body, "admin");
});

test("mount twice / onto itself throws", () => {
  const r = newRouter();
  r.mount("/api", newRouter());
  throws(() => r.mount("/api", newRouter()), "existing path");
  throws(() => r.mount("/self", r.with()), "onto itself");
});

test("'METHOD /path' patterns and regexp braces", async () => {
  const r = newRouter();
  r.handle("POST /items", () => new Response("", { status: 201 }));
  r.get("/n/{id:\\d{3}}", echo("id"));
  eq((await call(r, "POST", "/items")).status, 201);
  eq((await call(r, "GET", "/items")).status, 405);
  eq((await call(r, "GET", "/n/123")).body, "id=123");
  eq((await call(r, "GET", "/n/12")).status, 404);
});

test("recoverer: sync throw and async rejection both become 500", async () => {
  const r = newRouter();
  r.use(middleware.recoverer);
  r.get("/sync", () => { throw new Error("boom"); });
  r.get("/async", async () => { await null; throw new Error("boom"); });
  const orig = console.error; console.error = () => {};
  try {
    eq((await call(r, "GET", "/sync")).status, 500);
    eq((await call(r, "GET", "/async")).status, 500);
  } finally { console.error = orig; }
});

test("timeout: 504, and the handler keeps running unless it watches the signal", async () => {
  let ignored = false, cooperative = false;
  const r = newRouter();
  r.use(middleware.timeout(20));
  r.get("/ignore", async () => { await new Promise((ok) => setTimeout(ok, 60)); ignored = true; return new Response(""); });
  r.get("/coop", async (q) => {
    await new Promise((ok) => setTimeout(ok, 60));
    if (!middleware.deadline(q)!.aborted) cooperative = true;
    return new Response("");
  });
  eq((await call(r, "GET", "/ignore")).status, 504);
  eq((await call(r, "GET", "/coop")).status, 504);
  await new Promise((ok) => setTimeout(ok, 80));
  eq([ignored, cooperative], [true, false]);
});

test("throttle rejects over limit, backlog waits", async () => {
  let open!: () => void;
  const gate = new Promise<void>((ok) => (open = ok));
  const r = newRouter();
  r.use(middleware.throttleBacklog(1, 1, 1000));
  r.get("/", async () => { await gate; return new Response("ok"); });
  const first = call(r, "GET", "/");
  const second = call(r, "GET", "/"); // waits in the backlog
  eq((await call(r, "GET", "/")).status, 429); // limit + backlog exceeded
  open();
  eq([(await first).status, (await second).status], [200, 200]);
});

test("requestID and withValue", async () => {
  const tenant = Symbol("tenant");
  const r = newRouter();
  r.use(middleware.requestID, middleware.withValue(tenant, "acme"));
  r.get("/", (q) => new Response(`${middleware.value(q, tenant)} ${/-0+1$/.test(middleware.getReqID(q))}`));
  eq((await call(r, "GET", "/")).body, "acme true");
});

// ---- regressions from code review -----------------------------------------

test("path is decoded like Go's r.URL.Path", async () => {
  const r = newRouter();
  r.get("/users/{name}", echo("name"));
  r.get("/files/{f}", echo("f"));
  r.get("/café", () => new Response("cafe"));
  eq((await call(r, "GET", "/users/john%20doe")).body, "name=john doe");
  eq((await call(r, "GET", "/café")).body, "cafe"); // Request.url encodes it as /caf%C3%A9
  eq((await call(r, "GET", "/files/a%2Fb")).body, "f=a%2Fb"); // Go keeps RawPath for %2F
});

test("notFound reaches sub-routers mounted through nested inline muxes", async () => {
  const r = newRouter();
  const sub = newRouter();
  sub.get("/", () => new Response("sub"));
  r.with().with().mount("/s", sub);
  r.notFound(() => new Response("custom", { status: 404 }));
  eq((await call(r, "GET", "/s/nope")).body, "custom");
});

if (import.meta.main ?? process.argv[1]?.endsWith("router.test.ts")) await run();
