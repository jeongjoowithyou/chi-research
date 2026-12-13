// bun examples/hello.ts   or   node examples/hello.ts
// then: curl localhost:3333/articles/42
import { newRouter, urlParam, middleware } from "../src/index.ts";
import { serveNode } from "../src/node-adapter.ts";

const r = newRouter();
r.use(middleware.requestID, middleware.logger, middleware.recoverer);

r.get("/", () => new Response("root."));
r.route("/articles", (a) => {
  a.get("/", () => new Response("article list"));
  a.get("/{id}", (req) => new Response(`article ${urlParam(req, "id")}`));
});

const port = 3333;
if (typeof Bun !== "undefined") {
  Bun.serve({ port, hostname: "127.0.0.1", fetch: r.fetch }); // Fetch-native: no adapter
} else {
  serveNode(r.fetch, port);
}
console.error(`listening on http://127.0.0.1:${port}`);
