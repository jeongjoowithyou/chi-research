/** http.Handler: a function from a Fetch API Request to a Response. */
export type Handler = (req: Request) => Response | Promise<Response>;

/** func(http.Handler) http.Handler */
export type Middleware = (next: Handler) => Handler;

/** chain.go: the first middleware becomes the outermost layer. */
export function chain(middlewares: readonly Middleware[], endpoint: Handler): Handler {
  let h = endpoint;
  for (let i = middlewares.length - 1; i >= 0; i--) h = middlewares[i](h);
  return h;
}
