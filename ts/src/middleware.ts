// A few of chi's middlewares. Each leans on a different runtime mechanism:
// try/catch over async (Recoverer), AbortSignal (Timeout), a counting
// semaphore built from promises (Throttle), WeakMap side tables (RequestID).

import type { Handler, Middleware } from "./types.ts";

const status = (code: number, body: string | null = null) => new Response(body, { status: code });

export const logger: Middleware = (next) => async (req) => {
  const start = performance.now();
  const res = await next(req);
  const id = getReqID(req);
  console.error(`${id ? `[${id}] ` : ""}${req.method} ${new URL(req.url).pathname} -> ${res.status} in ${(performance.now() - start).toFixed(3)}ms`);
  return res;
};

/** A thrown error (sync or async) becomes a 500. */
export const recoverer: Middleware = (next) => async (req) => {
  try {
    return await next(req); // `await` here is what catches rejected promises
  } catch (err) {
    console.error("panic recovered:", err);
    return status(500);
  }
};

const requestIDs = new WeakMap<Request, string>();
const prefix = `${process.env.HOSTNAME ?? "localhost"}/${crypto.randomUUID().replaceAll("-", "").slice(0, 10)}`;
let reqid = 0; // one event-loop thread: a plain counter needs no atomics
export const requestIDHeader = "x-request-id";

export const requestID: Middleware = (next) => (req) => {
  let id = req.headers.get(requestIDHeader) ?? "";
  if (id === "") id = `${prefix}-${String(++reqid).padStart(6, "0")}`;
  requestIDs.set(req, id);
  return next(req);
};

export const getReqID = (req: Request): string => requestIDs.get(req) ?? "";

const deadlines = new WeakMap<Request, AbortSignal>();
/** The signal a handler should watch, like ctx.Done() in Go. */
export const deadline = (req: Request): AbortSignal | undefined => deadlines.get(req);

/**
 * 504 after `ms`. As in Go, the handler is not stopped: JavaScript cannot
 * cancel a running async function, so it must watch deadline(req).
 */
export function timeout(ms: number): Middleware {
  return (next) => async (req) => {
    const ac = new AbortController();
    deadlines.set(req, ac.signal);
    let timer: ReturnType<typeof setTimeout> | undefined;
    const expired = new Promise<Response>((resolve) => {
      timer = setTimeout(() => {
        ac.abort(new Error("deadline exceeded"));
        resolve(status(504));
      }, ms);
    });
    try {
      return await Promise.race([Promise.resolve(next(req)), expired]);
    } finally {
      clearTimeout(timer);
    }
  };
}

/** At most `limit` in flight, `backlog` more may wait up to `waitMs`. */
export function throttleBacklog(limit: number, backlog: number, waitMs: number): Middleware {
  if (limit < 1) throw new Error("chi/middleware: Throttle expects limit > 0");
  let running = 0;
  let queued = 0;
  const waiters: Array<() => void> = [];
  const release = () => {
    const wake = waiters.shift();
    if (wake) wake(); // hand the slot straight to the next waiter
    else running--;
  };

  return (next) => async (req) => {
    if (running + queued >= limit + backlog) return status(429, "Server capacity exceeded.");
    if (running < limit) {
      running++;
    } else {
      queued++;
      const got = await new Promise<boolean>((resolve) => {
        const wake = () => { clearTimeout(t); resolve(true); };
        const t = setTimeout(() => {
          waiters.splice(waiters.indexOf(wake), 1);
          resolve(false);
        }, Math.min(waitMs, 2_147_483_647)); // setTimeout caps at 2^31-1 ms
        waiters.push(wake);
      });
      queued--;
      if (!got) return status(429, "Timed out while waiting for a pending request to complete.");
    }
    try {
      return await next(req);
    } finally {
      release();
    }
  };
}

export const throttle = (limit: number) => throttleBacklog(limit, 0, 60_000);

const values = new WeakMap<Request, Map<unknown, unknown>>();
/** chi's WithValue, keyed by any value (a Symbol avoids collisions). */
export const withValue = (key: unknown, val: unknown): Middleware => (next) => (req) => {
  let m = values.get(req);
  if (!m) values.set(req, (m = new Map()));
  m.set(key, val);
  return next(req);
};
export const value = <T>(req: Request, key: unknown): T | undefined => values.get(req)?.get(key) as T | undefined;
