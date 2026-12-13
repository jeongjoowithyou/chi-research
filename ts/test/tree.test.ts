// Port of chi's tree_test.go tables: same routes, same expected handlers,
// same per-router param keys/values.
import { Node, mGET, mDELETE, mPUT } from "../src/tree.ts";
import { RouteContext } from "../src/context.ts";
import type { Handler } from "../src/types.ts";
import { test, eq, throws, run } from "./harness.ts";

const h = (): Handler => () => new Response("");
type Case = [number, string, Handler | null, string[], string[]];

function check(tr: Node, cases: Case[]) {
  const fails: string[] = [];
  cases.forEach(([m, path, want, keys, vals], i) => {
    const rctx = new RouteContext();
    const got = tr.findRoute(rctx, m, path);
    if (got !== want) fails.push(`[${i}] ${path}: handler mismatch`);
    if (JSON.stringify([rctx.routeParams.keys, rctx.routeParams.values]) !== JSON.stringify([keys, vals])) {
      fails.push(`[${i}] ${path}: params ${JSON.stringify(rctx.routeParams)} want ${JSON.stringify({ keys, values: vals })}`);
    }
  });
  if (fails.length) throw new Error(fails.join("\n     "));
}
const G = mGET;

test("TestTree", () => {
  const [stub, index, favicon, list, near, show, related, opts, slug, byUser] = Array.from({ length: 10 }, h);
  const [userList, userShow, adminAll, appShow, appAll, profile, sup, userAll, hub1, hub2, hub3, sr] = Array.from({ length: 12 }, h);
  const tr = new Node();
  const r = (p: string, x: Handler) => tr.insertRoute(G, p, x);
  r("/", index); r("/favicon.ico", favicon); r("/pages/*", stub);
  r("/article", list); r("/article/", list); r("/article/near", near);
  r("/article/{id}", stub); r("/article/{id}", show); r("/article/{id}", show);
  r("/article/@{user}", byUser); r("/article/{sup}/{opts}", opts); r("/article/{id}/{opts}", opts);
  r("/article/{iffd}/edit", stub); r("/article/{id}//related", related);
  r("/article/slug/{month}/-/{day}/{year}", slug);
  r("/admin/user", userList); r("/admin/user/", stub); r("/admin/user/", userList);
  r("/admin/user//{id}", userShow); r("/admin/user/{id}", userShow);
  r("/admin/apps/{id}", appShow); r("/admin/apps/{id}/*", appAll);
  r("/admin/*", stub); r("/admin/*", adminAll);
  r("/users/{userID}/profile", profile); r("/users/super/*", sup); r("/users/*", userAll);
  r("/hubs/{hubID}/view", hub1); r("/hubs/{hubID}/view/*", hub2); r("/hubs/{hubID}/*", sr); r("/hubs/{hubID}/users", hub3);
  check(tr, [
    [G, "/", index, [], []], [G, "/favicon.ico", favicon, [], []],
    [G, "/pages", null, [], []], [G, "/pages/", stub, ["*"], [""]], [G, "/pages/yes", stub, ["*"], ["yes"]],
    [G, "/article", list, [], []], [G, "/article/", list, [], []], [G, "/article/near", near, [], []],
    [G, "/article/neard", show, ["id"], ["neard"]], [G, "/article/123", show, ["id"], ["123"]],
    [G, "/article/123/456", opts, ["id", "opts"], ["123", "456"]], [G, "/article/@peter", byUser, ["user"], ["peter"]],
    [G, "/article/22//related", related, ["id"], ["22"]], [G, "/article/111/edit", stub, ["iffd"], ["111"]],
    [G, "/article/slug/sept/-/4/2015", slug, ["month", "day", "year"], ["sept", "4", "2015"]],
    [G, "/article/:id", show, ["id"], [":id"]],
    [G, "/admin/user", userList, [], []], [G, "/admin/user/", userList, [], []],
    [G, "/admin/user/1", userShow, ["id"], ["1"]], [G, "/admin/user//1", userShow, ["id"], ["1"]],
    [G, "/admin/hi", adminAll, ["*"], ["hi"]], [G, "/admin/lots/of/:fun", adminAll, ["*"], ["lots/of/:fun"]],
    [G, "/admin/apps/333", appShow, ["id"], ["333"]], [G, "/admin/apps/333/woot", appAll, ["id", "*"], ["333", "woot"]],
    [G, "/hubs/123/view", hub1, ["hubID"], ["123"]], [G, "/hubs/123/view/index.html", hub2, ["hubID", "*"], ["123", "index.html"]],
    [G, "/hubs/123/users", hub3, ["hubID"], ["123"]], [G, "/users/123/profile", profile, ["userID"], ["123"]],
    [G, "/users/super/123/okay/yes", sup, ["*"], ["123/okay/yes"]], [G, "/users/123/okay/yes", userAll, ["*"], ["123/okay/yes"]],
  ]);
});

test("TestTreeMoar", () => {
  const s = Array.from({ length: 17 }, h);
  const tr = new Node();
  tr.insertRoute(G, "/articlefun", s[5]); tr.insertRoute(G, "/articles/{id}", s[0]);
  tr.insertRoute(mDELETE, "/articles/{slug}", s[8]); tr.insertRoute(G, "/articles/search", s[1]);
  tr.insertRoute(G, "/articles/{id}:delete", s[8]); tr.insertRoute(G, "/articles/{iidd}!sup", s[4]);
  tr.insertRoute(G, "/articles/{id}:{op}", s[3]); tr.insertRoute(G, "/articles/{id}:{op}", s[2]);
  tr.insertRoute(G, "/articles/{slug:^[a-z]+}/posts", s[0]); tr.insertRoute(G, "/articles/{id}/posts/{pid}", s[6]);
  tr.insertRoute(G, "/articles/{id}/posts/{month}/{day}/{year}/{slug}", s[7]);
  tr.insertRoute(G, "/articles/{id}.json", s[10]); tr.insertRoute(G, "/articles/{id}/data.json", s[11]);
  tr.insertRoute(G, "/articles/files/{file}.{ext}", s[12]); tr.insertRoute(mPUT, "/articles/me", s[13]);
  tr.insertRoute(G, "/pages/*", s[0]); tr.insertRoute(G, "/pages/*", s[9]);
  tr.insertRoute(G, "/users/{id}", s[14]); tr.insertRoute(G, "/users/{id}/settings/{key}", s[15]);
  tr.insertRoute(G, "/users/{id}/settings/*", s[16]);
  check(tr, [
    [G, "/articles/search", s[1], [], []], [G, "/articlefun", s[5], [], []],
    [G, "/articles/123", s[0], ["id"], ["123"]], [mDELETE, "/articles/123mm", s[8], ["slug"], ["123mm"]],
    [G, "/articles/789:delete", s[8], ["id"], ["789"]], [G, "/articles/789!sup", s[4], ["iidd"], ["789"]],
    [G, "/articles/123:sync", s[2], ["id", "op"], ["123", "sync"]],
    [G, "/articles/456/posts/1", s[6], ["id", "pid"], ["456", "1"]],
    [G, "/articles/456/posts/09/04/1984/juice", s[7], ["id", "month", "day", "year", "slug"], ["456", "09", "04", "1984", "juice"]],
    [G, "/articles/456.json", s[10], ["id"], ["456"]], [G, "/articles/456/data.json", s[11], ["id"], ["456"]],
    [G, "/articles/files/file.zip", s[12], ["file", "ext"], ["file", "zip"]],
    [G, "/articles/files/photos.tar.gz", s[12], ["file", "ext"], ["photos", "tar.gz"]],
    [mPUT, "/articles/me", s[13], [], []], [G, "/articles/me", s[0], ["id"], ["me"]],
    [G, "/pages", null, [], []], [G, "/pages/", s[9], ["*"], [""]], [G, "/pages/yes", s[9], ["*"], ["yes"]],
    [G, "/users/1", s[14], ["id"], ["1"]], [G, "/users/", null, [], []],
    [G, "/users/2/settings/password", s[15], ["id", "key"], ["2", "password"]],
    [G, "/users/2/settings/", s[16], ["id", "*"], ["2", ""]],
  ]);
});

test("TestTreeRegexp", () => {
  const s = Array.from({ length: 8 }, h);
  const tr = new Node();
  tr.insertRoute(G, "/articles/{rid:^[0-9]{5,6}}", s[7]); tr.insertRoute(G, "/articles/{zid:^0[0-9]+}", s[3]);
  tr.insertRoute(G, "/articles/{name:^@[a-z]+}/posts", s[4]); tr.insertRoute(G, "/articles/{op:^[0-9]+}/run", s[5]);
  tr.insertRoute(G, "/articles/{id:^[0-9]+}", s[1]); tr.insertRoute(G, "/articles/{id:^[1-9]+}-{aux}", s[6]);
  tr.insertRoute(G, "/articles/{slug}", s[2]);
  check(tr, [
    [G, "/articles", null, [], []], [G, "/articles/12345", s[7], ["rid"], ["12345"]],
    [G, "/articles/123", s[1], ["id"], ["123"]], [G, "/articles/how-to-build-a-router", s[2], ["slug"], ["how-to-build-a-router"]],
    [G, "/articles/0456", s[3], ["zid"], ["0456"]], [G, "/articles/@pk/posts", s[4], ["name"], ["@pk"]],
    [G, "/articles/1/run", s[5], ["op"], ["1"]], [G, "/articles/1122", s[1], ["id"], ["1122"]],
    [G, "/articles/1122-yes", s[6], ["id", "aux"], ["1122", "yes"]],
  ]);
});

test("TestTreeRegexpRecursive", () => {
  const [a, b] = [h(), h()];
  const tr = new Node();
  tr.insertRoute(G, "/one/{firstId:[a-z0-9-]+}/{secondId:[a-z0-9-]+}/first", a);
  tr.insertRoute(G, "/one/{firstId:[a-z0-9-_]+}/{secondId:[a-z0-9-_]+}/second", b);
  check(tr, [
    [G, "/one/hello/world/first", a, ["firstId", "secondId"], ["hello", "world"]],
    [G, "/one/hi_there/ok/second", b, ["firstId", "secondId"], ["hi_there", "ok"]],
    [G, "/one///first", null, [], []],
    [G, "/one/hi/123/second", b, ["firstId", "secondId"], ["hi", "123"]],
  ]);
});

test("TestTreeRegexMatchWholeParam", () => {
  const a = h();
  const tr = new Node();
  tr.insertRoute(G, "/{id:[0-9]+}", a); tr.insertRoute(G, "/{x:.+}/foo", a); tr.insertRoute(G, "/{param:[0-9]*}/test", a);
  for (const [url, want] of [["/13", true], ["/a13", false], ["/13.jpg", false], ["/a13.jpg", false], ["/a/foo", true], ["//foo", false], ["//test", true]] as const) {
    eq(tr.findRoute(new RouteContext(), G, url) !== null, want, url);
  }
});

test("TestTreeFindPattern", () => {
  const tr = new Node();
  tr.insertRoute(G, "/pages/*", h()); tr.insertRoute(G, "/articles/{id}/*", h()); tr.insertRoute(G, "/articles/{slug}/{uid}/*", h());
  eq([tr.findPattern("/pages"), tr.findPattern("/pages*"), tr.findPattern("/pages/*"), tr.findPattern("/articles/{id}/*"),
      tr.findPattern("/articles/{something}/*"), tr.findPattern("/articles/{slug}/{uid}/*")], [false, false, true, true, true, true]);
});

test("duplicate param keys throw", () => throws(() => new Node().insertRoute(G, "/{id}/{id}", h()), "duplicate param key"));

if (import.meta.main ?? process.argv[1]?.endsWith("tree.test.ts")) await run();
