use chi_rs::{Handler, Mux, Request, Router, Routes, middleware, route_context, text, url_param};
use http_body_util::BodyExt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

async fn call(m: &Mux, method: &str, path: &str) -> (u16, String, Vec<String>) {
    let req = http::Request::builder().method(method).uri(path).body(chi_rs::body("")).unwrap();
    let res = m.serve(req).await;
    let status = res.status().as_u16();
    let allow = res.headers().get_all("allow").iter().map(|v| v.to_str().unwrap().to_string()).collect();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap(), allow)
}

fn param_echo(key: &'static str) -> impl Fn(Request) -> std::future::Ready<chi_rs::Response> + Send + Sync + 'static {
    move |req: Request| std::future::ready(text(200, format!("{key}={}", url_param(&req, key).unwrap_or("-"))))
}

fn articles() -> Mux {
    let mut r = Router::new();
    r.get("/articles", |_| async { text(200, "list") });
    r.post("/articles", |_| async { text(201, "created") });
    r.get("/articles/{slug:[a-z-]+}", param_echo("slug"));
    r.get("/articles/{id}", param_echo("id"));
    r.get("/articles/{id}/comments", param_echo("id"));
    r.build()
}

#[tokio::test]
async fn regexp_beats_param_and_backtracks() {
    let m = articles();
    assert_eq!(call(&m, "GET", "/articles/hello").await.1, "slug=hello");
    assert_eq!(call(&m, "GET", "/articles/42").await.1, "id=42");
    // regexp node matches "hello" first, finds no "/comments" under it,
    // backtracks, and the param node takes over.
    assert_eq!(call(&m, "GET", "/articles/hello/comments").await.1, "id=hello");
}

#[tokio::test]
async fn method_not_allowed_lists_allow() {
    let m = articles();
    let (status, _, allow) = call(&m, "DELETE", "/articles/42").await;
    assert_eq!(status, 405);
    assert_eq!(allow, vec!["GET"]);
    let (status, _, allow) = call(&m, "PUT", "/articles").await;
    assert_eq!(status, 405);
    assert_eq!(allow, vec!["GET", "POST"]);
    assert_eq!(call(&m, "POST", "/articles").await.0, 201);
}

#[tokio::test]
async fn default_not_found() {
    let (status, body, _) = call(&articles(), "GET", "/nope").await;
    assert_eq!((status, body.as_str()), (404, "404 page not found\n"));
}

#[tokio::test]
async fn middleware_runs_outermost_first() {
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let tag = |name: &'static str, log: Arc<Mutex<Vec<String>>>| {
        chi_rs::middleware(move |next: Handler| {
            let log = log.clone();
            Handler::new(move |req| {
                let (next, log) = (next.clone(), log.clone());
                async move {
                    log.lock().unwrap().push(format!("{name}>"));
                    let res = next.call(req).await;
                    log.lock().unwrap().push(format!("<{name}"));
                    res
                }
            })
        })
    };
    let mut r = Router::new();
    r.middleware(tag("A", log.clone()));
    r.middleware(tag("B", log.clone()));
    let l = log.clone();
    r.get("/", move |_| {
        l.lock().unwrap().push("h".into());
        async { text(200, "") }
    });
    call(&r.build(), "GET", "/").await;
    assert_eq!(*log.lock().unwrap(), ["A>", "B>", "h", "<B", "<A"]);
}

#[test]
#[should_panic(expected = "all middlewares must be defined before routes")]
fn middleware_after_route_panics() {
    let mut r = Router::new();
    r.get("/", |_| async { text(200, "") });
    r.middleware(middleware::logger());
}

fn add_header(name: &'static str) -> chi_rs::Middleware {
    chi_rs::middleware(move |next: Handler| {
        Handler::new(move |req| {
            let fut = next.call(req);
            async move {
                let mut res = fut.await;
                res.headers_mut().insert(name, "yes".parse().unwrap());
                res
            }
        })
    })
}

#[tokio::test]
async fn group_and_with_scope_middlewares() {
    let mut r = Router::new();
    r.get("/public", |_| async { text(200, "") });
    r.group(|g| {
        g.middleware(add_header("x-auth"));
        g.get("/private", |_| async { text(200, "") });
    });
    r.with([add_header("x-once")]).get("/once", |_| async { text(200, "") });
    let m = r.build();

    let has = |res: &chi_rs::Response, h: &str| res.headers().contains_key(h);
    let req = |p: &str| http::Request::get(p).body(chi_rs::body("")).unwrap();
    assert!(!has(&m.serve(req("/public")).await, "x-auth"));
    assert!(has(&m.serve(req("/private")).await, "x-auth"));
    assert!(has(&m.serve(req("/once")).await, "x-once"));
    assert!(!has(&m.serve(req("/private")).await, "x-once"));
}

#[tokio::test]
async fn route_mounts_subrouter_and_stacks_patterns() {
    let mut r = Router::new();
    r.route("/admin", |a| {
        a.get("/users/{id}", |req: Request| async move {
            let rc = route_context(&req).unwrap();
            text(200, format!("{} {}", rc.route_pattern(), url_param(&req, "id").unwrap()))
        });
    });
    let m = r.build();
    assert_eq!(call(&m, "GET", "/admin/users/7").await.1, "/admin/users/{id} 7");
    assert_eq!(call(&m, "GET", "/admin").await.0, 404);
}

#[tokio::test]
async fn subrouter_inherits_not_found() {
    let mut r = Router::new();
    r.not_found(|_| async { text(404, "custom") });
    r.route("/admin", |a| a.get("/", |_| async { text(200, "admin") }));
    let m = r.build();
    assert_eq!(call(&m, "GET", "/admin/nope").await.1, "custom");
    assert_eq!(call(&m, "GET", "/elsewhere").await.1, "custom");
    assert_eq!(call(&m, "GET", "/admin").await.1, "admin");
}

#[test]
#[should_panic(expected = "existing path")]
fn mounting_twice_panics() {
    let mut r = Router::new();
    r.mount("/api", Router::new().build());
    r.mount("/api", Router::new().build());
}

#[tokio::test]
async fn method_prefixed_pattern_and_regexp_braces() {
    let mut r = Router::new();
    r.handle("POST /items", |_: Request| async { text(201, "") });
    r.get(r"/n/{id:\d{3}}", param_echo("id"));
    let m = r.build();
    assert_eq!(call(&m, "POST", "/items").await.0, 201);
    assert_eq!(call(&m, "GET", "/items").await.0, 405);
    assert_eq!(call(&m, "GET", "/n/123").await.1, "id=123");
    assert_eq!(call(&m, "GET", "/n/12").await.0, 404);
}

#[tokio::test]
async fn recoverer_turns_panic_into_500() {
    let mut r = Router::new();
    r.middleware(middleware::recoverer());
    r.get("/boom", |_| async { panic!("boom") });
    assert_eq!(call(&r.build(), "GET", "/boom").await.0, 500);
}

#[tokio::test(start_paused = true)]
async fn timeout_drops_slow_handler() {
    let finished = Arc::new(Mutex::new(false));
    let f = finished.clone();
    let mut r = Router::new();
    r.middleware(middleware::timeout(Duration::from_millis(50)));
    r.get("/slow", move |_| {
        let f = f.clone();
        async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            *f.lock().unwrap() = true; // never reached: the future is dropped
            text(200, "")
        }
    });
    assert_eq!(call(&r.build(), "GET", "/slow").await.0, 504);
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert!(!*finished.lock().unwrap());
}

#[tokio::test]
async fn throttle_rejects_over_limit() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let g = gate.clone();
    let mut r = Router::new();
    r.middleware(middleware::throttle(1));
    r.get("/", move |_| {
        let g = g.clone();
        async move {
            g.notified().await;
            text(200, "")
        }
    });
    let m = r.build();
    let first = tokio::spawn({
        let m = m.clone();
        async move { call(&m, "GET", "/").await.0 }
    });
    tokio::task::yield_now().await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(call(&m, "GET", "/").await.0, 429);
    gate.notify_one();
    assert_eq!(first.await.unwrap(), 200);
}

#[tokio::test]
async fn request_id_and_with_value() {
    #[derive(Clone)]
    struct Tenant(&'static str);
    let mut r = Router::new();
    r.middleware(middleware::request_id());
    r.middleware(middleware::with_value(Tenant("acme")));
    r.get("/", |req: Request| async move {
        let id = middleware::get_req_id(&req).unwrap().to_string();
        let t = req.extensions().get::<Tenant>().unwrap().0;
        text(200, format!("{t} {}", id.ends_with("-000001") || id.contains('-')))
    });
    assert_eq!(call(&r.build(), "GET", "/").await.1, "acme true");
}

#[test]
fn mux_is_send_sync_clone() {
    fn assert_traits<T: Send + Sync + Clone + 'static>() {}
    assert_traits::<Mux>(); // the compile-time analogue of `var _ Router = &Mux{}`
}

// ---- regressions from code review -----------------------------------------

#[tokio::test]
async fn non_ascii_routes_sharing_a_lead_byte() {
    // "é" is C3 A9 and "è" is C3 A8: a byte-level split would cut a char.
    let mut r = Router::new();
    r.get("/é", |_| async { text(200, "e-acute") });
    r.get("/è", |_| async { text(200, "e-grave") });
    let m = r.build();
    assert_eq!(call(&m, "GET", "/%C3%A9").await.1, "e-acute");
    assert_eq!(call(&m, "GET", "/%C3%A8").await.1, "e-grave");
}

#[tokio::test]
async fn path_is_decoded_like_go_url_path() {
    let mut r = Router::new();
    r.get("/users/{name}", param_echo("name"));
    r.get("/files/{f}", param_echo("f"));
    r.get("/café", |_| async { text(200, "cafe") });
    let m = r.build();
    assert_eq!(call(&m, "GET", "/users/john%20doe").await.1, "name=john doe");
    assert_eq!(call(&m, "GET", "/caf%C3%A9").await.1, "cafe");
    // "%2F" makes Go keep RawPath, so the slash does not split the segment.
    assert_eq!(call(&m, "GET", "/files/a%2Fb").await.1, "f=a%2Fb");
}

#[tokio::test]
async fn request_method_is_case_sensitive() {
    let mut r = Router::new();
    r.get("/", |_| async { text(200, "") });
    assert_eq!(call(&r.build(), "get", "/").await.0, 405);
}

#[tokio::test]
async fn not_found_is_inherited_only_through_mount() {
    let mut r = Router::new();
    r.not_found(|_| async { text(404, "custom") });
    r.handle("/raw/*", Router::new().build());
    r.mount("/mounted", Router::new().build());
    let m = r.build();
    assert_eq!(call(&m, "GET", "/raw/x").await.1, "404 page not found\n");
    assert_eq!(call(&m, "GET", "/mounted/x").await.1, "custom");
}
