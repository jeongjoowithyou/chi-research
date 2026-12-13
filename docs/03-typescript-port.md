# chi를 TypeScript로 다시 짜기 (Bun·Node)

> 원문은 [`site/typescript-port.html`](../site/typescript-port.html)입니다. 벤치마크 막대 그래프와 파일별 소스 보기는 그 페이지에 있습니다.

## chi는 TypeScript 974줄로 옮겨져 Bun과 Node에서 같은 코드로 돈다. 대가는 속도와 메모리다

go-chi/chi의 radix 트리, 미들웨어 체인, Mount를 웹 표준 `Request`/`Response`(Fetch API) 위의 TypeScript로 옮겼습니다. 런타임 의존성은 없고 빌드 단계도 없습니다. chi의 `tree_test.go` 표 7개와 라우터 테스트 16개, Node 어댑터 테스트 2개가 Node 25와 Bun 1.3 양쪽에서 수정 없이 통과합니다. 반면 트리 조회는 Go보다 5~7배 느리고, 유휴 메모리는 4~10배이며, 정규식 라우트는 ReDoS에 노출됩니다.

- **25/25** 테스트 통과, Node와 Bun 각각
- **0** 런타임 의존성 (개발용 타입만)
- **254 / 334 ns** 트리 조회 Node / Bun, Go 48 ns
- **88 / 39 MB** 유휴 메모리 Node / Bun, Go 9.0 MB
- **292 ms** 27자 경로 하나의 정규식 시간 (Node), Go 0.000 ms

| Go | 대응 | 의미 |
|---|---|---|
| `http.Handler` | `(req: Request) => Response \| Promise<Response>` | 응답을 쓰지 않고 값으로 반환 |
| `context.WithValue(RouteCtxKey, rctx)` | `WeakMap<Request, RouteContext>` | 요청 객체를 키로 한 곁 테이블 |
| `*Mux, *node 포인터` | `class Mux, 객체 참조` | Go 코드를 거의 줄 단위로 옮김 |
| `sync.Pool` | `없음` | 세대별 GC가 단명 객체를 싸게 회수 |
| `map 순회 (무작위)` | `Map 순회 (삽입 순서)` | 순서가 명세로 보장됨 |
| `고루틴 + 채널 세마포어` | `단일 이벤트 루프 + Promise 대기열` | 락이 필요 없지만 CPU 한 개 |
| `regexp (RE2, 선형 시간)` | `RegExp (백트래킹)` | 최악 지수 시간 |

## Go 코드의 모양은 거의 그대로 옮겨지고, 요청 모델이 달라진다

JavaScript 객체는 참조로 전달되므로 Go의 포인터 조작(`replaceChild`로 링크 바꾸기, 인라인 Mux가 부모의 트리를 공유하기)이 그대로 옮겨집니다. `tree.ts`는 `tree.go`와 함수 단위로 대응합니다. 달라진 것은 요청과 응답을 다루는 방식입니다.

### Fetch API: 하나의 핸들러, 두 런타임

Fetch API는 브라우저의 `fetch()`가 쓰는 `Request`/`Response` 클래스 명세(WHATWG)입니다. Bun의 `Bun.serve`는 이 형식의 함수를 그대로 받고, Node의 `node:http`는 자체 객체를 쓰므로 40줄짜리 어댑터(`node-adapter.ts`)가 양방향으로 변환합니다. `fetch`를 화살표 함수 속성으로 정의한 것은 `this` 바인딩 없이 넘길 수 있게 하기 위해서입니다.

```ts
// ServeHTTP. An arrow-function property, so it can be passed unbound:
// Bun.serve({ fetch: mux.fetch })
fetch = (req: Request): Response | Promise<Response> => {
  if (this.handler === null) return this.notFound_()(req);
  if (routeContext(req) !== undefined) return this.handler(req); // mounted sub-router
  attachContext(req, new RouteContext());
  return this.handler(req);
};
```

### context 대신 WeakMap

`WeakMap`은 키 객체에 대한 참조를 GC가 "살아 있음"으로 세지 않는 맵입니다. 요청 객체가 수거되면 항목도 사라지므로 Go의 `Reset`과 Pool 반납이 필요 없습니다. 대신 키가 객체 정체성이어서, 미들웨어가 `new Request(req, init)`로 요청을 새로 만들면 라우팅 컨텍스트를 잃습니다. 이를 위해 `derive()`를 두었고, 이 규칙은 타입 검사로 강제되지 않습니다.

```ts
const contexts = new WeakMap<Request, RouteContext>();

export function routeContext(req: Request): RouteContext | undefined {
  return contexts.get(req);
}

// Middlewares that replace the Request must carry the context over,
// since the WeakMap is keyed by object identity.
export function derive(from: Request, to: Request): Request {
  const rctx = contexts.get(from);
  if (rctx) contexts.set(to, rctx);
  return to;
}
```

### 응답을 반환하는 모델

Go 핸들러는 `w`에 써 넣기 때문에, 상태 코드를 알고 싶은 미들웨어는 Writer를 감싸야 하고 chi는 이를 위해 래퍼 타입 6개를 둡니다. TS 핸들러는 `Response` 값을 돌려주므로 상태 코드가 그냥 필드입니다. 반대로 Fetch 명세에서 응답 헤더가 변경 불가(immutable)로 표시된 경우가 있어, 헤더를 추가하는 미들웨어는 새 `Response`로 감싸야 합니다.

```ts
// Go: the handler writes into w; a wrapper must intercept writes
// (middleware/wrap_writer.go, 6 wrapper types) to learn the status.
// TS: the handler returns a value, so the status is just a field.
export const logger: Middleware = (next) => async (req) => {
  const start = performance.now();
  const res = await next(req);
  console.error(`${req.method} ${new URL(req.url).pathname} -> ${res.status}`);
  return res;
};

// The other side: Response headers may be immutable, so a middleware
// that adds a header builds a new Response around the same body.
const out = new Response(res.body, res);
out.headers.set("x-auth", "yes");
```

### Throttle: 락 없는 세마포어

JavaScript는 한 시점에 한 실행 흐름만 돌고, 다른 코드는 `await` 지점에서만 끼어듭니다. 그래서 카운터 증감에 락이나 원자적 연산이 필요 없습니다. 대기는 Promise의 `resolve` 함수를 대기열에 넣는 방식으로 구현하고, `finally`가 Go의 `defer` 역할을 합니다.

```ts
const release = () => {
  const wake = waiters.shift();
  if (wake) wake(); // hand the slot straight to the next waiter
  else running--;
};
// …
if (running < limit) {
  running++;          // no lock: only one JS frame runs at a time
} else {
  queued++;
  const got = await new Promise<boolean>((resolve) => { /* push to waiters, or time out */ });
  queued--;
  if (!got) return status(429, "Timed out while waiting for a pending request to complete.");
}
try {
  return await next(req);
} finally {
  release();          // the role `defer t.tokens <- tok` plays in Go
}
```

### Timeout은 Go와 같은 협력적 취소

JavaScript에는 실행 중인 async 함수를 밖에서 멈추는 수단이 없습니다. `Promise.race`로 504를 먼저 돌려줄 수 있을 뿐, 진 쪽 Promise는 계속 실행됩니다. 핸들러가 멈추려면 `AbortSignal`(취소 신호 객체)을 확인해야 하며, 이는 Go의 `ctx.Done()`과 같은 구조입니다. 테스트 "timeout: 504, and the handler keeps running…"이 이 동작을 확인합니다.

```ts
const ac = new AbortController();
deadlines.set(req, ac.signal);            // what the handler should watch
const expired = new Promise<Response>((resolve) => {
  timer = setTimeout(() => { ac.abort(); resolve(status(504)); }, ms);
});
return await Promise.race([Promise.resolve(next(req)), expired]);
// The losing promise keeps running: JS cannot stop an async function.
```

### 코드 리뷰로 고친 것

공개 전 독립 리뷰에서 나온 문제를 테스트로 재현한 뒤 고쳤습니다. (1) Node 어댑터가 URL의 origin을 `Host` 헤더로 만들어, `Host: x/admin`으로 `GET /public`을 보내면 `/admin/*` 라우트가 응답했습니다. 이제 origin은 서버 설정값으로 고정합니다. (2) 응답 본문 스트림이 오류를 내면 처리되지 않은 `'error'` 이벤트로 프로세스가 종료됐습니다. 본문을 직접 읽어 오류를 잡도록 바꿨습니다. (3) chi처럼 디코딩된 경로로 라우팅하도록 바꿔 `/café` 같은 비ASCII 라우트와 `%20`이 든 파라미터가 Go와 같게 동작합니다. (4) 중첩된 `with()`를 거쳐 Mount한 서브라우터에도 NotFound가 전파됩니다.

### 빌드 단계 없음

Node 22.18+는 TypeScript의 타입 표기를 실행 시 지우고(type stripping) 바로 실행하며, Bun은 처음부터 TS를 직접 실행합니다. 그래서 `enum`, 생성자 매개변수 속성처럼 지우기만으로는 JavaScript가 되지 않는 문법은 쓰지 않았고, `tsconfig.json`의 `erasableSyntaxOnly`가 이를 검사합니다. 타입 검사는 `tsc --noEmit`으로 따로 돌립니다.

## 라우팅 비용은 대체로 Go의 2~5배이고, Node는 요청 객체 생성이 더 비싸다

chi의 `BenchmarkMux`와 같은 라우트, 같은 경로입니다. JS 쪽은 `Request`와 `Response` 생성 비용을 따로 재서 뺐습니다. 이 기준선이 **Node는 약 920 ns, Bun은 약 190 ns**로 크게 다르고, Node 수치는 큰 기준선을 뺀 값이라 오차가 큽니다. 할당 횟수는 JS에서 직접 셀 수 없어 생략했습니다. Go 1.25.5, Node 25.2.1, Bun 1.3.11, Apple M4 Pro에서 측정했습니다.

| 경로 | Go chi | Bun 1.3 | Node 25 |
|---|---:|---:|---:|
| `/` | 92 ns · 2 alloc | 239 ns | 478 ns |
| `/hi` | 99 ns · 2 alloc | 277 ns | 470 ns |
| `/hi-post (405)` | 178 ns · 2 alloc | 618 ns | 189 ns |
| `/sup/123/and/this` | 217 ns · 4 alloc | 795 ns | 814 ns |
| `/sup/123/foo/this` | 254 ns · 4 alloc | 968 ns | 1001 ns |
| `/sharing/z/aBc` | 323 ns · 5 alloc | 948 ns | 870 ns |
| `/sharing/z/aBc/twitter` | 445 ns · 7 alloc | 1109 ns | 977 ns |
| `/sharing/z/aBc/direct` | 660 ns · 9 alloc | 1361 ns | 1032 ns |
| `/sharing/z/aBc/direct/download` | 721 ns · 10 alloc | 1328 ns | 1256 ns |


### 트리 조회만 떼어 보면

`BenchmarkTreeGet`과 같은 조회(`/ping/123/456`)는 **Go 48 ns**, **Node 254 ns**, **Bun 334 ns**입니다. 같은 알고리즘이므로 차이는 실행 환경에서 납니다. JIT(실행 중 기계어 컴파일러)는 실행 중에 타입을 추측해 최적화하므로, 배열 원소가 언제나 같은 모양의 객체인지 같은 가정이 깨지면 느린 경로로 돌아갑니다. 문자열 연산(`indexOf`, `slice`)도 엔진 내부 표현을 거칩니다.

### Node에서 벤치마크가 메모리 부족으로 죽은 이유

처음 작성한 벤치마크는 이벤트 루프에 한 번도 양보하지 않는 동기 루프였고, Node에서 4 GB 힙을 다 쓰고 종료됐습니다. Node의 `Request`는 내부 자원 일부를 이벤트 루프의 다음 작업에서 정리하는데, 루프가 양보하지 않으면 그 작업이 실행되지 않기 때문으로 보입니다. 1,000회마다 `setImmediate`로 양보하자 해결됐습니다. 실제 서버는 요청 사이에 항상 양보하므로 운영에는 해당하지 않지만, JS 런타임의 메모리 회수가 이벤트 루프에 묶여 있음을 보여 줍니다.

### 정규식 라우트의 ReDoS

라우트 `/x/{v:(a+)+}`에 `a` 26개와 `b` 하나로 된 경로를 보냈습니다. 결과는 404로 같지만 걸린 시간이 다릅니다.

| 구현 | a 20개 | a 26개 |
|---|---|---|
| chi-ts on Node | 43.5 ms | 292.2 ms |
| chi-ts on Bun | 5.2 ms | 188.6 ms |
| chi-rs (regex 크레이트) | 0.054 ms | 0.002 ms |
| Go regexp (RE2) | 0.012 ms | 0.000 ms |

V8(Node)의 Irregexp와 JavaScriptCore(Bun)의 Yarr는 백트래킹 엔진입니다. 이 패턴은 이론상 입력 길이에 지수 시간이고, 측정에서도 a를 6개 늘리자 Node는 6.7배, Bun은 36배로 늘었습니다. 그래서 공격자가 경로 길이만으로 이벤트 루프 전체를 멈출 수 있습니다. 단일 스레드라 그동안 다른 모든 요청도 멈춥니다. 대책은 라우트 정규식에 중첩된 반복을 쓰지 않거나, 정규식 대신 핸들러 안에서 값을 검증하는 것입니다.

### 운영 지표 (hello 서버 하나, 같은 기계)

| 지표 | Go chi | Bun | Bun 단일 실행 파일 | Node |
|---|---|---|---|---|
| 유휴 RSS | 9.0 MB | 38.9 MB | 30.2 MB | 87.9 MB |
| 요청 2,000회 후 RSS | 15.6 MB | 45.8 MB | 37.2 MB | 115.9 MB |
| 배포물 | 6.4 MB 실행 파일 | 소스 + bun 런타임 | 61.1 MB 실행 파일 | 소스 + node 런타임 |
| 첫 응답까지 | 약 50 ms | 약 133 ms | 약 106 ms | 약 111 ms |
| 빌드 | 컴파일 필요 | 없음 | `bun build --compile` | 없음 |

RSS: 프로세스가 실제로 점유한 물리 메모리. "첫 응답까지"는 프로세스 실행부터 첫 curl 성공까지이며 측정 오차가 큽니다. Bun 단일 실행 파일은 런타임 전체를 포함합니다.

## 장단점: 옮기기 쉽고 어디서나 돌지만, 처리량과 격리는 Go에 못 미친다

### TypeScript로 옮겨서 얻는 것

- **가장 직접적인 번역.** 객체 참조가 Go 포인터처럼 동작해 `tree.go`, `mux.go`의 구조를 거의 그대로 옮길 수 있었습니다. chi 테스트 표를 그대로 옮겼을 때 처음부터 모두 통과했습니다. 원본을 공부하며 대조하기에 가장 좋은 형태입니다.
- **하나의 코드, 여러 런타임.** Fetch API만 쓰므로 Node와 Bun에서 같은 파일이 돕니다. 같은 API를 쓰는 다른 런타임(Deno, Cloudflare Workers 등)으로도 옮기기 쉬운 구조지만, 이 포트는 Node와 Bun에서만 검증했습니다.
- **의존성과 빌드가 없음.** 런타임 의존성 0개, 컴파일 단계 0개입니다. 소스 974줄이 곧 배포물입니다.
- **응답 값 모델의 단순함.** Go의 `WrapResponseWriter`(래퍼 6종)가 하던 일을 `res.status` 한 줄이 대신합니다.
- **데이터 레이스가 없음.** 단일 스레드이므로 Throttle 카운터 같은 공유 상태에 락이나 atomic이 필요 없습니다.
- **결정적 순서.** `Map`은 삽입 순서로 순회하고 `Array.prototype.sort`는 안정 정렬로 명세되어 있어, 순서 의존 버그가 생기기 어렵습니다.

### 잃는 것과 비용

- **처리 속도.** 트리 조회가 Go의 5~7배(254~334 ns 대 48 ns), 요청 경로 전체가 대체로 2~5배입니다(Node의 405 경로처럼 기준선 오차로 비슷하게 나온 경우도 있습니다). 라우터가 병목인 서비스는 드물지만, 같은 하드웨어에서 처리할 수 있는 요청 수의 상한이 낮아집니다.
- **메모리.** 유휴 RSS가 Bun 39 MB, Node 88 MB로 Go 9 MB의 4~10배입니다. JIT 컴파일러와 GC 힙, 런타임 자체가 상주하기 때문입니다.
- **CPU 한 개와 장애 전파.** 이벤트 루프가 하나라서, 한 요청이 CPU를 오래 쓰면(위 ReDoS처럼) 모든 요청이 멈춥니다. 여러 코어를 쓰려면 프로세스나 Worker를 여러 개 띄우고 상태를 나눠야 합니다. Go는 고루틴이 모든 코어에 자동으로 분산됩니다.
- **정규식 엔진.** 백트래킹 엔진이라 사용자가 쓴 라우트 정규식 하나가 서비스 거부 취약점이 될 수 있습니다. Go와 Rust 포트에는 이 문제가 없습니다.
- **약한 보장.** WeakMap 컨텍스트는 요청을 새로 만들면 끊기고, 서빙 중 라우트 추가도 막을 수 없으며, 비트 집합은 32비트 정수 연산이라 메서드가 31개로 제한됩니다. 모두 런타임 규칙이나 문서로만 지켜집니다.
- **Node의 요청 객체 비용.** Node에서 `Request` 하나를 만드는 데 약 920 ns가 들어 Bun의 약 5배입니다. Node에서는 Fetch 스타일보다 `node:http` 객체를 직접 쓰는 라우터가 더 빠를 수 있습니다.

## 언제 고를까: 프런트엔드와 코드를 나누는 팀, 엣지 런타임

<b>TS 포트의 구조가 맞는 경우.</b> 타입과 검증 코드를 프런트엔드와 공유하는 팀, Fetch API 기반의 엣지 런타임에 배포하는 서비스, 빠른 개발 반복이 처리량보다 중요한 내부 도구입니다. 실무에서는 같은 방향(트리 기반 라우팅, Fetch API, 미들웨어 합성)을 따르는 Hono 같은 라이브러리를 쓰는 편이 낫고, 이 포트는 그런 라이브러리의 내부를 이해하는 데 쓰입니다.

<b>Go에 남는 편이 나은 경우.</b> CPU를 여러 개 써야 하는 서비스, 메모리 단가가 중요한 대규모 배포, 외부 입력에 정규식 라우트를 쓰는 API입니다. 이 측정에서 Go는 속도, 메모리, 격리 모두 앞섰습니다.

## 실행

```ts
npm test                   # Node: 트리 7 + 라우터 16 + 어댑터 2
npm run test:bun           # Bun: 같은 파일
bun examples/hello.ts      # 또는 node examples/hello.ts, :3333
node examples/bench.ts     # 또는 bun examples/bench.ts
npx tsc --noEmit           # 타입 검사 (typescript, @types/node, @types/bun 필요)
```

## 전체 소스

소스는 저장소의 [`ts/`](../ts/)에 있습니다. 같은 경로로 저장하면 그대로 실행됩니다. 라이선스는 원본 chi와 같은 MIT입니다.


원본: go-chi/chi v5, 커밋 7a71d40. 측정: 2026-12-13, Apple M4 Pro, Go 1.25.5, Node 25.2.1, Bun 1.3.11, macOS. 학습용 포트이며 chi 프로젝트의 공식 결과물이 아닙니다.
