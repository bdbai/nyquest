# AGENTS.md — nyquest project conventions

This file distills long-lived requirements from nyquest history.
Prefer these over one-off fixes. When code and history conflict, code wins;
update this file when the design intentionally changes.

## Workspace layout

- Workspace members: `nyquest-interface`, `nyquest`, `backends/*`
  (`curl`, `winrt`, `winhttp`, `nsurlsession`, `reqwest`), `presets/*`,
  `examples/*`, `nyquest-backend-tests`.
- Shared versions/deps live in root `Cargo.toml` `[workspace.dependencies]`;
  examples and crates reuse them (e.g. `futures.workspace = true`).
  Do not add duplicate version requirements.
- `rustfmt.toml` uses `newline_style = "Unix"`.

## Layering: facade vs interface vs backends

- `nyquest` is a facade with no implementation. It calls preregistered
  backends through `nyquest-interface`.
- `nyquest-interface` is data + traits only: no convenience methods, no
  ergonomics. Helpers like `known_default_port`, `text`/`binary` constructors,
  `is_*`/`into_*` helpers live on the `nyquest` wrapper.
- Never re-export `nyquest-interface` types from `nyquest`. Define a wrapper
  (`WebSocketInfo`, `WebSocketError`, `WebSocketMessage`, `Url`, clients, …)
  with `pub(crate) from_interface` / `into_interface` conversions.
  Do not expose public `From<InterfaceType>` impls (they leak interface types
  into public bounds).
- `nyquest-interface` conversions and DTOs (`ParsedUrl`, progress types) are
  owned data. Backends are stateless: parse/join returns owned data once;
  the facade owns and caches it. Do not add per-backend caches or handles
  that duplicate facade state plus FFI round-trips.
- Deduplicate the missing-backend panic into one common `pub(crate)` helper
  instead of repeating `BACKEND.get().expect("No backend registered…")`.
- Keep crate root tidy: group related public items in a module
  (e.g. `websocket` mod) instead of dumping everything at root docs.

## Public API style

- `#![forbid(missing_docs)]` is on. Every public item needs docs.
- `#[inline]` only on end-user `pub fn` with no generics and no `impl Trait`
  in params — including generics on the `impl` block. When in doubt, leave it off.
- Public `&str` params become `impl AsRef<str>` (public fns only; private
  helpers stay `&str`). Remove `#[inline]` from fns that gain `impl` params.
- `close(self)` by value in user-facing APIs even if the inner trait uses
  `&mut self` for `dyn` compatibility. Do not leak `dyn`-workarounds.
- Blocking iteration gets its own type (e.g. `WebSocketReceiverIter` with
  `terminated` / `FusedIterator`), not `Iterator` on the receiver itself.
  `IntoIterator` yields `Result<Message>` and fuses on `Close`/`Err`.
- Wrapper files need branch-covering unit tests; doc examples should prefer
  the convenience methods over `matches!` plumbing.
- `Display` = normalized `href`; `Debug` = `Url("…")` (document no redaction).
  `port: Option<u16>` is `None` for missing-or-default via one shared
  `known_default_port` (`http`/`ws`→80, `https`/`wss`→443, `ftp`→21).
- `Url<B = GlobalBackend>`: stored handle defaults to zero-sized
  `GlobalBackend` (resolves global backend per call, panics if unregistered).
  `AnyUrlBackend` has a blanket `Deref<Target = U>` forwarding impl with
  `?Sized` targets (so `&T`, `Box<T>`, `Arc<T>`, `Box<dyn AnyUrlBackend>`
  work). No `'static` bound at interface level. `Deref` slot is also used
  for type inference — do not add competing `Deref` impls for marker types;
  use `Borrow` instead. Ops returning a new `Url` require `B: Clone`.
  Equality compares parsed value only, ignoring the handle.

## Platform-native model (greatest common denominator)

- Expose the GCD of `Windows.Foundation.Uri`, `NSURL/NSURLComponents`,
  Win32 `WinHttpCrackUrl`/`UrlCombineW`/`WinHttpCombineUrl`, and `CURLU`.
  Reduce interop cost; do not clone the `url` crate.
- Forbidden deps: `url`, `idna` crates (binary size; must use platform IDN/
  normalization). `percent-encoding` / `form_urlencoded` only where the
  platform lacks it.
- Keep native query/percent-encoding behavior as-is. Do not do per-character
  reprocessing to paper over `form_urlencoded` vs `NSURLQueryItem` vs `CURLU`
  vs WinRT differences (`+`/`%20`/`%2B`, …). Document divergence instead.
- Preserve `empty` vs `None` for nullable URL components (coalesce empty to
  `None` where possible). If a backend fundamentally conflates them, exclude
  that backend from that specific test with a comment — same as other
  unsupported-feature skips.
- `nyquest::Url` is HTTP-semantics and platform-dependent
  (winhttp rejects non-`http/https/ws/wss/ftp`). Non-HTTP schemes (e.g. `s3://`)
  must stay manual parsing (`split_once('/')`); using `Url` would make arg
  parsing platform-dependent and force `url` feature + registered backend.
- Backend helpers must still use backend-specific platform APIs, never
  hand-rolled string surgery for URLs/cookies. Prefer `&str` over `String`
  where possible.
- Cache parsed base URLs as native handles (e.g. store base as `CURLU`
  wrapper, `curl_url_dup` + `curl_url_set`) instead of hand-rolled
  `base_url` + relative concat. One parse per client.
- `curl` backend: keep all libcurl binding bits in `curl_ng/` (e.g.
  `curl_ng/url.rs`, `curl_ng/cookie.rs`, `curl_ng/string.rs`); upper layer
  keeps business logic only. Single `CurlString` + `Drop` in `curl_ng`;
  wrap `curl_easy_escape/unescape` with cached libcurl-version check for
  temp-handle need. `CURLU`/`curl_*` NULL means OOM → `panic!` (same as other
  `curl_ng` handles / Rust OOM default), no fallback path. Audit wrappers for
  soundness (`as_bytes_with_len(len)` is `unsafe` if `len` can exceed capacity).
  Use one originating error type as `E` instead of repeating
  `.map_err(|_| InvalidUrl)?`.

## `cfg` over `allow(dead_code)`

- Never add unconditional `#[allow(dead_code)]`. Move the `mod` into the
  existing platform `cfg` block (`cfg(windows)`, `cfg_if(all(target_vendor =
  "apple", …))`) so it is simply not compiled. `cfg_attr(allow)` is second best.
- Delete crate-private dead enum variants instead of allowing them
  ("API completeness" does not justify unreachable variants).
- Default for genuinely unsupported backend options: `cfg`-exclude the test
  with a comment documenting the intentional gap.
- Fix instead of excluding when fixable (e.g. backend not forwarding
  `user_agent`/`default_headers` into WS handshake). Known legitimate
  exclusions: winhttp WS `base_url` (`WinHttpCrackUrl/Combine` reject `ws://`);
  winhttp manual cookie management (see below).

## Features

- Single `progress` feature everywhere (`progress = ["nyquest-interface/progress"]`).
  Do not reintroduce `async-progress`/`blocking-progress` split or compat aliases.
  Gate `futures-core` on `async` so `blocking+progress` pulls no new crates.
  Update all manifests + GHA yamls when touching features.
- Model feature conjunctions as composite features since Cargo cannot express
  "dep X when A+B": `async-ws = ["async", …]`, `blocking-ws = ["blocking"]`,
  shared types under `any(async-ws, blocking-ws)`. Follow existing
  `async-stream`/`blocking-stream` pattern.
- Optional deps ride on their feature: `cookie_store` / `web-sys/Document`
  on `cookies`, etc. No hand-rolled cookie parsing.

## Tests (`nyquest-backend-tests`)

- One fixture/mod per area: `src/fixtures/*.rs`, `src/url/*`
  (`parse`/`escape`/`query`), `src/websocket/*`. Follow existing fixture
  convention (no per-file `mod tests` + `cfg(test)` wrapper).
- Common cross-backend tests go to `nyquest-backend-tests` in a dedicated mod;
  update `backend-tests-*.yml` (async/blocking/stream/progress) for every new
  feature.
- Cookie tests must cover the round trip (added cookie is sent with the right
  request; `Set-Cookie` is readable via the right URL params), assert
  attributes (domain/path/httpOnly/secure/expires) on both manual-add and
  server-response paths, and include a redirect-leak test (manual per-hop
  `Cookie` headers must not leak cross-origin).
- WS tests: concurrency/cancel paths carry ~3s timeout guards so deadlocks fail
  loudly instead of hanging CI; client-options tests mirror HTTP client-options
  tests; blocking iterator tests cover `FusedIterator`.
- Query-pair APIs must accept generic containers (`Vec<(String, Cow<..>)>`,
  `&[...]`, arrays, …), not exact `&[(&str, &str)]`.
- Doctests: prefer runnable over `no_run`; assert `Url.href` / `as_str` with
  hardcoded values instead of `let _ = …`.

## Examples

- `stderr` for logs/errors/debug (target URL, connected, close code/reason,
  errors), `stdout` for data only (e.g. `BTCUSDT: 60221.66` per line).
- Async examples run on `futures` (`futures::executor::block_on`,
  `futures.workspace = true`), not tokio. Verify with `cargo tree` showing no
  tokio. Reuse workspace deps.

## Verification / CI

- Select the package with `-p <package>` when running Cargo commands. Building
  unrelated packages together can unify incompatible `nyquest-interface` features.
- Before finishing, run formatting checks, `cargo check`, Clippy with
  `-D warnings` and relevant tests for the affected packages. Run
  `nyquest-backend-tests` with one backend at a time.
- `cargo-hack` powerset must pass per target, including odd combos like
  `url`-only on nsurlsession. Gate feature-gated mods only on that feature +
  platform (e.g. `url_backend` on `all(target_vendor = "apple", feature = "url")`,
  not behind `any(async, blocking)`).
- Cross-check Apple targets from Windows host:
  `cargo check -p nyquest-backend-nsurlsession --target x86_64-apple-darwin`
  (and `aarch64-apple-darwin` for exact CI triple) across `no-features` /
  `async,url` / `blocking,url` / `all-features`.
- Warnings are failures; fix dead code instead of allowing it.
- For PR review fixes, use `gh` CLI to read/resolve comments and reply.

## Threading / runtime independence

- Backends must be thread-safe; blocking clients usable on any thread;
  async clients/`Future`s are `Send`. Async clients must not require an event
  loop/runtime in the calling thread (backends may manage their own threads,
  e.g. curl `nyquest-curl-multi-loop` background thread, winhttp Windows
  threadpool + WinHTTP async callbacks; reusing the ambient runtime is allowed
  but must not be required).
- Audit WS backends for: split send/recv across threads (no shared lock that
  deadlocks), runtime-agnosticism (no `Handle::try_current()` per-call thread
  migration), cancel-safe `receive` (no `&mut` aliasing / type confusion on
  cancel reentry), sender lifetime independent of `Client` drop.
- WASM `!Send` browser types go through existing `SendWrapper` (interface
  requires `Send + 'static`).
- When reqwest reuses an ambient Tokio runtime, the caller keeps it alive.
- Bound pending WebSocket receive queues. After a WebSocket error, further
  operations on either half are unspecified. The blocking iterator still fuses.
- Document callback threading per API. Callbacks running on backend threads
  should return promptly and never wait for work that needs the same thread.
- Progress design: support blocking+async and upload+download; expose GCD of
  backend progress; `nyquest-interface` stays channel/sync-free abstraction.

## Backend-specific notes (do not regress)

- `reqwest`: build cookies on `cookie_store` (mirror reqwest `Jar` internals),
  use `matches()` for full-attribute retrieval, not string-split `Cookie` headers.
- `curl`: normalize IDNA via CURLU `PUNYCODE`; cookie add/get must agree on
  domain form (Netscape format; localhost trailing-dot rejected by libcurl).
- `winhttp`: use Win32 URL APIs only; drop manual cookie-jar emulation —
  manual management methods return `Unsupported` (`io::ErrorKind::Unsupported`),
  keep native auto-cookies and `cookies` feature forwarding (feature unification
  requires the impl); skip explicit-management tests for winhttp.
- `wasm`: blocking cookies via sync `document.cookie` (Cookie Store API is
  async-only); document-origin scope only.
- `nsurlsession`: cookies via `httpCookieStorage` (`cookiesForURL` sync;
  `getCookiesForTask` async variant in async client).

## Docs

- Run docs with the nightly toolchain (e.g. `cargo +nightly doc`, keeping
  `--cfg docsrs` / `--all-features` as needed), because
  `#![cfg_attr(docsrs, feature(doc_cfg))]` requires nightly for `doc_cfg`.
- `Url` docs lead with simple `GlobalBackend::parse()` usage + `url_query!`
  mixed-type example; backend generics go later under "Custom backends".
- Keep docs in sync when changing generics/`Deref`/`Borrow` design.
- README feature lists must be updated when features change (e.g. mark
  progress complete).
- Doc link paths never use the `r#` prefix, even for raw-identifier modules:
  write [`async::WebSocket`](crate::async::WebSocket), not
  `crate::r#async::...`. Real code samples still need `r#`
  (e.g. `nyquest::r#async::get`) to compile.

## Release

- Release content + per-crate version bumps + tag creation + `cargo publish`
  scripts are drafted from `git log` since last `nyquest-vX.Y.Z` tag.
  Publish with all features; `nsurlsession` publish/check uses
  `--target x86_64-apple-darwin`.
