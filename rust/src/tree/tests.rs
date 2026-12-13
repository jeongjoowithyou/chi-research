//! Port of chi's tree_test.go tables. Same routes, same expected handlers and
//! the same per-router param keys/values.

use super::*;
use crate::{Handler, context::RouteContext, text};

fn h() -> Handler {
    Handler::new(|_| async { text(200, "") })
}

type Case<'a> = (Method, &'a str, Option<&'a Handler>, &'a [&'a str], &'a [&'a str]);

fn run(tr: &Node, cases: &[Case]) {
    let mut fails = Vec::new();
    for (i, (m, path, want, keys, vals)) in cases.iter().enumerate() {
        let mut rctx = RouteContext::default();
        let got = tr.find_route(&mut rctx, *m, path);
        let same = match (&got, want) {
            (None, None) => true,
            (Some(g), Some(w)) => g.ptr_eq(w),
            _ => false,
        };
        if !same {
            fails.push(format!("[{i}] {path}: handler mismatch (got {})", if got.is_some() { "some" } else { "none" }));
        }
        let got_keys: Vec<&str> = rctx.route_keys().iter().map(|k| &**k).collect();
        if got_keys != *keys || rctx.route_values() != *vals {
            fails.push(format!(
                "[{i}] {path}: params {:?}={:?}, want {:?}={:?}",
                got_keys, rctx.route_values(), keys, vals
            ));
        }
    }
    assert!(fails.is_empty(), "\n{}\n\ntree:\n{}", fails.join("\n"), tr.dump());
}

const G: Method = Method::GET;

#[test]
fn tree() {
    let (stub, index, favicon, list, near, show, related, opts, slug, by_user) = (h(), h(), h(), h(), h(), h(), h(), h(), h(), h());
    let (user_list, user_show, admin_all, app_show, app_all, profile, sup, user_all, hub1, hub2, hub3, sr) =
        (h(), h(), h(), h(), h(), h(), h(), h(), h(), h(), h(), h());

    let mut tr = Node::root();
    tr.insert_route(G, "/", index.clone());
    tr.insert_route(G, "/favicon.ico", favicon.clone());
    tr.insert_route(G, "/pages/*", stub.clone());
    tr.insert_route(G, "/article", list.clone());
    tr.insert_route(G, "/article/", list.clone());
    tr.insert_route(G, "/article/near", near.clone());
    tr.insert_route(G, "/article/{id}", stub.clone());
    tr.insert_route(G, "/article/{id}", show.clone());
    tr.insert_route(G, "/article/{id}", show.clone());
    tr.insert_route(G, "/article/@{user}", by_user.clone());
    tr.insert_route(G, "/article/{sup}/{opts}", opts.clone());
    tr.insert_route(G, "/article/{id}/{opts}", opts.clone());
    tr.insert_route(G, "/article/{iffd}/edit", stub.clone());
    tr.insert_route(G, "/article/{id}//related", related.clone());
    tr.insert_route(G, "/article/slug/{month}/-/{day}/{year}", slug.clone());
    tr.insert_route(G, "/admin/user", user_list.clone());
    tr.insert_route(G, "/admin/user/", stub.clone());
    tr.insert_route(G, "/admin/user/", user_list.clone());
    tr.insert_route(G, "/admin/user//{id}", user_show.clone());
    tr.insert_route(G, "/admin/user/{id}", user_show.clone());
    tr.insert_route(G, "/admin/apps/{id}", app_show.clone());
    tr.insert_route(G, "/admin/apps/{id}/*", app_all.clone());
    tr.insert_route(G, "/admin/*", stub.clone());
    tr.insert_route(G, "/admin/*", admin_all.clone());
    tr.insert_route(G, "/users/{userID}/profile", profile.clone());
    tr.insert_route(G, "/users/super/*", sup.clone());
    tr.insert_route(G, "/users/*", user_all.clone());
    tr.insert_route(G, "/hubs/{hubID}/view", hub1.clone());
    tr.insert_route(G, "/hubs/{hubID}/view/*", hub2.clone());
    tr.insert_route(G, "/hubs/{hubID}/*", sr.clone());
    tr.insert_route(G, "/hubs/{hubID}/users", hub3.clone());

    run(&tr, &[
        (G, "/", Some(&index), &[], &[]),
        (G, "/favicon.ico", Some(&favicon), &[], &[]),
        (G, "/pages", None, &[], &[]),
        (G, "/pages/", Some(&stub), &["*"], &[""]),
        (G, "/pages/yes", Some(&stub), &["*"], &["yes"]),
        (G, "/article", Some(&list), &[], &[]),
        (G, "/article/", Some(&list), &[], &[]),
        (G, "/article/near", Some(&near), &[], &[]),
        (G, "/article/neard", Some(&show), &["id"], &["neard"]),
        (G, "/article/123", Some(&show), &["id"], &["123"]),
        (G, "/article/123/456", Some(&opts), &["id", "opts"], &["123", "456"]),
        (G, "/article/@peter", Some(&by_user), &["user"], &["peter"]),
        (G, "/article/22//related", Some(&related), &["id"], &["22"]),
        (G, "/article/111/edit", Some(&stub), &["iffd"], &["111"]),
        (G, "/article/slug/sept/-/4/2015", Some(&slug), &["month", "day", "year"], &["sept", "4", "2015"]),
        (G, "/article/:id", Some(&show), &["id"], &[":id"]),
        (G, "/admin/user", Some(&user_list), &[], &[]),
        (G, "/admin/user/", Some(&user_list), &[], &[]),
        (G, "/admin/user/1", Some(&user_show), &["id"], &["1"]),
        (G, "/admin/user//1", Some(&user_show), &["id"], &["1"]),
        (G, "/admin/hi", Some(&admin_all), &["*"], &["hi"]),
        (G, "/admin/lots/of/:fun", Some(&admin_all), &["*"], &["lots/of/:fun"]),
        (G, "/admin/apps/333", Some(&app_show), &["id"], &["333"]),
        (G, "/admin/apps/333/woot", Some(&app_all), &["id", "*"], &["333", "woot"]),
        (G, "/hubs/123/view", Some(&hub1), &["hubID"], &["123"]),
        (G, "/hubs/123/view/index.html", Some(&hub2), &["hubID", "*"], &["123", "index.html"]),
        (G, "/hubs/123/users", Some(&hub3), &["hubID"], &["123"]),
        (G, "/users/123/profile", Some(&profile), &["userID"], &["123"]),
        (G, "/users/super/123/okay/yes", Some(&sup), &["*"], &["123/okay/yes"]),
        (G, "/users/123/okay/yes", Some(&user_all), &["*"], &["123/okay/yes"]),
    ]);
}

#[test]
fn tree_moar() {
    let s: Vec<Handler> = (0..17).map(|_| h()).collect();
    let mut tr = Node::root();
    tr.insert_route(G, "/articlefun", s[5].clone());
    tr.insert_route(G, "/articles/{id}", s[0].clone());
    tr.insert_route(Method::DELETE, "/articles/{slug}", s[8].clone());
    tr.insert_route(G, "/articles/search", s[1].clone());
    tr.insert_route(G, "/articles/{id}:delete", s[8].clone());
    tr.insert_route(G, "/articles/{iidd}!sup", s[4].clone());
    tr.insert_route(G, "/articles/{id}:{op}", s[3].clone());
    tr.insert_route(G, "/articles/{id}:{op}", s[2].clone());
    tr.insert_route(G, "/articles/{slug:^[a-z]+}/posts", s[0].clone());
    tr.insert_route(G, "/articles/{id}/posts/{pid}", s[6].clone());
    tr.insert_route(G, "/articles/{id}/posts/{month}/{day}/{year}/{slug}", s[7].clone());
    tr.insert_route(G, "/articles/{id}.json", s[10].clone());
    tr.insert_route(G, "/articles/{id}/data.json", s[11].clone());
    tr.insert_route(G, "/articles/files/{file}.{ext}", s[12].clone());
    tr.insert_route(Method::PUT, "/articles/me", s[13].clone());
    tr.insert_route(G, "/pages/*", s[0].clone());
    tr.insert_route(G, "/pages/*", s[9].clone());
    tr.insert_route(G, "/users/{id}", s[14].clone());
    tr.insert_route(G, "/users/{id}/settings/{key}", s[15].clone());
    tr.insert_route(G, "/users/{id}/settings/*", s[16].clone());

    run(&tr, &[
        (G, "/articles/search", Some(&s[1]), &[], &[]),
        (G, "/articlefun", Some(&s[5]), &[], &[]),
        (G, "/articles/123", Some(&s[0]), &["id"], &["123"]),
        (Method::DELETE, "/articles/123mm", Some(&s[8]), &["slug"], &["123mm"]),
        (G, "/articles/789:delete", Some(&s[8]), &["id"], &["789"]),
        (G, "/articles/789!sup", Some(&s[4]), &["iidd"], &["789"]),
        (G, "/articles/123:sync", Some(&s[2]), &["id", "op"], &["123", "sync"]),
        (G, "/articles/456/posts/1", Some(&s[6]), &["id", "pid"], &["456", "1"]),
        (G, "/articles/456/posts/09/04/1984/juice", Some(&s[7]), &["id", "month", "day", "year", "slug"], &["456", "09", "04", "1984", "juice"]),
        (G, "/articles/456.json", Some(&s[10]), &["id"], &["456"]),
        (G, "/articles/456/data.json", Some(&s[11]), &["id"], &["456"]),
        (G, "/articles/files/file.zip", Some(&s[12]), &["file", "ext"], &["file", "zip"]),
        (G, "/articles/files/photos.tar.gz", Some(&s[12]), &["file", "ext"], &["photos", "tar.gz"]),
        (Method::PUT, "/articles/me", Some(&s[13]), &[], &[]),
        (G, "/articles/me", Some(&s[0]), &["id"], &["me"]),
        (G, "/pages", None, &[], &[]),
        (G, "/pages/", Some(&s[9]), &["*"], &[""]),
        (G, "/pages/yes", Some(&s[9]), &["*"], &["yes"]),
        (G, "/users/1", Some(&s[14]), &["id"], &["1"]),
        (G, "/users/", None, &[], &[]),
        (G, "/users/2/settings/password", Some(&s[15]), &["id", "key"], &["2", "password"]),
        (G, "/users/2/settings/", Some(&s[16]), &["id", "*"], &["2", ""]),
    ]);
}

#[test]
fn tree_regexp() {
    let s: Vec<Handler> = (0..8).map(|_| h()).collect();
    let mut tr = Node::root();
    tr.insert_route(G, "/articles/{rid:^[0-9]{5,6}}", s[7].clone());
    tr.insert_route(G, "/articles/{zid:^0[0-9]+}", s[3].clone());
    tr.insert_route(G, "/articles/{name:^@[a-z]+}/posts", s[4].clone());
    tr.insert_route(G, "/articles/{op:^[0-9]+}/run", s[5].clone());
    tr.insert_route(G, "/articles/{id:^[0-9]+}", s[1].clone());
    tr.insert_route(G, "/articles/{id:^[1-9]+}-{aux}", s[6].clone());
    tr.insert_route(G, "/articles/{slug}", s[2].clone());

    run(&tr, &[
        (G, "/articles", None, &[], &[]),
        (G, "/articles/12345", Some(&s[7]), &["rid"], &["12345"]),
        (G, "/articles/123", Some(&s[1]), &["id"], &["123"]),
        (G, "/articles/how-to-build-a-router", Some(&s[2]), &["slug"], &["how-to-build-a-router"]),
        (G, "/articles/0456", Some(&s[3]), &["zid"], &["0456"]),
        (G, "/articles/@pk/posts", Some(&s[4]), &["name"], &["@pk"]),
        (G, "/articles/1/run", Some(&s[5]), &["op"], &["1"]),
        (G, "/articles/1122", Some(&s[1]), &["id"], &["1122"]),
        (G, "/articles/1122-yes", Some(&s[6]), &["id", "aux"], &["1122", "yes"]),
    ]);
}

#[test]
fn tree_regexp_recursive() {
    let (a, b) = (h(), h());
    let mut tr = Node::root();
    tr.insert_route(G, "/one/{firstId:[a-z0-9-]+}/{secondId:[a-z0-9-]+}/first", a.clone());
    tr.insert_route(G, "/one/{firstId:[a-z0-9-_]+}/{secondId:[a-z0-9-_]+}/second", b.clone());
    run(&tr, &[
        (G, "/one/hello/world/first", Some(&a), &["firstId", "secondId"], &["hello", "world"]),
        (G, "/one/hi_there/ok/second", Some(&b), &["firstId", "secondId"], &["hi_there", "ok"]),
        (G, "/one///first", None, &[], &[]),
        (G, "/one/hi/123/second", Some(&b), &["firstId", "secondId"], &["hi", "123"]),
    ]);
}

#[test]
fn tree_regexp_match_whole_param() {
    let a = h();
    let mut tr = Node::root();
    tr.insert_route(G, "/{id:[0-9]+}", a.clone());
    tr.insert_route(G, "/{x:.+}/foo", a.clone());
    tr.insert_route(G, "/{param:[0-9]*}/test", a.clone());
    for (url, want) in [("/13", true), ("/a13", false), ("/13.jpg", false), ("/a13.jpg", false), ("/a/foo", true), ("//foo", false), ("//test", true)] {
        let mut rctx = RouteContext::default();
        assert_eq!(tr.find_route(&mut rctx, G, url).is_some(), want, "url {url}");
    }
}

#[test]
fn find_pattern() {
    let mut tr = Node::root();
    tr.insert_route(G, "/pages/*", h());
    tr.insert_route(G, "/articles/{id}/*", h());
    tr.insert_route(G, "/articles/{slug}/{uid}/*", h());
    assert!(!tr.find_pattern("/pages"));
    assert!(!tr.find_pattern("/pages*"));
    assert!(tr.find_pattern("/pages/*"));
    assert!(tr.find_pattern("/articles/{id}/*"));
    assert!(tr.find_pattern("/articles/{something}/*"));
    assert!(tr.find_pattern("/articles/{slug}/{uid}/*"));
    assert!(!tr.find_pattern("/pages/x"));
}

#[test]
#[should_panic(expected = "duplicate param key")]
fn duplicate_param_keys_panic() {
    Node::root().insert_route(G, "/{id}/{id}", h());
}
