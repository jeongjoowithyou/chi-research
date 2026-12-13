# chi를 Rust로 다시 짜기

> 원문은 [`site/rust-port.html`](../site/rust-port.html)입니다. 벤치마크 막대 그래프와 파일별 소스 보기는 그 페이지에 있습니다.

## chi의 라우팅 핵심은 Rust로 그대로 옮겨진다. 다만 직역한 코드는 Go보다 느렸다

go-chi/chi의 radix 트리, 미들웨어 체인, Mount를 `http`·`hyper` 1.x 위의 Rust 1,357줄(테스트 제외)로 옮겼습니다. chi의 `tree_test.go` 표를 그대로 옮긴 7개 테스트와 라우터 테스트 19개가 모두 통과합니다. 메모리와 바이너리는 Go보다 작습니다. 반면 요청당 할당과 지연은 한 차례 최적화한 뒤에도 짧은 경로에서 Go보다 큽니다.

- **26/26** 테스트 통과 (트리 7 + 라우터 19)
- **60 ns** 트리 조회, Go 48 ns
- **3.4 MB** hello 서버 유휴 메모리, Go 9.0 MB
- **2.5 MB** strip한 바이너리, Go 6.4 MB
- **6 vs 2** "/" 요청당 힙 할당, Rust 대 Go

| Go | 대응 | 의미 |
|---|---|---|
| `http.Handler` | `Handler(Arc<dyn Fn(Request) -> BoxFuture>)` | 복제 가능한 공유 함수 객체 |
| `context.WithValue(RouteCtxKey, rctx)` | `req.extensions_mut().insert(rctx)` | 키가 값이 아니라 타입 |
| `*Mux (설정과 서빙 겸용)` | `Router(&mut) → build() → Mux` | 설정 단계와 서빙 단계를 타입으로 분리 |
| `*node 포인터 재배선` | `Vec<Node> 소유 + mem::replace` | 노드 분할을 값 이동으로 |
| `sync.Pool` | `없음` | GC가 없어 풀의 이득이 작음 |
| `defer t.tokens <- tok` | `OwnedSemaphorePermit의 Drop` | 스코프 종료가 반납 (RAII) |
| `ctx.Done() 확인 (협력적)` | `future를 drop (강제)` | Timeout이 실제로 작업을 멈춤 |

## Go의 런타임 검사 몇 가지가 Rust에서는 컴파일 오류가 된다

### 설정 단계와 서빙 단계를 타입으로 나눴다

chi는 하나의 `*Mux`를 설정하다가 그대로 서빙에 씁니다. 그래서 "라우트 뒤에 `Use()` 금지", "자기 자신을 Mount 금지(issue #843)" 같은 규칙을 런타임 panic으로 지킵니다. chi-rs에서는 `Router`를 `&mut`로 설정한 뒤 `build(self)`가 그것을 <b>소비(move)</b>해 불변 `Mux`를 만듭니다. `Mux`에는 라우트를 추가하는 메서드가 없으므로 서빙 중 등록은 컴파일되지 않습니다. 자기 자신을 Mount하는 것도 불가능합니다. Mount하려면 먼저 `build()`로 Router를 소비해야 하는데, 같은 Router가 `&mut`로 빌려진 상태에서는 소비할 수 없기 때문입니다.

```rust
pub fn build(self) -> Mux {
    let core = Arc::new(Core {
        tree: self.tree,
        not_found: self.not_found,
        method_not_allowed: self.method_not_allowed,
    });
    let route = Handler::new(move |req| route_http(core.clone(), req));
    Mux { handler: chain(&self.middlewares, route) }
}

pub struct Scope<'r> {
    router: &'r mut Router,   // borrows the router: lives only during setup
    middlewares: Vec<Middleware>,
    has_routes: bool,
}
```

`Scope<'r>`의 `'r`은 수명 매개변수입니다. "이 값은 Router에 대한 가변 빌림보다 오래 살 수 없다"는 제약을 컴파일러가 검사합니다.

### 소유 트리: 노드 분할은 포인터 재배선이 아니라 값 이동

Go 원본은 부모 포인터를 들고 루프를 돌며 `replaceChild`로 링크를 바꿉니다. Rust의 빌림 검사기(borrow checker)는 같은 트리에 대한 가변 참조 두 개(부모와 자식)를 동시에 허용하지 않습니다. 그래서 자식을 `Vec<Node>`로 직접 소유하게 하고, 루프 대신 재귀로 내려가며, 분할은 `std::mem::replace`로 기존 노드를 꺼내고 그 자리에 새 부모를 넣는 방식으로 썼습니다.

```rust
// Split: the shared part becomes a new parent of the old node.
let mid = Node::new_static(&search[..common]);
let mut old = std::mem::replace(&mut self.children[group][i], mid);
old.prefix = old.prefix[common..].to_string();
old.label = old.prefix.as_bytes()[0];
let mid = &mut self.children[group][i];
mid.children[NodeTyp::Static as usize].push(old);
```

Go 원본 (tree.go:209):

```rust
// Split the node
child := &node{
    typ:    ntStatic,
    prefix: search[:commonPrefix],
}
parent.replaceChild(search[0], segTail, child)

// Restore the existing node
n.label = n.prefix[commonPrefix]
n.prefix = n.prefix[commonPrefix:]
child.addChild(n, n.prefix)
```

### 핸들러는 왜 Pin<Box<dyn Future>>인가

`async` 블록은 각각 이름 없는 고유 타입의 future가 됩니다. 서로 다른 핸들러를 한 트리에 담으려면 타입을 지워야(type erasure) 하므로 `dyn Future`로 만들고, 크기를 컴파일 타임에 알 수 없으니 `Box`로 힙에 둡니다. `Pin`은 future가 자기 내부를 가리키는 참조(자기 참조 구조)를 가질 수 있어 메모리에서 옮기면 안 된다는 표시입니다. 대가는 호출마다 힙 할당 1회입니다.

```rust
pub type BoxFuture = Pin<Box<dyn Future<Output = Response> + Send>>;

#[derive(Clone)]
pub struct Handler(Arc<dyn Fn(Request) -> BoxFuture + Send + Sync>);

pub type Middleware = Arc<dyn Fn(Handler) -> Handler + Send + Sync>;

pub fn chain(middlewares: &[Middleware], endpoint: Handler) -> Handler {
    middlewares.iter().rev().fold(endpoint, |h, mw| mw(h))
}
```

### context 대신 Extensions

`http::Extensions`는 `TypeId`(타입마다 컴파일러가 부여하는 고유 식별자)를 키로 하는 해시맵입니다. Go의 `ctx.Value`는 컨텍스트 노드 사슬을 깊이만큼 거슬러 올라가지만, 여기서는 해시 조회 한 번입니다. 넣을 값은 `Clone + Send + Sync + 'static`을 만족해야 합니다. 즉 스레드 사이로 옮기거나 공유해도 안전하고, 빌린 참조를 품지 않은 값이어야 합니다.

```rust
// chi (Go): a chain of context nodes, walked on every lookup
r = r.WithContext(context.WithValue(r.Context(), RouteCtxKey, rctx))
rctx, _ := r.Context().Value(RouteCtxKey).(*Context)

// chi-rs: a map keyed by the value's type
req.extensions_mut().insert(RouteContext::default());
let rctx = req.extensions().get::<RouteContext>();
```

### Timeout은 실제로 멈춘다

Rust의 future는 누군가 `poll`할 때만 진행하는 상태 기계입니다. `tokio::time::timeout`이 기한을 넘기면 안쪽 future를 drop하고, 그 future는 다음 `.await` 지점에서 더 이상 실행되지 않습니다. Go는 핸들러가 `ctx.Done()`을 확인하지 않으면 끝까지 돌기 때문에, 이 동작은 원본보다 강한 보장입니다. `timeout_drops_slow_handler` 테스트가 drop 이후 핸들러의 후속 코드가 실행되지 않음을 확인합니다. 단, `.await` 없이 CPU를 쓰는 구간은 끊을 수 없습니다.

```rust
pub fn timeout(limit: Duration) -> Middleware {
    mw(move |next: Handler| {
        Handler::new(move |req: Request| {
            let fut = next.call(req);
            async move {
                match tokio::time::timeout(limit, fut).await {
                    Ok(res) => res,
                    Err(_) => status(504), // `fut` is dropped here
                }
            }
        })
    })
}
```

### 코드 리뷰로 고친 것

공개 전 독립 리뷰에서 나온 차이를 테스트로 재현한 뒤 고쳤습니다. (1) chi는 디코딩된 `r.URL.Path`로 라우팅하고, 다시 인코딩했을 때 원문과 다를 때(`%2F` 등)만 `RawPath`를 씁니다. 처음 포트는 항상 인코딩된 경로를 써서 `/users/john%20doe`의 값이 `john%20doe`였습니다. 이제 Go와 같은 규칙으로 디코딩합니다. (2) 바이트 단위 공통 접두사가 UTF-8 문자 중간을 자르면(`/é`와 `/è`) 등록 시 panic했습니다. `label`을 첫 문자로 바꾸고 분할 지점을 문자 경계로 맞췄습니다. (3) 요청 메서드를 대소문자 구분 없이 받던 것을 chi처럼 구분하게 했습니다. (4) NotFound/MethodNotAllowed 상속을 Mount 지점에만 적용했습니다.

### Throttle: defer 대신 Drop

Go 원본은 버퍼 채널에서 토큰을 받고 `defer`로 돌려줍니다. Rust에서는 `tokio::sync::Semaphore`의 permit이 스코프를 벗어날 때 `Drop`이 자동으로 반납합니다(RAII: 자원 수명을 값의 수명에 묶는 기법). 반납을 잊는 실수가 구조적으로 생기지 않습니다.

```rust
let Ok(_in_backlog) = backlog_tokens.try_acquire_owned() else {
    return text(429, "Server capacity exceeded.");
};
let _running = match tokio::time::timeout(wait, tokens.acquire_owned()).await {
    Ok(Ok(permit)) => permit,
    _ => return text(429, "Timed out while waiting for a pending request to complete."),
};
next.call(req).await
// _running and _in_backlog are dropped here: both permits go back
```

## 직역은 Go보다 느렸고, 할당을 줄이자 긴 경로에서는 Go를 앞섰다

chi의 `BenchmarkMux`와 같은 라우트, 같은 경로입니다. Rust는 전역 할당자를 감싸 할당 횟수를 셌고(`-benchmem`에 해당), 요청·응답 생성 비용(약 130 ns, 6회 할당)은 따로 재서 뺐습니다. Go 벤치마크는 요청 객체를 재사용하기 때문입니다. Go 1.25.5와 Rust 1.100.0(`--release`), Apple M4 Pro에서 측정했으며 수치는 기계마다 다릅니다.

| 경로 | Go chi | Rust 직역 | Rust 개선 |
|---|---:|---:|---:|
| `/` | 92 ns · 2 alloc | 167 ns · 9 alloc | 134 ns · 6 alloc |
| `/hi` | 99 ns · 2 alloc | 177 ns · 9 alloc | 145 ns · 6 alloc |
| `/hi-post (405)` | 178 ns · 2 alloc | 177 ns · 7 alloc | 154 ns · 6 alloc |
| `/sup/123/and/this` | 217 ns · 4 alloc | 371 ns · 21 alloc | 228 ns · 10 alloc |
| `/sup/123/foo/this` | 254 ns · 4 alloc | 441 ns · 25 alloc | 259 ns · 11 alloc |
| `/sharing/z/aBc` | 323 ns · 5 alloc | 517 ns · 28 alloc | 309 ns · 12 alloc |
| `/sharing/z/aBc/twitter` | 445 ns · 7 alloc | 636 ns · 33 alloc | 382 ns · 14 alloc |
| `/sharing/z/aBc/direct` | 660 ns · 9 alloc | 781 ns · 40 alloc | 467 ns · 16 alloc |
| `/sharing/z/aBc/direct/download` | 721 ns · 10 alloc | 862 ns · 45 alloc | 516 ns · 18 alloc |


### 직역에서 고친 네 가지

<b>1. 파라미터 키를 `Arc<str>`로.</b> 트리에 저장된 키를 요청마다 `String`으로 복사하던 것을 참조 카운트 증가로 바꿨습니다.

<b>2. 이중 목록 제거.</b> chi는 현재 라우터의 `routeParams`를 따로 모았다가 `URLParams`로 복사합니다. 처음부터 `URLParams`에 쌓고, 현재 라우터 몫은 시작 인덱스 `params_start`로 가리키게 했습니다.

<b>3. 이중 boxing 제거.</b> 이미 `BoxFuture`를 돌려주는 클로저(Mount, 하위 Mux 호출)를 `Handler::new`로 감싸면 Box를 한 번 더 씌웁니다. `Handler::from_boxed`를 추가했습니다.

<b>4. 경로 복사 제거.</b> 요청을 `into_parts()`로 나누면 URI와 Extensions가 서로 다른 필드라 동시에 빌릴 수 있어, 경로 문자열을 복사하지 않아도 됩니다.

### 그래도 짧은 경로에서 Go보다 할당이 많은 이유

코드를 읽어 추정한 "/" 요청의 할당 6회는 다음과 같습니다. Extensions의 첫 삽입이 맵 상자, 해시 테이블, 값 상자로 3회, 라우팅 future와 핸들러 future의 Box가 2회, 패턴 목록 `Vec`의 첫 push가 1회입니다.

Go chi는 `sync.Pool`로 Context를 재사용하고, 파라미터 값을 원본 경로의 부분 문자열로 둡니다. Go 문자열은 (포인터, 길이) 쌍이라 잘라내도 복사가 없기 때문입니다. Rust에서 같은 효과를 내려면 값을 `&str`로 빌려 요청의 수명에 묶거나 범위(`Range<usize>`)로 저장해야 하는데, 서브라우터가 경로를 바꾸는 구조와 맞물려 API가 복잡해집니다. 이 포트에서는 거기까지 하지 않았습니다.

`BenchmarkTreeGet`(트리 조회만): **Go 48 ns · 0 alloc**, **Rust 60 ns · 2 alloc**. 2회는 파라미터 값 두 개의 `String`입니다.

### 운영 지표 (hello 서버 하나, 같은 기계)

| 지표 | Go chi | chi-rs | 비고 |
|---|---|---|---|
| 유휴 RSS | 9.0 MB | 3.4 MB | RSS: 프로세스가 실제로 점유한 물리 메모리 |
| 요청 2,000회 후 RSS | 15.6 MB | 5.0 MB | curl 순차 요청 |
| 실행 파일 (strip) | 6.4 MB | 2.5 MB | Go `-ldflags="-s -w"`, Rust `strip` |
| 실행 파일 (기본) | 9.3 MB | 3.3 MB |  |
| 첫 응답까지 | 약 50 ms | 약 25 ms | 프로세스 실행부터 첫 curl 성공까지, 측정 오차 큼 |
| 클린 빌드 (벽시계 / CPU) | 3.3 s / 12.3 s | 4.1 s / 28.5 s | Go는 빌드 캐시를 비운 상태, Rust는 의존 크레이트 34개(개발용 포함)를 함께 컴파일 |
| 정규식 `{v:(a+)+}`에 27자 경로 | 0.000 ms | 0.002 ms | 둘 다 선형 시간 엔진(RE2, regex 크레이트). Go는 regexp 패키지로 직접 측정 |

## 장단점: 자원은 아끼고, 코드와 빌드는 무거워진다

### Rust로 옮겨서 얻는 것

- **메모리와 배포 크기.** 유휴 RSS가 Go의 약 38%(3.4 MB 대 9.0 MB), strip한 바이너리가 약 39%(2.5 MB 대 6.4 MB)입니다. GC 런타임과 그 힙 여유분이 없기 때문입니다.
- **GC 일시 정지가 없음.** 메모리는 값의 수명이 끝나는 지점에서 즉시 해제됩니다. GC 주기에 따른 지연 꼬리(tail latency: 상위 백분위 응답 시간)의 출렁임이 원천적으로 없습니다. 할당 자체의 비용은 그대로 남습니다.
- **런타임 규칙의 컴파일 타임화.** 서빙 중 라우트 추가, 자기 Mount, 스레드 간 공유 안전성(`Mux: Send + Sync`)을 컴파일러가 검사합니다. Go의 `var _ Router = &Mux{}`보다 넓은 범위입니다.
- **진짜 취소.** Timeout이 기한을 넘긴 핸들러의 실행을 실제로 중단합니다. Go에서는 핸들러가 협조해야만 멈춥니다.
- **결정적 순서.** 엔드포인트를 `BTreeMap`에, 허용 메서드를 비트 집합에 두어 `Allow` 헤더 순서가 항상 같습니다. Go 맵의 무작위 순회 때문에 생긴 RouteHeaders 버그(#1264) 같은 종류가 생기기 어렵습니다.
- **긴 경로의 처리량.** 할당을 줄인 뒤 서브라우터 두 단계를 거치는 경로에서는 Go보다 빨랐습니다(516 ns 대 721 ns).

### 잃는 것과 비용

- **직역은 빨라지지 않는다.** 처음 옮긴 코드는 모든 경로에서 Go보다 느렸고 할당이 3.5~6.3배였습니다. Rust의 속도는 언어가 아니라 할당을 의식한 설계에서 나오며, 고친 뒤에도 짧은 경로는 Go보다 할당이 많습니다(6회 대 2회).
- **타입 시그니처의 무게.** `Pin<Box<dyn Future + Send>>`, `Fn + Send + Sync + 'static` 같은 경계가 API 전체에 퍼집니다. 클로저 안에서 `let next = next.clone();`을 반복해야 하는 것처럼, Go에서는 없던 의식이 생깁니다.
- **표준 라이브러리에 HTTP 서버가 없음.** chi는 `net/http`만 씁니다. Rust에서는 hyper, tokio, http, regex 등 전이 의존 크레이트 34개가 필요합니다. 공급망과 버전 관리 부담이 생깁니다.
- **빌드 비용.** 클린 빌드 CPU 시간이 Go의 약 2.3배(28.5 s 대 12.3 s)입니다. 증분 빌드는 1초 미만이지만 CI(지속적 통합 서버)에서 캐시가 없으면 체감됩니다.
- **async의 경계.** 핸들러는 반드시 future를 돌려줘야 하므로 동기 코드와 비동기 코드의 구분(이른바 함수 색깔 문제)이 API 설계에 스며듭니다. Go는 모든 코드가 고루틴 위에서 같은 방식으로 블록합니다.
- **옮기지 않은 범위.** `Walk`, `Find`/`Match`, `RegisterMethod`, `r.PathValue` 연동, middleware 패키지(31개 파일)에서는 Logger, Recoverer, RequestID, Timeout, Throttle, WithValue 여섯 가지만 옮겼습니다. 학습용 포트이며 실서비스 검증을 거치지 않았습니다.

## 언제 고를까: 메모리가 비싼 곳, 그리고 이미 Rust인 곳

<b>Rust 포트가 맞는 경우.</b> 인스턴스 수가 많아 메모리 단가가 비용을 좌우하는 서비스, 사이드카나 엣지처럼 바이너리 크기와 상주 메모리가 제약인 환경, 그리고 이미 Rust로 된 코드베이스입니다. 실제로는 이 포트를 쓰기보다 같은 설계를 따르는 axum(tower 기반)이나 matchit(radix 라우터) 같은 성숙한 크레이트를 쓰는 편이 낫습니다. 이 포트의 가치는 그 크레이트들이 왜 그런 모양인지 이해하는 데 있습니다.

<b>Go에 남는 편이 나은 경우.</b> 팀이 Go에 익숙하고, 요청당 수백 나노초 차이가 비즈니스 로직과 I/O 대기에 묻히는 일반적인 API 서버입니다. 이 측정에서 짧은 경로는 Go가 더 빨랐고, 빌드와 의존성은 Go가 훨씬 가볍습니다.

## 실행

```sh
cargo test                                  # 트리 7 + 라우터 19
cargo run --example hello                   # :3333, 그다음 curl localhost:3333/articles/42
cargo run --release --example bench         # BenchmarkMux, BenchmarkTreeGet 대응
cargo run --release --example redos         # (a+)+ 경로에 대한 정규식 시간
```

## 전체 소스

소스는 저장소의 [`rust/`](../rust/)에 있습니다. 같은 경로로 저장하면 그대로 빌드됩니다. 라이선스는 원본 chi와 같은 MIT입니다.


원본: go-chi/chi v5, 커밋 7a71d40. 측정: 2026-12-13, Apple M4 Pro, Go 1.25.5, Rust 1.100.0, macOS. 학습용 포트이며 chi 프로젝트의 공식 결과물이 아닙니다.
