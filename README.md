# chi-research

Go HTTP 라우터 [go-chi/chi](https://github.com/go-chi/chi)를 리버스 엔지니어링한 연구 저장소입니다. Go와 CS 개념을 익히려는 목적으로 chi의 구조를 분석했고, 그 이해를 검증하려고 라우팅 핵심을 **Rust**와 **TypeScript(Bun·Node)** 로 다시 짰습니다. 두 포팅 모두 chi의 `tree_test.go` 테이블 테스트를 그대로 옮겨 통과합니다.

분석 기준은 go-chi/chi v5 커밋 [`7a71d40`](https://github.com/go-chi/chi/commit/7a71d40)입니다. chi 프로젝트의 공식 결과물이 아닙니다.

## 구성

```text
docs/
  01-chi-anatomy.md        chi 구조 분석: 요청 흐름, radix 트리, 미들웨어, Go 개념 22가지, Go 런타임, CS 개념
  02-rust-port.md          Rust 포팅 보고서: 설계 결정, 측정, 장단점
  03-typescript-port.md    TypeScript 포팅 보고서: 설계 결정, 측정, 장단점
site/                      위 문서의 원본 HTML과 GitHub Pages 첫 화면 (시뮬레이터, radix 삽입 데모 포함)
rust/                      chi-rs: hyper 1.x 위의 Rust 포팅
ts/                        chi-ts: Fetch API 위의 TypeScript 포팅 (Bun, Node 공용)
```

`site/`는 GitHub Pages로 배포됩니다: **https://jeongjoowithyou.github.io/chi-research/** (`.github/workflows/pages.yml`이 `main`에 `site/` 변경이 푸시될 때마다 배포합니다). 각 HTML은 하나의 파일로 완결된 페이지라 로컬에서 바로 열어도 됩니다. 글꼴만 Google Fonts에서 불러옵니다.

공개 전 독립 코드 리뷰에서 나온 문제(경로 디코딩 규칙, UTF-8 노드 분할, Node 어댑터의 Host 헤더 처리와 스트림 오류 등)는 테스트로 재현한 뒤 고쳤고, 내역은 각 포팅 보고서의 "코드 리뷰로 고친 것"에 있습니다.

## 핵심 결과

| 항목 | Go chi | Rust (chi-rs) | Bun (chi-ts) | Node (chi-ts) |
|---|---:|---:|---:|---:|
| chi 트리 테스트 7개 | 원본 | 통과 | 통과 | 통과 |
| 라우터 테스트 | 원본 | 19/19 | 16/16 + 어댑터 2/2 | 16/16 + 어댑터 2/2 |
| 트리 조회 (`BenchmarkTreeGet`) | 48 ns | 60 ns | 334 ns | 254 ns |
| `/` 요청 (`BenchmarkMux`) | 92 ns · 2 alloc | 134 ns · 6 alloc | 239 ns | 478 ns |
| 서브라우터 2단계 경로 | 721 ns · 10 alloc | 516 ns · 18 alloc | 1,328 ns | 1,256 ns |
| hello 서버 유휴 메모리 | 9.0 MB | 3.4 MB | 38.9 MB | 87.9 MB |
| `(a+)+` 라우트에 27자 경로 | 0.000 ms | 0.002 ms | 189 ms | 292 ms |
| 소스 줄 수 (테스트 제외) | 약 1,850 (핵심 5파일) | 1,357 | 974 | 974 |

- **Rust**: 메모리와 바이너리는 Go의 약 40%이고, 서빙 중 라우트 추가 같은 실수가 컴파일 오류가 됩니다. 다만 처음 직역한 코드는 모든 경로에서 Go보다 느렸고, 할당을 줄인 뒤에야 긴 경로에서 Go를 앞섰습니다. 짧은 경로는 여전히 Go가 빠릅니다.
- **TypeScript**: Go 코드를 거의 줄 단위로 옮길 수 있고, 같은 파일이 Bun과 Node에서 수정 없이 돕니다. 대신 속도는 대체로 Go의 2~5배 느리고 메모리는 4~10배이며, 백트래킹 정규식 엔진 때문에 정규식 라우트가 ReDoS(정규식 서비스 거부)에 노출됩니다.

측정 환경: Apple M4 Pro, macOS, Go 1.25.5, Rust 1.100.0, Node 25.2.1, Bun 1.3.11 (2026-12-13). 방법과 한계는 각 보고서의 측정 절에 있습니다. 수치는 기계마다 다릅니다.

## 실행

```sh
# Rust (1.85 이상, edition 2024)
cd rust
cargo test                              # 트리 7 + 라우터 19
cargo run --example hello               # :3333
cargo run --release --example bench     # BenchmarkMux, BenchmarkTreeGet 대응
cargo run --release --example redos     # 정규식 최악 입력 시간

# TypeScript (Node 22.18 이상 또는 Bun 1.x, 빌드 단계 없음)
cd ts
npm test                                # Node: 트리 7 + 라우터 16 + 어댑터 2
npm run test:bun                        # Bun: 같은 테스트 파일
bun examples/hello.ts                   # 또는 node examples/hello.ts, :3333
bun install && npx tsc --noEmit         # 타입 검사 (개발용 의존성 필요)
```

## 라이선스

MIT. `rust/`와 `ts/`의 일부는 go-chi/chi(MIT, Copyright (c) 2015-present Peter Kieltyka, Google Inc.)에서 옮긴 것이고, 문서는 chi의 소스 코드를 인용합니다. 자세한 내용은 [LICENSE](LICENSE)에 있습니다.
