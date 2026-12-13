//! Rough counterpart of chi's BenchmarkMux: same routes, same paths.
//! cargo run --release --example bench
//! A counting global allocator reports allocations per request, like -benchmem.
use chi_rs::{Router, Routes, text};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

struct Counting;
static ALLOCS: AtomicU64 = AtomicU64::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static GLOBAL: Counting = Counting;

fn main() {
    let mut mx = Router::new();
    mx.get("/", |_| async { text(200, "") });
    mx.get("/hi", |_| async { text(200, "") });
    mx.post("/hi-post", |_| async { text(200, "") });
    mx.get("/sup/{id}/and/{this}", |_| async { text(200, "") });
    mx.get("/sup/{id}/{bar:foo}/{this}", |_| async { text(200, "") });
    mx.route("/sharing/{x}/{hash}", |mx| {
        mx.get("/", |_| async { text(200, "") });
        mx.get("/{network}", |_| async { text(200, "") });
        mx.get("/twitter", |_| async { text(200, "") });
        mx.route("/direct", |mx| {
            mx.get("/", |_| async { text(200, "") });
            mx.get("/download", |_| async { text(200, "") });
        });
    });
    let mux = mx.build();

    chi_rs::bench_tree_get(100_000);
    let a0 = ALLOCS.load(Relaxed);
    let ns = chi_rs::bench_tree_get(5_000_000);
    println!("TreeGet /ping/123/456: {ns:.1} ns/op  {:.2} allocs/op", (ALLOCS.load(Relaxed) - a0) as f64 / 5_000_000.0);
    let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();

    let paths = [
        "/", "/hi", "/hi-post", "/sup/123/and/this", "/sup/123/foo/this", "/sharing/z/aBc",
        "/sharing/z/aBc/twitter", "/sharing/z/aBc/direct", "/sharing/z/aBc/direct/download",
    ];
    const N: u64 = 1_000_000;
    let new_req = |p: &str| http::Request::get(p).body(chi_rs::body("")).unwrap();

    // Baseline: building the request and the empty response the handler returns,
    // which Go's benchmark does not pay for. Subtracted below.
    let (base_ns, base_allocs) = rt.block_on(async {
        let a0 = ALLOCS.load(Relaxed);
        let t = Instant::now();
        for _ in 0..N {
            std::hint::black_box((new_req("/"), text(200, "")));
        }
        (t.elapsed().as_nanos() as f64 / N as f64, (ALLOCS.load(Relaxed) - a0) as f64 / N as f64)
    });
    println!("baseline (request + response construction): {base_ns:.1} ns, {base_allocs:.1} allocs");

    for p in paths {
        let (ns, allocs) = rt.block_on(async {
            for _ in 0..10_000 {
                mux.serve(new_req(p)).await;
            }
            let a0 = ALLOCS.load(Relaxed);
            let t = Instant::now();
            for _ in 0..N {
                std::hint::black_box(mux.serve(new_req(p)).await);
            }
            (t.elapsed().as_nanos() as f64 / N as f64, (ALLOCS.load(Relaxed) - a0) as f64 / N as f64)
        });
        println!("{p:<34} {:>7.1} ns/op  {:>5.1} allocs/op", ns - base_ns, allocs - base_allocs);
    }
}
