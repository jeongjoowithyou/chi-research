# chi 라우터 해부도

> 원문은 대화형 페이지 [`site/chi-anatomy.html`](../site/chi-anatomy.html)입니다. 경로 매칭 시뮬레이터와 radix 삽입 데모는 그 페이지에서 직접 실행할 수 있고, 이 문서는 같은 내용을 Markdown으로 옮긴 것입니다. 분석 기준은 go-chi/chi v5 커밋 `7a71d40`입니다.

## chi는 radix 트리 하나와 미들웨어 체인 하나로 된 라우터다

github.com/go-chi/chi/v5의 핵심은 파일 5개, 약 1,850줄입니다. 요청은 `Mux.ServeHTTP`로 들어와 `sync.Pool`에서 꺼낸 라우팅 컨텍스트를 달고, 미들웨어 양파를 통과한 뒤 `tree.go`의 트리를 따라 핸들러를 찾습니다. 경로를 넣어 트리가 매칭하는 과정을 보는 시뮬레이터는 `site/chi-anatomy.html`에 있습니다.

- **927** tree.go 줄 수, 라우팅의 절반
- **540** mux.go 줄 수, 공개 API
- **0** 외부 의존성 (표준 라이브러리만)
- **31** middleware 패키지 소스 파일
- **Go 1.24** go.mod 최소 버전

## 책임은 다섯 파일에 깔끔하게 나뉘어 있다

루트 패키지 `chi`는 라우팅만, 하위 패키지 `middleware`는 선택 부품만 담습니다. 두 패키지 모두 `net/http` 외에는 아무것도 import하지 않습니다. 테스트 코드(약 8,000줄)가 본 코드보다 많다는 점도 눈여겨보세요. 동작을 확인할 때 가장 좋은 문서입니다.

| 파일 | 역할 | 줄 수 |
|---|---|---:|
| `tree.go` | radix 트리, Walk | 927 |
| `mux.go` | Mux, 공개 API | 540 |
| `context.go` | 라우팅 컨텍스트 | 190 |
| `chi.go` | 인터페이스, 패키지 문서 | 140 |
| `chain.go` | 미들웨어 합성 | 49 |
| `middleware/` | 31개 파일, 선택 부품 | 2,803 |
| `테스트 전체` | 루트 3,203 + middleware 4,804 | 8,007 |


### 타입 관계

```go
Router (interface)          chi.go
 ├─ http.Handler              ServeHTTP(w, r)
 ├─ Routes                    Routes(), Middlewares(), Match(), Find()
 └─ Use / With / Group / Route / Mount / Get / Post …

*Mux  ── implements ─▶ Router   mux.go   (var _ Router = &Mux{})
 ├─ tree        *node              → tree.go
 ├─ middlewares []func(http.Handler) http.Handler
 ├─ handler     http.Handler       = chain(middlewares, routeHTTP)
 ├─ pool        *sync.Pool         → *Context (context.go)
 ├─ parent      *Mux               (inline mux일 때)
 └─ inline      bool

Middlewares []func(http.Handler) http.Handler   chi.go / chain.go
ChainHandler { Endpoint, chain, Middlewares }   chain.go
```

### 각 파일이 답하는 질문

| 파일 | 질문 |
|---|---|
| chi.go | 라우터는 무엇을 할 수 있어야 하나? `Router`, `Routes` 인터페이스와 패턴 문법 문서 |
| mux.go | 사용자가 부르는 API는 어떻게 동작하나? 등록, 그룹, 마운트, 404/405, 디스패치 |
| tree.go | 경로를 어떻게 저장하고 찾나? 노드 삽입·분할·탐색, 메서드 비트마스크, `Walk` |
| context.go | 매칭 결과를 어디에 두나? URL 파라미터, 패턴 스택, `Reset`/`Clone` |
| chain.go | 미들웨어를 어떻게 하나의 핸들러로 접나? |

## 요청 하나는 열 단계를 거쳐 핸들러에 닿는다

`http.ListenAndServe(":3333", r)`에서 `r`이 `*Mux`이므로, 표준 서버는 모든 요청마다 `r.ServeHTTP`를 부릅니다. 그 이후 흐름입니다.

1. **Mux.ServeHTTP 진입 (`mux.go:63`)** 등록된 라우트가 없어 `mx.handler == nil`이면 곧바로 404.
2. **부모 컨텍스트 확인 (`mux.go:71`)** 요청 컨텍스트에 이미 `*Context`가 있으면 이 Mux는 서브라우터입니다. 새로 만들지 않고 `mx.handler`로 바로 넘깁니다.
3. **sync.Pool에서 Context 대여 (`mux.go:81`)** `mx.pool.Get().(*Context)` 후 `Reset()`. 요청마다 새로 할당하지 않아 힙 할당과 그에 따른 GC 작업이 줄어듭니다(아래 Go 런타임 절).
4. **context.WithValue로 부착 (`mux.go:87`)** 키는 포인터 `RouteCtxKey = &contextKey{"RouteContext"}`. 주석에 할당 횟수(WithContext 2회, WithValue 1회)까지 적혀 있습니다.
5. **mx.handler 실행 (`mux.go:525`)** `chain(mx.middlewares, routeHTTP)`로 미리 접어 둔 핸들러. `Use()`로 등록한 미들웨어가 바깥부터 차례로 실행됩니다.
6. **routeHTTP: 경로와 메서드 결정 (`mux.go:455`)** `rctx.RoutePath`가 비어 있으면 `r.URL.RawPath` 또는 `r.URL.Path`. 메서드는 `methodMap`에서 비트 값으로 변환, 모르는 메서드면 405.
7. **tree.FindRoute (`tree.go`)** 트리를 내려가며 파라미터 값을 쌓고, 성공하면 `URLParams`와 `RoutePatterns`에 기록합니다.
8. **표준 PathValue와 동기화 (`mux.go:487`)** `r.SetPathValue(key, value)`와 `r.Pattern` 설정. 그래서 Go 1.22+의 `r.PathValue("id")`도 동작합니다.
9. **엔드포인트 핸들러 실행** 찾은 핸들러가 `With()`로 만든 것이면 그 안에 인라인 미들웨어가 한 겹 더 있습니다. 못 찾으면 `methodNotAllowed` 플래그에 따라 405 또는 404.
10. **Pool에 반납 (`mux.go:91`)** `mx.pool.Put(rctx)`. 핸들러가 끝난 뒤 이 Context는 다른 요청에 재사용되므로, 고루틴으로 넘길 때는 반드시 `Clone()`해야 합니다.

## 미들웨어는 핸들러를 받아 핸들러를 돌려주는 함수일 뿐이다

chi에는 미들웨어 전용 타입이 없습니다. 시그니처 `func(http.Handler) http.Handler`가 전부라서, 표준 라이브러리용으로 만든 어떤 미들웨어도 그대로 끼울 수 있습니다. `chain()`은 슬라이스를 뒤에서부터 감싸서, 먼저 등록한 것이 가장 바깥이 되게 만듭니다.

```go
// chain.go:36
func chain(middlewares []func(http.Handler) http.Handler,
           endpoint http.Handler) http.Handler {
    if len(middlewares) == 0 {
        return endpoint
    }
    h := middlewares[len(middlewares)-1](endpoint)
    for i := len(middlewares) - 2; i >= 0; i-- {
        h = middlewares[i](h)
    }
    return h
}
```

> <b>왜 Use()는 라우트보다 먼저 와야 하나.</b> 첫 라우트를 등록하는 순간 `updateRouteHandler()`가 체인을 한 번 접어 `mx.handler`에 고정합니다. 그 뒤 `Use()`를 부르면 `panic("chi: all middlewares must be defined before routes on a mux")` (mux.go:100).

그림 설명: Use()로 등록한 미들웨어는 라우트 탐색 *전에*, With()/Group()으로 붙인 미들웨어는 탐색 *후* 해당 엔드포인트에서만 실행됩니다. 앞의 것은 존재하지 않는 경로(404)에도 실행됩니다.

### With, Group, Route의 차이는 "트리를 공유하느냐"

| API | 새로 만드는 것 | 트리 | 미들웨어가 붙는 곳 |
|---|---|---|---|
| `With(mws...)` | `inline: true`인 Mux, `parent`는 원래 Mux | 같은 `tree` 공유 | 등록되는 각 엔드포인트 핸들러에 `Chain(...).Handler(h)`로 감싸 넣음 (mux.go:444) |
| `Group(fn)` | `With()`를 인자 없이 부른 것과 같음 + `fn(im)` | 공유 | 그룹 안에서 `Use()`한 것은 인라인 체인으로 |
| `Route(p, fn)` | 완전히 새 `NewRouter()` | 별도 트리 | 서브라우터 자신의 `Use()` 스택, 그리고 `Mount(p, sub)` |
| `Mount(p, h)` | 아무것도. `p/*` catch-all에 래퍼 핸들러 등록 | 별도 (h가 *Mux면) | h가 무엇이든 `http.Handler`면 됨 |

## Radix 트리는 분기 없는 노드 사슬을 한 간선으로 압축한 trie다

### 출발점: trie

**Trie**(접두사 트리)는 문자열 키 집합을 저장하는 순서 트리입니다. 각 간선에 문자 하나가 붙고, 루트에서 어떤 노드까지 간선 문자를 이어 붙인 것이 그 노드가 나타내는 접두사입니다. 키의 끝에 해당하는 노드에는 "여기서 키가 끝난다"는 표시(chi에서는 `endpoints`)를 둡니다.

조회 비용은 키 길이 *k*에 비례하는 O(*k*)이고, 저장된 키 개수 *n*과 무관합니다. 해시맵도 해시 계산에 O(*k*)가 들지만, trie는 정확히 일치하는 키뿐 아니라 "이 접두사로 시작하는 키", "입력의 가장 긴 접두사인 키"를 같은 비용으로 찾을 수 있습니다. URL 라우팅이 필요로 하는 연산이 바로 이것입니다.

### 문제: 분기 없는 사슬

순수한 trie에서 `/articles` 하나는 노드 9개입니다. 중간 노드 대부분이 자식이 하나뿐이어서, 노드마다 자식 포인터 배열 메모리를 쓰고 탐색 시 포인터를 따라갈 때마다 CPU 캐시 미스가 날 수 있습니다(서로 다른 힙 위치에 흩어진 노드를 차례로 읽기 때문).

### Radix 트리의 정의

**Radix 트리**(compact prefix tree, Morrison의 1968년 PATRICIA가 이진 변형)는 자식이 하나이고 키의 끝도 아닌 노드를 부모 간선과 합쳐, 간선에 *문자열*을 붙입니다. 두 불변식이 유지됩니다.

(1) 루트가 아닌 모든 노드는 자식이 둘 이상이거나 키의 끝이다. 따라서 노드 수는 키 길이가 아니라 키 개수 *n*에 비례(O(*n*))합니다. 
(2) 한 노드의 자식 간선들은 첫 바이트가 모두 다르다. 따라서 다음 간선을 고를 때 첫 바이트 하나만 비교하면 됩니다. chi의 `label` 필드가 이 첫 바이트입니다.

### 삽입 연산을 직접 실행해 보기

한 줄에 하나씩 정적 경로를 넣고 실행하면, 위의 불변식을 지키기 위해 언제 노드가 분할되는지 보입니다. 기존 간선과 새 키의 최장 공통 접두사(LCP) 길이를 *l*이라 하면, *l*이 간선 길이보다 짧을 때 간선을 *l* 위치에서 둘로 자릅니다. chi에서는 `InsertRoute`의 "Split the node" 블록입니다.

기본 경로 목록(`/`, `/articles`, `/articles/new`, `/admin`, `/admin/users`, `/about`, `/users`, `/user`)을 순서대로 넣은 결과입니다. trie로 저장하면 노드 33개(루트 포함)가 필요한 키 집합이 radix 노드 10개로 줄고, 분할이 2번 일어납니다.

```text
(root)
└─ /   ●
   ├─ a
   │  ├─ bout   ●
   │  ├─ dmin   ●
   │  │  └─ /users   ●
   │  └─ rticles   ●
   │     └─ /new   ●
   └─ user   ●
      └─ s   ●

● = 키의 끝 (chi에서는 endpoints가 있는 노드)
```

1. `/admin`: 간선 `articles`와 LCP 1 → **분할** `a` + `rticles` + `dmin`
2. `/user`: 간선 `users`와 LCP 4 → **분할** `user` + `s`, 분할 지점이 키 끝




### 라우팅 자료구조 비교

| 방식 | 조회 비용 | 파라미터 | 대표 예 |
|---|---|---|---|
| 해시맵 정확 일치 | O(*k*) 해시 + 비교 | 불가. 경로 전체가 키 | 정적 파일 테이블 |
| 패턴 목록 순차 검사 | O(*n*·*k*), 라우트 수에 비례 | 정규식으로 자유롭게 | gorilla/mux(라우트 슬라이스를 순회) |
| Radix 트리 | 정적 경로 O(*k*), 각 노드에서 자식 선택 O(log *b*) | 전용 노드 타입으로 | chi, httprouter, echo, gin |

*k*: 경로 길이, *n*: 라우트 수, *b*: 한 노드의 자식 수.

### chi가 교과서 radix 트리에서 바꾼 네 가지

### prefix를 노드에 둔다

교과서는 문자열을 간선에 붙이지만 chi는 자식 노드의 `prefix`에 둡니다. 정보량은 같고, 간선 객체가 따로 없어 구현이 단순해집니다.

### 정렬된 자식 + 이진 탐색

삽입할 때마다 `nodes.Sort()`(tree.go:324)로 `label` 기준 정렬을 유지하고, 조회 때는 `nodes.findEdge`(tree.go:852)가 이진 탐색합니다. 등록 시점에 정렬 비용을 미리 치러 요청 처리 비용을 줄이는 선택입니다.

### 타입별 자식 그룹

자식을 static/regexp/param/catch-all 네 그룹으로 나누고 이 순서대로 시도합니다. 같은 위치에서 더 구체적인 패턴이 먼저 이기게 하는 우선순위 규칙이 자료구조 배치로 표현된 것입니다.

### 가변 길이 간선과 백트래킹

param 노드는 고정 문자열이 아니라 "다음 `tail` 바이트까지"를 소비하므로, 불변식 (2)가 깨지고 한 위치에서 후보가 여럿 생깁니다. 그래서 탐색은 깊이 우선 탐색이 되고, 아래에서 실패하면 `routeParams.Values[:prevlen]`(tree.go:502)로 쌓았던 값을 되돌린 뒤 다음 후보를 시도합니다. 최악 비용은 경쟁하는 후보 수의 곱만큼 커질 수 있지만, 실제 라우트 집합에서는 후보가 대개 한두 개입니다.

> <b>측정값.</b> `go test -bench BenchmarkTreeGet -benchmem`은 이 저장소에서 **48 ns/op, 0 allocs/op**입니다. 트리 탐색 자체는 힙 할당을 하지 않습니다. 할당은 트리 밖에서 생기며, 아래 Go 런타임 절에서 원인을 추적합니다. (Go 1.25.5, Apple M4 Pro에서 측정. 수치는 기계마다 다름)

<b>동시성.</b> 트리는 라우트 등록 단계에서만 바뀌고 요청 처리 중에는 읽기만 하므로 락(mutex)이 없습니다. 서버가 요청을 받기 시작한 뒤 라우트를 추가하면 데이터 레이스가 됩니다(정의는 CS 절).

## 트리 노드는 타입별로 네 칸의 자식 배열을 갖는다

chi의 트리는 Armon Dadgar의 go-radix를 HTTP용으로 개조한 것입니다. 보통의 radix 트리와 다른 점은 자식을 **노드 타입별 배열**에 따로 보관한다는 것입니다. `children [ntCatchAll + 1]nodes`는 길이 4의 고정 배열이고, 인덱스가 곧 우선순위입니다.

```go
// tree.go
const (
    ntStatic   nodeTyp = iota // /home         우선순위 1
    ntRegexp                  // /{id:[0-9]+}  우선순위 2
    ntParam                   // /{user}       우선순위 3
    ntCatchAll                // /api/v1/*     우선순위 4
)

type node struct {
    subroutes Routes          // Mount된 서브라우터
    rex       *regexp.Regexp  // regexp 노드만
    endpoints endpoints       // map[methodTyp]*endpoint
    prefix    string          // 이 노드가 소비하는 문자열
    children  [ntCatchAll + 1]nodes
    tail      byte            // param이 끝나는 구분자, 기본 '/'
    typ       nodeTyp
    label     byte            // prefix 첫 글자, 이진 탐색 키
}
```

### 삽입: 공통 접두사에서 노드를 쪼갠다

`InsertRoute`(tree.go:148)는 패턴을 앞에서부터 소비합니다. 기존 static 노드와 접두사가 일부만 겹치면 `longestPrefix`로 겹치는 길이를 구하고, 겹친 부분을 새 부모로, 나머지를 두 자식으로 나눕니다. 위 그림의 `a` 노드가 `/articles`와 `/admin/*`를 등록하면서 생긴 분할 노드입니다.

### 패턴 파싱: patNextSegment

6개 값을 돌려주는 함수(tree.go:737)가 `{name}`, `{name:regex}`, `*`를 찾습니다. 중괄호 깊이를 세어 `{id:\d{3}}`처럼 정규식 안의 중괄호도 처리하고, regex 앞뒤에 `^`, `$`를 자동으로 붙입니다. `*`가 끝이 아니면 등록 시점에 panic.

### 메서드는 비트마스크

```go
mSTUB methodTyp = 1 << iota  // 1
mCONNECT                       // 2
mDELETE                        // 4
mGET                           // 8 …
var mALL = mCONNECT | mDELETE | mGET | …
```

`Handle()`은 `mALL`로 등록해 모든 메서드 칸을 채우고, `mSTUB`은 Mount가 만든 자리 표시 핸들러를 표시합니다. `RegisterMethod("LINK")`는 다음 비트를 할당해 `mALL`에 OR합니다.

### 탐색 규칙 요약

| 노드 타입 | 소비 방식 | 실패 조건 |
|---|---|---|
| static | `label`로 이진 탐색 후 `strings.HasPrefix` | 접두사 불일치 |
| regexp | 다음 `tail` 바이트까지 잘라 `rex.MatchString` | 빈 값, `/` 포함, 정규식 불일치 |
| param | 다음 `tail`(보통 `/`)까지 | 빈 값, 세그먼트를 넘는 경우 |
| catch-all | 남은 경로 전부를 `*` 값으로 | 없음 |

경로는 끝까지 소비했지만 해당 메서드의 핸들러가 없으면, 그 노드의 다른 메서드를 `methodsAllowed`에 모으고 `methodNotAllowed = true`로 표시한 뒤 계속 찾습니다. 끝내 못 찾으면 `Allow` 헤더와 함께 405가 나가는 이유입니다. 위 시뮬레이터에서 `DELETE /articles/42`를 눌러 보세요.

## 라우팅 결과는 요청마다 재활용되는 Context 하나에 쌓인다

```go
// context.go
type Context struct {
    Routes        Routes
    parentCtx     context.Context
    RoutePath     string      // 서브라우터가 볼 남은 경로
    RouteMethod   string
    URLParams     RouteParams // 전체 라우터 스택 누적
    routeParams   RouteParams // 현재 라우터에서만
    routePattern  string
    RoutePatterns []string    // ["/api/*", "/users/{id}"]
    methodsAllowed   []methodTyp
    methodNotAllowed bool
}
type RouteParams struct{ Keys, Values []string }
```

### 맵 대신 병렬 슬라이스

URL 파라미터는 보통 2~3개라서 맵보다 `Keys`/`Values` 두 슬라이스가 빠르고 할당이 적습니다. `URLParam`은 `slices.Backward`로 뒤에서부터 찾아, 서브라우터가 같은 이름을 다시 쓰면 안쪽 값이 이깁니다.

### Reset은 길이만 0으로

`x.URLParams.Keys = x.URLParams.Keys[:0]`. 백킹 배열은 그대로 두어 다음 요청이 재할당 없이 씁니다. 그래서 `Clone()`은 `slices.Clone`으로 깊은 복사를 하고, 구조체 주석에 "새 참조 필드는 Clone에서 깊은 복사할 것"이라는 경고가 있습니다.

### RoutePattern은 끝난 뒤에 읽는다

`RoutePatterns`를 이어 붙이고 `/*/`를 `/`로 바꿔 `/api/users/{id}`를 만듭니다. 라우팅이 진행되며 값이 바뀌므로, 메트릭 미들웨어는 `next.ServeHTTP` 이후에 읽어야 합니다.

## Mount는 catch-all 노드 하나와 경로 잘라내기다

`r.Mount("/admin", adminRouter)`는 부모 트리에 `/admin`, `/admin/`, `/admin/*` 세 패턴을 등록하고, 모두 같은 `mountHandler` 클로저를 가리키게 합니다(mux.go:295).

그림 설명: 서브라우터는 `r.URL.Path`가 아니라 `rctx.RoutePath`를 봅니다. 부모와 자식의 패턴이 `RoutePatterns`에 차례로 쌓여 최종 `RoutePattern()`은 `/admin/users/{id}`가 됩니다.

<b>안전장치.</b> 같은 경로에 두 번 Mount하면 `findPattern`으로 감지해 panic, 자기 자신(또는 With로 만든 파생 Mux, 트리가 같으므로)을 Mount해도 panic (issue #843). 서브라우터에 404/405 핸들러가 없으면 부모 것을 물려받습니다.

<b>Find와 Match.</b> `Mux.Find`(mux.go)는 핸들러를 실행하지 않고 패턴만 찾습니다. 노드에 `subroutes`가 있으면 같은 방식으로 `nextRoutePath`를 계산해 재귀합니다. 라우팅 로직을 디버거 없이 확인할 때 좋은 진입점입니다.

## middleware 패키지는 서로 독립된 부품 상자다

대부분 한 파일 한 기능이고, 서로 의존하지 않습니다. 짧은 것부터 읽으면 Go 관용구를 하나씩 익힐 수 있습니다.

- **요청 식별·로깅** (`RequestID`, `Logger`, `RealIP`, `ClientIP`): RequestID는 init()에서 호스트명+랜덤 접두사를 만들고 atomic.Uint64로 번호를 붙임. Logger는 WrapResponseWriter로 상태 코드와 바이트 수를 가로챔.
- **장애 대응** (`Recoverer`, `Timeout`, `Throttle`): defer+recover로 panic을 500으로. Timeout은 context.WithTimeout. Throttle은 버퍼 채널을 계수 세마포어로 쓰고 select로 대기·포기.
- **응답 가공** (`Compress`, `NoCache`, `SetHeader`, `ContentCharset`): Compress는 인코더를 sync.Pool로 재사용하고 Accept-Encoding의 q 값을 파싱. 응답 Writer를 감싸 Content-Type을 보고 압축 여부를 결정.
- **경로 정리** (`StripSlashes`, `RedirectSlashes`, `CleanPath`, `StripPrefix`, `PathRewrite`, `URLFormat`): rctx.RoutePath를 고쳐 라우팅 전에 경로를 정규화. 그래서 이들은 반드시 Use()로, 라우팅 전에 붙여야 함.
- **요청 검증** (`AllowContentType`, `AllowContentEncoding`, `RequestSize`, `BasicAuth`): 조건이 안 맞으면 next를 부르지 않고 즉시 응답. 미들웨어가 체인을 끊는 가장 단순한 예.
- **조건부·라우팅 보조** (`Maybe`, `RouteHeaders`, `GetHead`, `PageRoute`, `Heartbeat`, `Profiler`): Maybe는 미들웨어를 받아 미들웨어를 돌려주는 고차 함수. RouteHeaders는 헤더 값으로 분기하는 미니 라우터.
- **값 주입·메타** (`WithValue`, `Deprecation`, `Sunset`, `SupressNotFound`): WithValue는 9줄짜리 클로저. Deprecation/Sunset은 RFC 헤더를 붙이는 단순 래퍼.
- **Writer 프록시** (`WrapResponseWriter`): 원본이 Flusher, Hijacker, Pusher, ReaderFrom 중 무엇을 구현하는지 타입 단언으로 확인해 같은 능력을 가진 래퍼 타입을 골라 반환. 인터페이스를 잃지 않는 프록시 패턴.


## chi 안에서 찾을 수 있는 Go 개념 22가지

리버스 엔지니어링의 목표가 Go 학습이라면, 아래 목록을 체크리스트로 쓰세요. 코드는 이 저장소(커밋 7a71d40)에서 그대로 옮겼고, 줄임은 `// …`로 표시했습니다. 각 줄의 위치를 열어 직접 읽고, 같은 기법을 써서 작은 코드를 따라 쳐 보는 것이 가장 빠릅니다.

### 1. 암묵적 인터페이스 구현

*Mux는 ServeHTTP 메서드만 있으면 http.Handler입니다. implements 선언이 없고, 메서드 집합이 맞으면 구현한 것으로 봅니다.

위치: `mux.go:63`

```go
func (mx *Mux) ServeHTTP(w http.ResponseWriter, r *http.Request) {
```

### 2. 컴파일 타임 구현 검사

값을 버리는 빈 식별자 _에 대입만 해서, 메서드가 하나라도 빠지면 빌드가 실패하게 만듭니다. 런타임 비용은 없습니다.

위치: `mux.go:11`

```go
var _ Router = &Mux{}
```

### 3. 인터페이스 임베딩

인터페이스 안에 다른 인터페이스를 적으면 그 메서드 집합이 합쳐집니다.

위치: `chi.go:68`

```go
type Router interface {
    http.Handler
    Routes

    // Use appends one or more middlewares onto the Router stack.
    Use(middlewares ...func(http.Handler) http.Handler)
    // …
```

### 4. 함수 타입 + 메서드

http.HandlerFunc는 func(w, r) 타입에 ServeHTTP 메서드를 붙인 것입니다. 메서드 값 mx.routeHTTP를 변환하면 그대로 http.Handler가 됩니다.

위치: `mux.go:525`

```go
func (mx *Mux) updateRouteHandler() {
    mx.handler = chain(mx.middlewares, http.HandlerFunc(mx.routeHTTP))
}
```

### 5. 클로저

함수 리터럴이 바깥 변수 mx와 handler를 캡처합니다. 캡처된 변수는 이스케이프 분석에 따라 힙으로 옮겨집니다.

위치: `mux.go:323`

```go
mountHandler := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
    rctx := RouteContext(r.Context())

    // shift the url path past the previous subrouter
    rctx.RoutePath = mx.nextRoutePath(rctx)
    // …
    handler.ServeHTTP(w, r)
})
```

### 6. 가변 인자와 슬라이스 전개

...T 매개변수는 함수 안에서 []T 슬라이스이고, 호출 쪽의 s...는 슬라이스를 인자 목록으로 펼칩니다.

위치: `mux.go:100`

```go
func (mx *Mux) Use(middlewares ...func(http.Handler) http.Handler) {
    if mx.handler != nil {
        panic("chi: all middlewares must be defined before routes on a mux")
    }
    mx.middlewares = append(mx.middlewares, middlewares...)
}
```

### 7. 구조체 임베딩

필드 이름 없이 타입만 적은 필드는 그 메서드가 바깥 타입으로 승격(promotion)됩니다. WriteHeader만 재정의하고, 원본 호출은 b.ResponseWriter로 명시합니다.

위치: `middleware/wrap_writer.go:74`

```go
type basicWriter struct {
    http.ResponseWriter
    tee         io.Writer
    code        int
    bytes       int
    wroteHeader bool
    discard     bool
}

func (b *basicWriter) WriteHeader(code int) {
    // …
        b.ResponseWriter.WriteHeader(code)
```

### 8. 타입 단언 (comma-ok)

x.(T)는 인터페이스의 동적 타입이 T인지 검사합니다. 두 값을 받으면 실패해도 panic 대신 영값(zero value)과 false가 옵니다.

위치: `context.go:25, mux.go:307`

```go
func RouteContext(ctx context.Context) *Context {
    val, _ := ctx.Value(RouteCtxKey).(*Context)
    return val
}

subr, ok := handler.(*Mux)
```

### 9. 선택적 인터페이스 탐지

인터페이스 타입으로 단언하면 '이 값이 그 메서드들도 갖고 있는가'를 런타임에 확인할 수 있습니다.

위치: `middleware/wrap_writer.go:16`

```go
_, fl := w.(http.Flusher)
bw := basicWriter{ResponseWriter: w}
if protoMajor == 2 {
    _, ps := w.(http.Pusher)
    if fl && ps {
        return &http2FancyWriter{bw}
    }
} else {
    _, hj := w.(http.Hijacker)
    _, rf := w.(io.ReaderFrom)
    // …
```

### 10. iota와 비트 시프트

iota는 const 블록 안에서 줄마다 0, 1, 2…로 증가하는 상수입니다. 표현식이 생략된 줄은 바로 위 표현식을 반복하므로 1<<0, 1<<1, …이 됩니다.

위치: `tree.go:20`

```go
type methodTyp uint

const (
    mSTUB methodTyp = 1 << iota
    mCONNECT
    mDELETE
    mGET
    // …
)

var mALL = mCONNECT | mDELETE | mGET | mHEAD |
    mOPTIONS | mPATCH | mPOST | mPUT | mQUERY | mTRACE
```

### 11. 고정 길이 배열

배열 길이는 타입의 일부이며 컴파일 타임 상수여야 합니다. 상수식 ntCatchAll + 1 = 4로 길이를 정하고, 슬라이스와 달리 구조체 안에 값으로 들어갑니다.

위치: `tree.go:112`

```go
// child nodes should be stored in-order for iteration,
// in groups of the node type.
children [ntCatchAll + 1]nodes
```

### 12. 다중 반환과 이름 있는 반환

반환값에 이름을 붙이면 함수 시작 시 영값으로 선언된 변수가 되고, 빈 return이 그 값을 돌려줍니다.

위치: `tree.go:737, tree.go:824`

```go
func patNextSegment(pattern string) (nodeTyp, string, string, byte, int, int) {

func longestPrefix(k1, k2 string) (i int) {
    for i = 0; i < min(len(k1), len(k2)); i++ {
        if k1[i] != k2[i] {
            break
        }
    }
    return
}
```

### 13. sort.Interface 구현

Len, Swap, Less 세 메서드만 구현하면 sort.Sort를 쓸 수 있습니다. 슬라이스 타입에 값 리시버로 붙여도, 헤더가 가리키는 배열이 공유되어 원본이 정렬됩니다.

위치: `tree.go:833`

```go
type nodes []*node

// Sort the list of nodes by label
func (ns nodes) Sort()              { sort.Sort(ns); ns.tailSort() }
func (ns nodes) Len() int           { return len(ns) }
func (ns nodes) Swap(i, j int)      { ns[i], ns[j] = ns[j], ns[i] }
func (ns nodes) Less(i, j int) bool { return ns[i].label < ns[j].label }
```

### 14. strings.Cut

구분자 앞, 뒤, 찾았는지 여부를 한 번에 돌려줍니다(Go 1.18+). 문자열 슬라이싱이라 새 메모리를 할당하지 않습니다.

위치: `tree.go:781`

```go
key, rexpat, isRegexp := strings.Cut(key, ":")
if isRegexp {
    nt = ntRegexp
}
```

### 15. range-over-func 이터레이터

slices.Backward는 func(yield func(int, E) bool) 타입을 반환하고, Go 1.23부터 range가 이런 함수를 직접 순회합니다.

위치: `context.go:124`

```go
func (x *Context) URLParam(key string) string {
    for i, k := range slices.Backward(x.URLParams.Keys) {
        if k == key {
            return x.URLParams.Values[i]
        }
    }
    return ""
}
```

### 16. context 값 전달과 키 설계

비공개 타입의 포인터를 키로 쓰면 다른 패키지가 같은 키를 만들 수 없어 충돌이 없고, 포인터는 인터페이스에 할당 없이 들어갑니다.

위치: `context.go:37, context.go:184`

```go
RouteCtxKey = &contextKey{"RouteContext"}

// contextKey is a value for use with context.WithValue. It's used as
// a pointer so it fits in an interface{} without allocation.
type contextKey struct {
    name string
}
```

### 17. context 취소와 defer

WithTimeout이 돌려준 cancel은 반드시 호출해 타이머 자원을 풀어야 합니다. defer 안에서 ctx.Err()로 기한 초과 여부를 확인합니다.

위치: `middleware/timeout.go:35`

```go
ctx, cancel := context.WithTimeout(r.Context(), timeout)
defer func() {
    cancel()
    if ctx.Err() == context.DeadlineExceeded {
        w.WriteHeader(http.StatusGatewayTimeout)
    }
}()

r = r.WithContext(ctx)
next.ServeHTTP(w, r)
```

### 18. sync.Pool

New는 풀이 비었을 때 부르는 생성 함수입니다. Get은 any를 반환하므로 타입 단언이 필요하고, Put 전에 이 요청의 사용이 끝나야 합니다.

위치: `mux.go:52, mux.go:81`

```go
mux := &Mux{tree: &node{}, pool: &sync.Pool{}}
mux.pool.New = func() any {
    return NewRouteContext()
}

rctx = mx.pool.Get().(*Context)
rctx.Reset()
// …
mx.handler.ServeHTTP(w, r)
mx.pool.Put(rctx)
```

### 19. 채널과 select

select는 준비된 case 하나를 실행합니다. 버퍼 채널에서 받기는 토큰 획득, defer에서 다시 보내기는 반납입니다.

위치: `middleware/throttle.go:81`

```go
select {
case <-ctx.Done():
    http.Error(w, errContextCanceled, t.statusCode)
    return

case btok := <-t.backlogTokens:
    defer func() {
        t.backlogTokens <- btok
    }()
    // …
default:
    http.Error(w, errCapacityExceeded, t.statusCode)
    return
}
```

### 20. defer / recover

recover는 defer된 함수 안에서 직접 부를 때만 panic 값을 돌려줍니다. 약속된 신호인 http.ErrAbortHandler는 다시 panic으로 올립니다.

위치: `middleware/recoverer.go:24`

```go
defer func() {
    if rvr := recover(); rvr != nil {
        if rvr == http.ErrAbortHandler {
            panic(rvr)
        }
        // … log the stack
        if r.Header.Get("Connection") != "Upgrade" {
            w.WriteHeader(http.StatusInternalServerError)
        }
    }
}()
```

### 21. init()과 atomic

init은 패키지가 로드될 때 main보다 먼저 한 번 실행됩니다. atomic.Uint64.Add는 락 없이 여러 고루틴에서 안전하게 증가시킵니다.

위치: `middleware/request_id.go:46, :72`

```go
func init() {
    hostname, err := os.Hostname()
    // … random base64 prefix
}

var reqid atomic.Uint64
myid := reqid.Add(1)
requestID = fmt.Sprintf("%s-%06d", prefix, myid)
```

### 22. panic은 프로그래머 실수에만

잘못된 패턴처럼 코드를 고쳐야 하는 오류는 등록 시점에 panic, 요청 처리 중 오류는 HTTP 응답으로 처리합니다.

위치: `tree.go:747`

```go
if ps >= 0 && ws >= 0 && ws < ps {
    panic("chi: wildcard '*' must be the last pattern in a route, otherwise use a '{param}'")
}
```


## chi의 설계는 Go 런타임의 비용 모델을 전제로 한다

위의 개념 표가 "어떤 문법이 어디에 쓰였나"라면, 이 절은 "왜 그렇게 썼나"입니다. 대부분은 할당 횟수, 동시 호출, 값 표현 방식 같은 런타임 성질에서 나옵니다.

### 요청 한 건의 힙 할당을 실제로 추적하면

| 경로 | ns/op | allocs/op |
|---|---:|---:|
| `/` | 92 | 2 |
| `/hi` | 99 | 2 |
| `/hi-post (405)` | 178 | 2 |
| `/sup/123/and/this` | 217 | 4 |
| `/sup/123/foo/this` | 254 | 4 |
| `/sharing/z/aBc` | 323 | 5 |
| `/sharing/z/aBc/twitter` | 445 | 7 |
| `/sharing/z/aBc/direct` | 660 | 9 |
| `/sharing/z/aBc/direct/download` | 721 | 10 |


BenchmarkMux(mux_test.go:2146)의 경로별 결과입니다. Go 1.25.5, Apple M4 Pro에서 측정했습니다.

`-memprofile`로 `/sup/123/and/this`(4 allocs)를 분석하면 할당 출처는 세 곳입니다. `http.Request.WithContext`가 Request 구조체를 얕은 복사하며 1회, `context.WithValue`가 새 컨텍스트 노드를 만들며 1회, `r.SetPathValue`가 Request 내부의 `otherValues` 맵을 만들고 채우며 2회입니다. 즉 서브라우터가 없는 경로에서는 chi 자신의 코드가 할당하지 않고, 표준 라이브러리와 맞물리는 비용(컨텍스트 부착, PathValue 동기화)이 전부입니다.

서브라우터 두 단계를 거치는 `/sharing/z/aBc/direct/download`(10 allocs)를 같은 방법으로 보면 chi 자신의 할당이 나타납니다. 라우터 단계마다 `routeHTTP`가 `r.Pattern`을 채우려고 `RoutePattern()`에서 `strings.Join`으로 문자열을 새로 만들고(전체의 약 34%), `mountHandler`가 `nextRoutePath`에서 `"/" + 값` 문자열을 만듭니다(약 8%). Go 문자열은 불변이어서 이어 붙이면 항상 새 메모리가 필요합니다. Pool로 재사용하는 `Context` 안의 슬라이스는 예열이 끝나면 할당 목록에 나타나지 않습니다.

### 스택, 힙, 이스케이프 분석

Go 컴파일러는 값의 수명이 함수 밖으로 나가는지(포인터가 반환되거나, 힙 객체에 저장되거나, 인터페이스로 변환되어 크기를 알 수 없게 되는지)를 컴파일 시점에 분석합니다. 이를 **이스케이프 분석**이라 하고, 나가지 않는 값은 스택에, 나가는 값은 힙에 놓습니다. 스택 할당은 함수 반환 시 통째로 사라져 비용이 거의 없고, 힙 할당은 할당기 호출과 이후 GC 작업을 유발합니다. `go build -gcflags=-m .`을 실행하면 이 저장소에서 `context.go:32:9: &Context{} escapes to heap`, `mux.go:87:19: new(http.Request) escapes to heap` 같은 판정을 직접 볼 수 있습니다.

### GC와 sync.Pool

Go의 GC는 애플리케이션과 동시에 실행되는(concurrent) 삼색 mark-and-sweep 방식이며 세대(generation) 구분이 없습니다. 힙에 할당한 양이 GC 주기의 빈도를 정하고(`GOGC`, 기본 100은 "직전 GC 후 살아남은 힙만큼 새로 할당되면 다음 GC"), 살아 있는 포인터 수가 mark 작업량을 정합니다. `sync.Pool`은 여러 고루틴이 동시에 써도 안전한 임시 객체 캐시로, P별 로컬 저장소를 두어 락 경합을 줄입니다. GC가 돌 때 풀의 내용은 victim 캐시로 옮겨지고, 다음 GC까지 다시 쓰이지 않으면 버려집니다(Go 1.13+). 보관이 보장되지 않으므로 `Get`한 객체는 항상 `Reset`해서 써야 합니다.

### G·M·P 스케줄러

앞 항목의 P는 Go 스케줄러의 단위입니다. **G**는 고루틴, **M**은 OS 스레드, **P**는 Go 코드를 실행할 권한과 로컬 실행 큐를 가진 논리 프로세서이며 개수가 `GOMAXPROCS`(기본값은 CPU 수)입니다. M은 P를 잡아야 G를 실행할 수 있습니다. sync.Pool이 P별 저장소를 두는 이유는, 한 시점에 한 P에서는 G 하나만 실행되므로 그 저장소에 대해서는 락이 필요 없기 때문입니다.

### net/http의 동시 호출

`http.Server`는 TCP 연결마다 고루틴을 하나 만들고(`go c.serve(ctx)`), HTTP/2에서는 스트림(요청)마다 핸들러 고루틴을 만듭니다. 그래서 `Mux.ServeHTTP`는 여러 고루틴에서 동시에 호출됩니다. chi는 이를 전제로 Mux와 트리를 등록 후 읽기 전용으로 두고, 요청마다 달라지는 상태는 모두 요청별 `*Context`에 담습니다. 고루틴은 작은 스택(수 KB)으로 시작해 필요할 때 늘어나기 때문에 연결마다 하나씩 만들어도 감당할 수 있습니다.

### 인터페이스 값의 표현

인터페이스 값은 두 워드입니다. 첫 워드는 타입 정보(메서드가 있는 인터페이스라면 **itab**: 인터페이스 타입과 동적 타입 쌍에 대한 메서드 포인터 표), 둘째 워드는 데이터 포인터입니다. 메서드 호출은 itab을 거친 간접 호출(동적 디스패치)이라 컴파일러가 대개 인라인하지 못합니다. 포인터 크기의 값은 데이터 워드에 직접 들어가 별도 할당이 없으므로, context.go의 주석은 키를 `*contextKey` 포인터로 만든다고 설명합니다. 함정도 여기서 나옵니다. nil 포인터를 담은 인터페이스는 타입 워드가 채워져 있어 `!= nil`입니다.

### 메서드 집합과 리시버

타입 `T`의 메서드 집합은 값 리시버 메서드뿐이고, `*T`의 메서드 집합은 값·포인터 리시버 메서드를 모두 포함합니다. Mux의 메서드는 전부 포인터 리시버이므로 `Mux{}`는 `Router`를 구현하지 못하고 `&Mux{}`만 구현합니다. 그래서 검사문이 `var _ Router = &Mux{}`입니다. 반대로 `nodes.Sort()`는 값 리시버인데도 원본이 정렬됩니다. 복사되는 것은 슬라이스 헤더뿐이고, 헤더가 가리키는 배열은 같기 때문입니다.

### 슬라이스 헤더와 별칭 문제

슬라이스는 (배열 포인터, len, cap) 세 워드짜리 값입니다. `s[:0]`은 len만 0으로 만들고 배열과 cap은 유지하므로, 이후 `append`는 cap에 닿기 전까지 재할당 없이 기존 배열을 덮어씁니다. `Context.Reset`이 이 성질을 이용합니다. 대가는 <b>별칭(aliasing)</b>입니다. 두 슬라이스가 같은 배열을 가리키면 한쪽의 append가 다른 쪽이 보던 데이터를 바꿉니다. 풀로 돌아간 Context를 다른 요청이 덮어쓰는 것이 정확히 이 경우라서, `Clone`은 `slices.Clone`으로 새 배열을 만듭니다.

### context 패키지의 구조

`context.Context`는 불변 노드가 부모를 가리키는 트리입니다. `WithValue`, `WithTimeout`은 부모를 바꾸지 않고 새 자식 노드를 돌려줍니다. `Value(key)`는 자기에서 루트 방향으로 노드를 하나씩 비교하므로 O(깊이)이고, 이 때문에 chi는 값 여러 개를 컨텍스트에 따로 넣지 않고 `*Context` 하나에 모아 한 번만 넣습니다. 취소는 반대 방향으로 전파됩니다. 부모가 취소되면 자식의 `Done()` 채널이 닫히고, 닫힌 채널은 기다리던 모든 수신자를 동시에 깨웁니다.

### Timeout 미들웨어의 한계

Go에는 다른 고루틴을 강제로 멈추는 수단이 없습니다. `middleware.Timeout`은 기한이 지나면 컨텍스트를 취소할 뿐이고, 핸들러가 `ctx.Done()`을 확인하지 않으면 끝까지 실행됩니다. 핸들러가 반환된 뒤 기한 초과였다면 504를 쓰지만, 핸들러가 이미 헤더를 썼다면 이 `WriteHeader`는 무시되고 net/http가 "superfluous WriteHeader" 로그를 남깁니다. 협력적 취소(cooperative cancellation)라는 Go의 설계 원칙이 그대로 드러나는 예입니다.

### defer, panic, recover

`defer`는 함수가 반환되기 직전에 등록 역순(LIFO)으로 실행되며, 인자는 `defer` 문을 실행하는 시점에 평가됩니다. `panic`은 스택을 되감으며 각 프레임의 defer를 실행하고, defer 함수 안에서 *직접* 호출된 `recover`만 panic 값을 받아 되감기를 멈출 수 있습니다. net/http도 핸들러 panic을 recover해 로그를 남기고 연결을 끊지만 응답은 보내지 않습니다. Recoverer는 그보다 안쪽에서 잡아 500을 보내고, `http.ErrAbortHandler`는 "조용히 끊어 달라"는 약속된 신호라서 다시 panic합니다.

### 맵 순회 순서는 무작위

Go 명세는 맵 순회 순서를 정하지 않으며, 런타임은 이 순서에 의존하는 코드를 드러내려고 순회 시작 위치를 일부러 무작위로 정합니다. 이 저장소의 커밋 a13852e(#1264)가 실제 사례입니다. `RouteHeaders`가 헤더 맵을 순회해서, 요청이 여러 규칙에 맞으면 요청마다 다른 핸들러가 골라졌고, 헤더 이름을 정렬해 순회하도록 고쳤습니다. 반면 tree.go:369의 `methodMap` 순회는 모든 메서드에 같은 값을 쓰는 작업이라 순서와 무관해 안전합니다.

### 제네릭과 이터레이터

`slices.Clone`의 시그니처는 `func Clone[S ~[]E, E any](s S) S`입니다. `~[]E`는 "기저 타입(underlying type)이 `[]E`인 모든 타입"이라는 근사 제약이라서 `nodes`처럼 이름 붙인 슬라이스 타입도 받고 같은 타입을 돌려줍니다. `slices.Backward`는 `iter.Seq2[int, E]`, 즉 `func(yield func(int, E) bool)`을 반환합니다. Go 1.23부터 `range`는 이런 함수를 받아 루프 본문을 yield 콜백으로 바꿔 호출합니다(range-over-func).

### 선택적 인터페이스와 조합 폭발

`http.ResponseWriter`를 감싸면 원본이 구현하던 `Flusher`, `Hijacker` 같은 추가 인터페이스가 사라집니다(래퍼 타입에는 그 메서드가 없으므로). 이를 보존하려면 원본이 가진 인터페이스 조합마다 래퍼 타입이 필요하고, 인터페이스가 4개면 조합은 최대 2⁴ = 16개입니다. chi는 실제 서버에서 나타나는 6가지 타입만 둡니다(wrap_writer.go:74–240). Go 1.20의 `http.ResponseController`는 다른 해법으로, `Unwrap()` 체인을 따라가며 원본에서 기능을 찾습니다. chi의 래퍼가 `Unwrap()`을 제공하는 이유입니다.

## 코드 곳곳에 CS 교과서의 개념이 들어 있다

### 비트 집합

원소 *i*를 정수의 *i*번째 비트로 나타내는 집합 표현입니다. 합집합은 OR, 교집합은 AND, 포함 검사는 `s & x == x`로 각각 명령어 하나입니다. chi의 `mGET = 1<<3 = 0b1000`, `mALL`은 모든 메서드 비트의 OR이고, `method&mALL == mALL`이 "전체 메서드로 등록하는가"의 검사입니다. 원소 수가 워드 비트 수로 제한되어 `RegisterMethod`는 `strconv.IntSize-2`개를 넘으면 panic합니다.

tree.go:361

```go
if method&mSTUB == mSTUB {
    n.endpoints.Value(mSTUB).handler = handler
}
if method&mALL == mALL {
    h := n.endpoints.Value(mALL)
```

### 이진 탐색과 정렬 불변식

정렬된 배열에서 구간을 절반씩 줄여 O(log *n*)에 찾습니다. 전제는 배열이 항상 정렬되어 있다는 불변식이고, chi는 삽입마다 O(*b* log *b*) 정렬로 이를 유지합니다. `idx = i + (j-i)/2`로 중간값을 구하는 것은 `(i+j)/2`가 큰 수에서 정수 오버플로할 수 있는 것을 피하는 관용 표현입니다.

tree.go:852

```go
func (ns nodes) findEdge(label byte) *node {
    num := len(ns)
    idx := 0
    i, j := 0, num-1
    for i <= j {
        idx = i + (j-i)/2
        if label > ns[idx].label {
            i = idx + 1
        } else if label < ns[idx].label {
            j = idx - 1
        } else {
            i = num // breaks cond
        }
    }
    if ns[idx].label != label {
        return nil
    }
    return ns[idx]
}
```

### 깊이 우선 탐색과 백트래킹

해 공간을 트리로 보고 한 갈래를 끝까지 내려가다가, 실패하면 마지막 선택을 취소하고 다음 갈래를 시도하는 탐색입니다. 선택의 기록은 스택에 쌓고 되돌릴 때 꺼냅니다. chi의 `findRoute`는 재귀 호출 스택이 탐색 경로를, `routeParams.Values` 슬라이스가 선택 기록 스택을 맡습니다.

tree.go:495

```go
// recursively find the next node on this branch
fin := xn.findRoute(rctx, method, xsearch)
if fin != nil {
    return fin
}

// not found on this branch, reset vars
rctx.routeParams.Values = rctx.routeParams.Values[:prevlen]
xsearch = search
```

### 함수 합성과 데코레이터

미들웨어 `m: Handler → Handler`의 체인은 함수 합성 `m₁ ∘ m₂ ∘ … ∘ mₙ(h)`입니다. 각 미들웨어는 `next`를 부를지, 언제 부를지 결정하므로 전처리, 후처리, 단락(next를 부르지 않고 바로 응답)을 모두 표현합니다. **데코레이터 패턴**은 같은 인터페이스를 구현하면서 원래 객체를 감싸 동작을 덧붙이는 설계로, WrapResponseWriter가 ResponseWriter에 대해 하는 일입니다.

middleware/maybe.go:8

```go
func Maybe(mw func(http.Handler) http.Handler, maybeFn func(r *http.Request) bool) func(http.Handler) http.Handler {
    return func(next http.Handler) http.Handler {
        wrapped := mw(next)
        return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
            if maybeFn(r) {
                wrapped.ServeHTTP(w, r)
            } else {
                next.ServeHTTP(w, r)
            }
        })
    }
}
```

### 정규식 엔진과 ReDoS

PCRE 계열 백트래킹 엔진은 `(a+)+$` 같은 패턴에서 입력 길이에 대해 지수 시간이 걸릴 수 있고, 이를 외부 입력으로 유발하는 공격을 **ReDoS**라 합니다. Go의 `regexp`는 RE2 계열로, 유한 오토마톤을 시뮬레이션해 입력 길이에 선형인 시간을 보장합니다. 대가로 역참조(`\1`)와 전후방 탐색(lookaround)을 지원하지 않습니다. URL처럼 공격자가 통제하는 문자열에 정규식을 적용하는 라우터에서 중요한 성질입니다. chi는 등록 시 한 번만 `regexp.Compile`하고 `^…$`를 붙여 부분 일치를 막습니다.

tree.go:265, tree.go:786

```go
rex, err := regexp.Compile(segRexpat)
if err != nil {
    panic(fmt.Sprintf("chi: invalid regexp pattern '%s' in route param", segRexpat))
}

if len(rexpat) > 0 {
    if rexpat[0] != '^' {
        rexpat = "^" + rexpat
    }
    if rexpat[len(rexpat)-1] != '$' {
        rexpat += "$"
    }
}
```

### 계수 세마포어

Dijkstra가 정의한 동기화 도구로, 정수 카운터와 두 연산 P(감소, 0이면 대기)와 V(증가, 대기자 깨움)로 이뤄집니다. 동시에 자원을 쓸 수 있는 주체 수를 N으로 제한합니다. Throttle은 용량 N인 버퍼 채널에 토큰 N개를 미리 채워, 수신을 P로, 송신을 V로 씁니다. `select`의 `default` 분기는 P를 대기 없이 시도하는 tryAcquire에 해당합니다.

middleware/throttle.go:60

```go
t := throttler{
    tokens:        make(chan token, opts.Limit),
    backlogTokens: make(chan token, opts.Limit+opts.BacklogLimit),
    // …
}
// Filling tokens.
for i := 0; i < opts.Limit+opts.BacklogLimit; i++ {
    if i < opts.Limit {
        t.tokens <- token{}
    }
    t.backlogTokens <- token{}
}
```

### 데이터 레이스와 happens-before

**데이터 레이스**는 두 고루틴이 같은 메모리에 동기화 없이 접근하고 그중 하나 이상이 쓰기인 상황이며, Go 메모리 모델은 이때 관찰되는 값을 보장하지 않습니다. 동기화 연산(채널 송수신, 뮤텍스, atomic, `go` 문)은 **happens-before** 관계를 만들어 앞의 쓰기가 뒤의 읽기에 보이도록 보장합니다. 라우트 등록이 `ListenAndServe` 이전에 같은 고루틴에서 끝나고, 서버는 그 뒤 `go` 문으로 요청 고루틴을 만드므로 chi의 락 없는 트리 읽기가 안전합니다. `go test -race`는 실행 중 메모리 접근을 기록해 레이스를 찾는 동적 분석이라, 테스트가 실행한 경로에서만 찾아냅니다.

context.go:98

```go
// Clone a routing context so that it may be used outside of the request/response
// lifecycle, e.g. in a goroutine that outlives the request handler.
//
// Clone must be called before the request handler returns; after that, the
// original context is reset and put back into the pool for reuse by another
// request, racing with the copy.
func (x *Context) Clone() *Context {
```

### 원자적 연산

`reqid.Add(1)`(request_id.go:72)은 읽기, 더하기, 쓰기를 다른 코어가 끼어들 수 없는 하나의 연산으로 수행합니다. CPU의 원자적 read-modify-write 명령(x86의 `LOCK XADD`, ARMv8.1의 `LDADD` 등)으로 구현되어 뮤텍스보다 훨씬 가볍지만, 여러 변수를 함께 바꾸는 일관성은 보장하지 못합니다.

middleware/request_id.go:28, :72

```go
var reqid atomic.Uint64

if requestID == "" {
    myid := reqid.Add(1)
    requestID = fmt.Sprintf("%s-%06d", prefix, myid)
}
```

### 생일 문제

request_id.go의 주석은 프로세스별 10자 접두사(+와 /를 뺀 62종 문자)가 겹칠 확률을 생일 문제 근사식 P ≈ 1 − e^−m²/2n으로 계산합니다. n = 62¹⁰ ≈ 8.4×10¹⁷, 10년 동안 매초 재시작한다고 보아 m ≈ 3.15×10⁸이면 m²/2n ≈ 0.059, P ≈ 5.75%입니다. 충돌 확률이 공간 크기 n이 아니라 √n 규모에서 급격히 커진다는 것이 핵심입니다.

middleware/request_id.go:31

```go
// two randomly generated base62 prefixes will collide. We use the formula from
// http://en.wikipedia.org/wiki/Birthday_problem
//
// P[m, n] \approx 1 - e^{-m^2/2n}
//
// … for $m = 86400 * 365 * 10 = 315360000$
// For a $k$ character base-62 identifier, we have $n(k) = 62^k$
// Plugging this in, we find $P[m, n(10)] \approx 5.75%$
```

### HTTP 의미론

RFC 9110은 405 응답에 그 자원이 지원하는 메서드를 담은 `Allow` 헤더를 반드시(MUST) 넣도록 정하며, chi가 `methodsAllowed`를 모으는 이유입니다. Throttle의 기본 429와 `Retry-After`(음이 아닌 정수 초), Timeout의 504, GetHead가 HEAD를 GET 핸들러로 보내는 것도 같은 문서의 규정을 따릅니다.

mux.go:532

```go
func methodNotAllowedHandler(methodsAllowed ...methodTyp) func(w http.ResponseWriter, r *http.Request) {
    return func(w http.ResponseWriter, r *http.Request) {
        for _, m := range methodsAllowed {
            w.Header().Add("Allow", reverseMethodMap[m])
        }
        w.WriteHeader(405)
        w.Write(nil)
    }
}
```

### 퍼센트 인코딩과 RawPath

URL에서 `%2F`는 인코딩된 `/`입니다. `r.URL.Path`는 디코딩된 값이라 `/files/a%2Fb`가 `/files/a/b`가 되어 세그먼트 수가 바뀝니다. `r.URL.RawPath`는 원래 인코딩이 기본 인코딩과 다를 때만 채워지는 원형 경로입니다. `routeHTTP`가 RawPath를 먼저 쓰는 것은 인코딩된 슬래시가 경로 구분자로 해석되지 않게 하기 위해서입니다.

mux.go:460

```go
routePath := rctx.RoutePath
if routePath == "" {
    if r.URL.RawPath != "" {
        routePath = r.URL.RawPath
    } else {
        routePath = r.URL.Path
    }
    if routePath == "" {
        routePath = "/"
    }
}
```

### 시간과 공간의 거래

chi의 선택 대부분이 같은 방향입니다. 등록 시점에 정렬하고, 정규식을 컴파일하고, 미들웨어 체인을 미리 접어 두고, Context를 풀에 보관합니다. 한 번만 실행되는 시작 비용과 메모리를 더 쓰는 대신, 초당 수만 번 실행되는 요청 경로의 시간과 할당을 줄입니다.

tree.go:323, mux.go:526

```go
// 등록 시: 자식을 넣을 때마다 정렬
n.children[child.typ] = append(n.children[child.typ], child)
n.children[child.typ].Sort()

// 등록 시: 미들웨어 체인을 한 번만 접어 둠
mx.handler = chain(mx.middlewares, http.HandlerFunc(mx.routeHTTP))
```

## 읽는 순서: 바깥 API에서 안쪽 트리로

1. **_examples/hello-world 실행** 가장 작은 사용 예. `go run ./_examples/hello-world` 후 curl로 호출.
2. **chain.go → chi.go** 49줄 + 인터페이스. 함수 타입과 인터페이스 개념을 잡습니다.
3. **middleware/ 짧은 파일들** value.go, maybe.go, get_head.go, timeout.go, request_id.go, recoverer.go 순서로.
4. **mux.go: ServeHTTP → routeHTTP → handle** 등록 경로와 실행 경로를 각각 따라갑니다.
5. **context.go** Pool·Reset·Clone 관계를 이해합니다.
6. **tree.go: patNextSegment → InsertRoute → findRoute** 가장 어렵습니다. tree_test.go의 테이블 테스트를 옆에 띄우고 읽으세요.
7. **wrap_writer.go, throttle.go, compress.go** 인터페이스 조합, 채널, Pool의 심화편.

### 직접 확인할 명령

```sh
# 전체 테스트 (Makefile과 동일, race detector 포함)
go test -race ./...

# 트리 관련 테스트만 자세히
go test -run 'TestTree' -v .

# 벤치마크로 할당 수 확인 (Pool 효과)
go test -bench . -benchmem -run '^$' .

# 공개 API 한눈에 보기
go doc -all . | less
go doc ./middleware Throttle

# 디버거로 findRoute 따라가기 (delve 설치 필요)
dlv test . -- -test.run TestTree
(dlv) break tree.go:410
(dlv) continue
```

### 손으로 다시 만들어 볼 연습

<b>1.</b> 맵 기반 라우터 50줄: `map[string]http.Handler`와 `ServeHTTP`만으로. <b>2.</b> 거기에 `Use()`와 `chain()` 추가. <b>3.</b> `{param}` 지원을 세그먼트 split 방식으로. <b>4.</b> 마지막에 radix 트리로 교체하고 chi의 tree_test.go 케이스를 옮겨 와 통과시키기. 각 단계가 chi의 한 파일에 대응합니다.

분석 기준: 로컬 저장소 master, 커밋 7a71d40 (go.mod: github.com/go-chi/chi/v5, go 1.24). 줄 번호는 이 커밋 기준이며 버전이 바뀌면 달라질 수 있습니다.
