// Rough counterpart of chi's BenchmarkMux: same routes, same paths.
// node examples/bench.ts   |   bun examples/bench.ts
import { newRouter } from "../src/index.ts";
import { Node, mGET } from "../src/tree.ts";
import { RouteContext } from "../src/context.ts";

const ok = () => new Response("");
const mx = newRouter();
mx.get("/", ok);
mx.get("/hi", ok);
mx.post("/hi-post", ok);
mx.get("/sup/{id}/and/{this}", ok);
mx.get("/sup/{id}/{bar:foo}/{this}", ok);
mx.route("/sharing/{x}/{hash}", (mx) => {
  mx.get("/", ok);
  mx.get("/{network}", ok);
  mx.get("/twitter", ok);
  mx.route("/direct", (mx) => {
    mx.get("/", ok);
    mx.get("/download", ok);
  });
});

const paths = ["/", "/hi", "/hi-post", "/sup/123/and/this", "/sup/123/foo/this", "/sharing/z/aBc",
  "/sharing/z/aBc/twitter", "/sharing/z/aBc/direct", "/sharing/z/aBc/direct/download"];
const N = 500_000;
let sink = 0;

// Baseline: constructing the Request and the Response, which Go's benchmark
// does not pay for. Subtracted below.
// Yields to the event loop every 1000 iterations, as a server would between
// requests. Without it Node never runs the tasks that release Request
// internals, and a tight synchronous loop runs out of heap.
const tick = () => new Promise<void>((ok) => setImmediate(ok));
async function measure(fn: () => unknown): Promise<number> {
  for (let i = 0; i < 20_000; i++) { fn(); if (i % 1000 === 0) await tick(); } // JIT warm-up
  const t = performance.now();
  for (let i = 0; i < N; i++) {
    sink ^= (fn() as Response).status;
    if (i % 1000 === 0) await tick();
  }
  return ((performance.now() - t) * 1e6) / N;
}
{ // chi's BenchmarkTreeGet
  const tr = new Node();
  for (const p of ["/", "/ping", "/pingall", "/ping/{id}", "/ping/{id}/woop", "/ping/{id}/{opt}", "/pinggggg", "/hello"]) tr.insertRoute(mGET, p, ok);
  const rctx = new RouteContext();
  const once = () => {
    rctx.urlParams.keys.length = rctx.urlParams.values.length = rctx.routePatterns.length = 0;
    return tr.findRoute(rctx, mGET, "/ping/123/456");
  };
  for (let i = 0; i < 200_000; i++) once();
  const M = 5_000_000, t = performance.now();
  for (let i = 0; i < M; i++) if (once() === null) sink++;
  console.log(`TreeGet /ping/123/456: ${(((performance.now() - t) * 1e6) / M).toFixed(1)} ns/op`);
}
const base = await measure(() => (new Request("http://x/"), ok()));
const rt = typeof Bun !== "undefined" ? `bun ${Bun.version}` : `node ${process.version}`;
console.log(`${rt}  baseline ${base.toFixed(1)} ns`);
for (const p of paths) {
  const url = "http://x" + p;
  // Every handler here is synchronous, so fetch returns a Response directly.
  const ns = await measure(() => mx.fetch(new Request(url)));
  console.log(`${p.padEnd(34)} ${(ns - base).toFixed(1).padStart(7)} ns/op`);
}
if (sink === 42) console.log(sink);
