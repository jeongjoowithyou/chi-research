//! cargo run --example hello   then   curl localhost:3333/articles/42
use chi_rs::{BoxError, Request, Router, Routes, from_hyper, middleware, text, url_param};
use hyper::{server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use std::convert::Infallible;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    let mut r = Router::new();
    r.middleware(middleware::request_id());
    r.middleware(middleware::logger());
    r.middleware(middleware::recoverer());

    r.get("/", |_| async { text(200, "root.") });
    r.route("/articles", |a| {
        a.get("/", |_| async { text(200, "article list") });
        a.get("/{id}", |req: Request| async move {
            text(200, format!("article {}", url_param(&req, "id").unwrap_or("")))
        });
    });
    let mux = r.build();

    let listener = TcpListener::bind("127.0.0.1:3333").await?;
    eprintln!("listening on http://127.0.0.1:3333");
    loop {
        let (stream, _) = listener.accept().await?;
        let mux = mux.clone();
        // One task per connection, like net/http's goroutine per connection.
        tokio::spawn(async move {
            let svc = service_fn(move |req| {
                let mux = mux.clone();
                async move { Ok::<_, Infallible>(mux.serve(from_hyper(req)).await) }
            });
            if let Err(e) = http1::Builder::new().serve_connection(TokioIo::new(stream), svc).await {
                eprintln!("connection error: {e}");
            }
        });
    }
}
