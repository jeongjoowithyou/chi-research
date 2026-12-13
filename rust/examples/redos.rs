//! The same pathological route as the TS port's ReDoS check.
use chi_rs::{Router, Routes, text};
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut r = Router::new();
    r.get("/x/{v:(a+)+}", |_| async { text(200, "ok") });
    let m = r.build();
    for n in [20, 26, 60_000] {
        let t = std::time::Instant::now();
        let req = http::Request::get(format!("/x/{}b", "a".repeat(n))).body(chi_rs::body("")).unwrap();
        let res = m.serve(req).await;
        println!("n={n} status={} {:.3} ms", res.status().as_u16(), t.elapsed().as_secs_f64() * 1e3);
    }
}
