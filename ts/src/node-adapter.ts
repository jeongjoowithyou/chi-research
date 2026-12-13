// Bun.serve speaks Fetch Request/Response natively. Node's http server does
// not, so this adapter converts in both directions.

import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { Readable } from "node:stream";
import type { Handler } from "./types.ts";

export function serveNode(handler: Handler, port: number, host = "127.0.0.1"): Server {
  const server = createServer(async (inc: IncomingMessage, out: ServerResponse) => {
    try {
      const res = await handler(toRequest(inc, host, port));
      out.statusCode = res.status;
      res.headers.forEach((v, k) => out.setHeader(k, k === "set-cookie" ? res.headers.getSetCookie() : v));
      if (res.body) Readable.fromWeb(res.body as never).pipe(out);
      else out.end();
    } catch (err) {
      console.error(err);
      out.statusCode = 500;
      out.end();
    }
  });
  return server.listen(port, host);
}

function toRequest(inc: IncomingMessage, host: string, port: number): Request {
  const url = `http://${inc.headers.host ?? `${host}:${port}`}${inc.url ?? "/"}`;
  const headers = new Headers();
  for (const [k, v] of Object.entries(inc.headers)) {
    if (Array.isArray(v)) v.forEach((x) => headers.append(k, x));
    else if (v !== undefined) headers.set(k, v);
  }
  const hasBody = inc.method !== "GET" && inc.method !== "HEAD";
  return new Request(url, {
    method: inc.method,
    headers,
    body: hasBody ? (Readable.toWeb(inc) as unknown as ReadableStream) : undefined,
    // @ts-expect-error: required by Node for streaming request bodies
    duplex: hasBody ? "half" : undefined,
  });
}
