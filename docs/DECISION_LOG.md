# Decision log

| ID | Date | Decision | Rationale | Rejected alternatives |
|---|---|---|---|---|
| DL-1 | 2026-11-18 | Use the egui/eframe GUI (prototype gate in Stage 9) | Dense tool UI, `show_rows` virtualization, single exe, no WebView | Iced (more boilerplate for many panels), Slint (DSL and licensing), Tauri (JS/TS frontend and WebView2) |
| DL-2 | 2026-11-18 | Put the Cargo workspace under `rust/`, with 8 crates | Keeps Python runnable; clean layering | One crate (poor isolation) |
| DL-3 | 2026-11-18 | Keep every feature. Playwright and Selenium both move to one CDP backend; cookie import and Cloudflare get Rust equivalents | Owner: "keep every feature; identical or better" | Dropping Selenium/cookies/cloudscraper |
| DL-4 | 2026-11-18 | Python plugins move to external-process plugins speaking JSON | Python cannot run inside a pure Rust binary | Embedding Python (needs a runtime) |
| DL-5 | 2026-11-18 | Store secrets in the keyring by default | Fixes SEC-3 | Plaintext default |
| DL-6 | 2026-11-18 | Generate golden fixtures from the live Python functions (`fixtures/export_*.py`), with machine paths replaced by `<ROOT>` | Parity evidence comes from the reference implementation, not from agent claims | Hand-written expectations |
| DL-7 | 2026-11-18 | Claude pre-fetches crates; agents build with `--offline` | Luna's sandbox cannot reach crates.io (`SEC_E_NO_CREDENTIALS`) | — |
| DL-8 | 2026-11-18 | Path helpers reject **any** link or junction component inside the output root (stricter than Python) | Sol review: dangling links bypassed the existence-based check | Resolve-then-check (TOCTOU-prone) |
| DL-9 | 2026-11-18 | `copytree_merge_safe` returns a `CopyReport` (copied plus skipped with reasons) instead of logging | Observable, testable; replaces Python's logger warnings | Silent skip |
| DL-10 | 2026-11-21 | On Windows the shared HTTP client uses the native TLS stack (reqwest `native-tls`, Schannel); other platforms keep rustls | Vercel bot protection (faproulette.gg) answered 429 to the rustls TLS fingerprint under crawl load while Python requests and curl got 200; every page then fell back to the browser (32 min, 70 failures). With Schannel: 588/588 files like Python, no browser fallback, 12 min. Owner approved (D8) | Smarter browser fallback only (still slow); leaving rustls (incomplete downloads) |
| DL-11 | 2026-11-21 | Website mirror retries like Python's urllib3 session (3 retries on 429/500/502/503/504 and transport errors, Retry-After, 0/2/4 s backoff, own budget per redirect hop) and sends Python's session headers | Python parity; a single 429 previously switched the whole crawl to the browser | Browser fallback on first failure |
| DL-12 | 2026-11-21 | Browser-transport preference applies only to the start origin; cross-origin assets keep the native client | Python fails every CDN asset once the preference is set (the browser transport serves only the start origin). Documented deviation, better than Python | Exact Python behaviour |
| DL-13 | 2026-11-21 | Automatic recovery pass before ICC/Pure Website output is finalized (10 s cool-down, then Retry Assets once; never overwrites existing files) | Python offers recovery only as a manual action; rate-limited sites leave avoidable gaps | Manual only |
| DL-14 | 2026-11-21 | Plugins exchange request/reply through per-call temp files instead of pipes | A plugin descendant inheriting the pipe could block a reader thread forever; no unsafe Job Object code needed | Windows Job Objects (unsafe FFI) |
| DL-15 | 2026-11-22 | Browser cookies come from `yt-dlp --cookies-from-browser` (exported into a private temp jar, deleted after parsing) instead of a Rust port of browser_cookie3 | No browser-database decryption code or crypto dependencies in this project; yt-dlp is already required for audio and handles more Chromium encryption variants. Owner approved porting F-045 (D3) | Native DPAPI/AES-GCM decryption (unsafe FFI, new crates) |
| DL-16 | 2026-11-22 | Make root `crates/` the primary Rust workspace, keep Python runnable under `old/`, and keep parity fixtures/scripts public; ignore local AI configuration and installed skill collections | Clear Rust-first layout with reproducible public parity evidence; keep machine-specific agent tooling out of releases | Workspace under `rust/`; committing local AI skill bundles |

**Update 2026-12-03.** DL-13's automatic website recovery still runs before
finalization. Wayback is a separate, per-download opt-in. The final archive
report counts the assets still missing after recovery.
