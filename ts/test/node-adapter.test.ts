// The Node adapter, driven over a raw socket so the Host header and the
// request line can be anything a client might send.
import net from "node:net";
import type { AddressInfo } from "node:net";
import { newRouter } from "../src/index.ts";
import { serveNode } from "../src/node-adapter.ts";
import { test, eq, run } from "./harness.ts";

function raw(port: number, req: string): Promise<string> {
  return new Promise((resolve) => {
    const c = net.connect(port, "127.0.0.1", () => c.write(req));
    let data = "";
    c.on("data", (d) => (data += d));
    c.on("close", () => resolve(data));
    c.on("error", () => resolve(data));
  });
}
const get = (port: number, path: string, host = "x") =>
  raw(port, `GET ${path} HTTP/1.1\r\nHost: ${host}\r\nConnection: close\r\n\r\n`);
const status = (res: string) => res.split("\r\n")[0];

test("node adapter: Host header cannot change the routed path", async () => {
  const r = newRouter();
  r.get("/public", () => new Response("public"));
  r.get("/admin/*", () => new Response("ADMIN"));
  const srv = serveNode(r.fetch, 0);
  await new Promise((ok) => srv.once("listening", ok));
  const port = (srv.address() as AddressInfo).port;
  try {
    const a = await get(port, "/public", "x/admin");
    eq([status(a), a.includes("ADMIN")], ["HTTP/1.1 200 OK", false]);
    eq(status(await get(port, "/admin/x", "x#")), "HTTP/1.1 200 OK");
  } finally {
    srv.close();
  }
});

test("node adapter: a failing response stream does not crash the server", async () => {
  const r = newRouter();
  r.get("/boom", () => new Response(new ReadableStream({ pull(c) { c.error(new Error("stream failed")); } })));
  r.get("/ok", () => new Response("ok"));
  const srv = serveNode(r.fetch, 0);
  await new Promise((ok) => srv.once("listening", ok));
  const port = (srv.address() as AddressInfo).port;
  const orig = console.error;
  console.error = () => {};
  try {
    await get(port, "/boom");
    eq(status(await get(port, "/ok")), "HTTP/1.1 200 OK");
  } finally {
    console.error = orig;
    srv.close();
  }
});

if (import.meta.main ?? process.argv[1]?.endsWith("node-adapter.test.ts")) await run();
