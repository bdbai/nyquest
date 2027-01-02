# Nyquest

[![crates.io](https://img.shields.io/crates/v/nyquest.svg)](https://crates.io/crates/nyquest)
[![Released API docs](https://docs.rs/nyquest/badge.svg)](https://docs.rs/nyquest)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](./LICENSE)
[![CI](https://github.com/bdbai/nyquest/actions/workflows/run-tests.yml/badge.svg)](https://github.com/bdbai/nyquest/actions/workflows/run-tests.yml)

A truly platform-native HTTP client library for Rust.

## Why Nyquest?

You should ask the other way around: why shipping an entire HTTP stack with your application when you know your users already have WinHTTP/NSURLSession/libcurl/whatever HTTP client library available on their system?

The `nyquest-interface` crate provides only an abstraction over the HTTP client operations. The actual functionality is implemented by Nyquest backends that talk to either platform APIs or third-party libraries. Even though Nyquest API interface has an async variant, it is not tied to any specific async runtime. Instead, the backends will as much as possible utilize the async mechanism or event loop provided by the system, or manage an event loop for the application. This way, end application developers can easily choose and switch among HTTP client implementations without thinking too much about the details. Library authors can also consume HTTP endpoints without worrying about which async runtime the end application uses.

By using platform native APIs, users will automatically benefit from system-managed security updates, functionality improvements, cache management, global proxy settings etc. that are tightly integrated with the operating system. [^1]

As an end application developer, consider Nyquest if you:

- want to behave like a good citizen on the user's system,
- want to honor the user's system settings for HTTP client, such as proxy,
- do not use an async runtime at all, or
- do not want to pull in the whole hyper or reqwest stack hence to reduce the binary size.

See the [binary size comparison with reqwest and ureq](https://gist.github.com/bdbai/9e934256521f4b609020eb84928a54ca) for measurements on Windows, Linux and macOS.

As a library author, consider Nyquest if you:

- want to provide a flexible way for users to choose their HTTP client implementation,
- do not want to assume the async runtime of the end application, or
- do not want to bring maintenance burden of depending on the whole hyper or reqwest stack to your users.

Meanwhile, you might not need Nyquest if you:

- want to minimize the overhead introduced by abstraction or interop with external libraries,
- want to keep every single byte of HTTP requests sent over the wire under your control,
- already have reqwest in your dependency tree, or
- are already maintaining bindings to various HTTP client libraries.

[^1]: Subject to the backend's capability.

On top of the `nyquest-interface` crate and backend crates, the `nyquest` crate provides a convenient, user-friendly API for Nyquest users, including library authors and end application developers.

## Package Structure

- `nyquest`: The main crate that provides a user-friendly HTTP client API.
- `nyquest-interface`: The interface crate that defines the API for Nyquest backends and hosts the global default Nyquest backend.
- `nyquest-preset`: The umbralla crate of recommended Nyquest backends on various platforms.
- `nyquest-backend-<backend>`: The backend crate that implements the Nyquest interface for a specific HTTP client library or platform API. Currently, we have:
  - `nyquest-backend-curl`: libcurl
  - `nyquest-backend-winrt`: UWP/WinRT [HttpClient](https://learn.microsoft.com/en-us/uwp/api/Windows.Web.Http.HttpClient)
  - `nyquest-backend-winhttp`: WinHTTP
  - `nyquest-backend-nsurlsession`: `NSURLSession`
  - `nyquest-backend-reqwest`: reqwest (with WASM support)
- `nyquest-backend-tests`: The test framework for Nyquest backends going through `nyquest`.

## Community-supported Backends

- [`compio-rs/cyper`](https://github.com/compio-rs/cyper): An HTTP library based on compio and hyper.

## Roadmap

We want to keep Nyquest itself as a greatest common divisor for all backends, therefore the API surface is subject to change along with the development of backends.

The following items are planned in MVP:

- [x] Nyquest blocking API
- [x] Nyquest async API
- [x] Backend: WinRT HttpClient
- [x] Backend: WinHTTP
- [x] Backend: libcurl
- [x] Backend: NSURLSession
- [x] Backend: reqwest (with WASM support)
- [x] Client Options
- [x] Cookie management
- [x] Streaming download
- [x] Streaming upload
- [x] WebSocket
- [x] Test framework for backends
- [x] Presets
- [x] Documentation
- [x] Progress tracking
- [x] URL manipulation utilities

Future work may include:

- [ ] Backend: WASM fetch
- [ ] Direct file upload/download support
- [ ] Middleware infrastructure
- [ ] Telemetry
- [ ] Backend: Plugin FFI via libloading
- [ ] Backend: Mock
- [ ] Backend: libsoup3
- [ ] Backend: QNetworkAccessManager
- [ ] Explore alternative options on Android other than libcurl

## AI assistance disclosure

Since the WinHTTP backend (`#44`), development (WinHTTP, WebSocket,
cookies, progress tracking, URL utilities) has been written with extensive
assistance from AI coding agents, directed and reviewed by the maintainer:

- The maintainer writes the spec, reviews every diff, requests revisions,
  resolves PR review comments, and runs manual verification. Nothing is
  merged blindly from the agent.
- Large features go through heavy iteration — typically dozens to hundreds
  of review–revision rounds per feature before merge (see e.g. `#44`,
  `#55`–`#59` and the URL follow-ups in git history).
- Every change is gated by automated checks: `cargo fmt --check`, `clippy`
  with `-D warnings`, the `nyquest-backend-tests` cross-backend matrix,
  `cargo-hack` feature-powerset checks (including Apple-target cross-checks),
  plus doctests and examples.
- Backend behavior differences are verified against real platform APIs rather
  than assumed by the model; intentional parity gaps are documented in code
  and tests instead of being papered over.

## License

Licensed under Apache License, Version 2.0 or MIT license, at your option.

Backend implementations and their adapter crates may have different licenses. Please refer to their respective READMEs for details.

A part of the code in this repository is derived from [http-rs](https://github.com/hyperium/http). Refer to their [LICENSE](https://github.com/hyperium/http/blob/master/README.md#license) section for details.
