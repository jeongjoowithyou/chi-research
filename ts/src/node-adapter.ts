// Bun.serve speaks Fetch Request/Response natively. Node's http server does
// not, so this adapter converts in both directions.

import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { once } from "node:events";
import { Readable } from "node:stream";
import type { Handler } from "./types.ts";

export function serveNode(handler: Handler, port: number, host = "127.0.0.1"): Server {
  // The origin is fixed. Building it from the Host header would let a client
  // move path characters into the URL ("Host: x/admin" turning GET /public
  // into /admin/public).
  const origin = `http://${host.includes(":") ? `[${host}]` : host}:${port}`;
  const server = createServer(async (inc: IncomingMessage, out: ServerResponse) => {
    try {
      const res = await handler(toRequest(inc, origin));
      out.statusCode = res.status;
      res.headers.forEach((v, k) => out.setHeader(k, k === "set-cookie" ? res.headers.getSetCookie() : v));
      if (!res.body) return void out.end();
      // Read the body here rather than piping it: a stream that errors then
      // lands in the catch below instead of in an 'error' event nobody
      // listens to, which would crash the process.
      const reader = res.body.getReader();
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        if (!out.write(value)) await once(out, "drain");
      }
      out.end();
    } catch (err) {
      console.error("handler or response body failed:", err);
      if (out.headersSent) out.destroy(); // mid-body: the client must see a broken response
      else {
        out.statusCode = 500;
        out.end();
      }
    }
  });
  return server.listen(port, host);
}

function toRequest(inc: IncomingMessage, origin: string): Request {
  let target = inc.url ?? "/";
  if (!target.startsWith("/")) {
    // absolute-form ("http://h/p", sent to proxies) or asterisk-form ("*")
    try {
      const u = new URL(target);
      target = u.pathname + u.search;
    } catch {
      target = "/";
    }
  }
  const headers = new Headers();
  for (const [k, v] of Object.entries(inc.headers)) {
    if (Array.isArray(v)) v.forEach((x) => headers.append(k, x));
    else if (v !== undefined) headers.set(k, v);
  }
  const hasBody = inc.method !== "GET" && inc.method !== "HEAD";
  return new Request(origin + target, {
    method: inc.method,
    headers,
    body: hasBody ? (Readable.toWeb(inc) as unknown as ReadableStream) : undefined,
    // @ts-expect-error: required by Node for streaming request bodies
    duplex: hasBody ? "half" : undefined,
  });
}
