# Changelog

User-facing changes are listed by release. Current setup and troubleshooting
instructions are in [README.md](README.md) and the linked guides.

## v1.1.14 — January 1, 2027

### Cloudflare and networking
- Add TRAWL support to the desktop and CLI, with a separate saved solver URL and connection test. Use `--cloudflare trawl` and optionally `--solver-url`.
- Decode HTTP text using the declared charset while keeping response size limits.
- Correct URL resolution when a reference has an empty authority.

### Archives and output
- Prevent recursive copies when source and destination folders overlap, and preserve Windows UNC paths.
- Sanitize Windows output names and reject ZIP entries that cannot be safely extracted.
- Recognize distinct CP437 archive names and preserve Python-compatible JSON escaping for DEL.

### Settings privacy
- Remove sensitive URL fragment and semicolon-separated query parameters from portable settings exports.

Regression tests cover these fixes. The Rust workspace tests and Clippy checks pass.

## v1.1.13 — December 30, 2026

### Maintenance
- CI fix: moved test modules to the end of their files (`cyoa-parse/deep_scan.rs`, `cyoa-desktop/app.rs`, `cyoa-desktop/settings_dashboard.rs`, `cyoa-core/lib.rs`) so the `items_after_test_module` clippy lint in Rust 1.101 passes with `-D warnings`. No functional changes.

## v1.1.12 — December 30, 2026

- ICC and Pure Website resume verified assets after an interrupted download. SQLite checkpoints also cover assets saved by Deep Scan.
- Image cache writes track disk usage across processes and scan less often. Cache clearing and eviction preserve consistent state after errors.
- Batch imports stream Unicode text and sparse spreadsheets. CSV delimiter detection handles leading comments, and queue exports stream to an atomic destination.
- The desktop handles large queues and pre-flight results in smaller batches, and preserves download history for update checks.
- Project parsing keeps exact large JSON and JSON5 integers. Browser capture handles DevTools timestamps and skips covered controls during safe interactions.
- Asset recovery preserves existing manifests and reports, and package verification accepts a UTF-8 BOM.

## v1.1.11 — December 24, 2026

### Maintenance
- Version bump across the workspace: `VERSION`, `Cargo.toml`, crate dependency pins, the GUI help guide, the README badge and `SECURITY.md`.
- Repository cleanup: stale Python caches and superseded local release binaries were removed.
- Documentation review: all Markdown files are in English.
- Release pipeline: the Windows desktop executable is published as a GitHub release asset.

## v1.1.10 — December 24, 2026

### Fixes
- Parity bug hunt against the Python reference: CYOAP auto-detection accepts `dist/` payload pairs larger than 256 KiB and BOM-prefixed JSON; CYOA.CAFE HTML discovery also reads inline `<script>` JSON and viewer URL fields; audio ids ignore the URL query and fragment; the CYOAP probe decodes like `utf-8-sig`.
- URL handling: canonicalization keeps the trailing slash after a final `.`/`..` segment and matches `urllib.parse` for empty, multi-colon and out-of-range ports; `urljoin` follows CPython (empty-segment filtering, empty query inheritance, relative path after a host); the SSRF screen treats an empty port as the scheme default.
- CLI: a batch row's folder/ZIP mode is no longer overridden by global `--icc`/`--icc-folder` (and siblings); `HTTP://` and padded URLs are accepted; `~` expands in the modernize paths.
- Storage/parse: project payload detection uses Python's 21 scored keys and its case-insensitive regex; the image-cache limit saved in Settings is honoured by GUI runs; a missing YouTube cookie file blocks a GUI run instead of being dropped.
- Engine: gallery-dl attempts are not followed by redundant direct HTTP attempts; Retry Audio does not write project JSON after Cancel; the asset base for project data is the viewer route (with the CYOA.CAFE authoritative-viewer exception); deep-scan effective URLs persist; CSS `@import` files and JS font loaders are regenerated; runtime array spans count characters, not bytes; relative `urljoin` results no longer drop the host slash.
- Network: the FlareSolverr payload uses the target scheme's proxy, honours the bypass list, and keys sessions by route; browser cookie handoff keeps domain/path/secure attributes and same-named cookies.
- GUI: Queue URLs and Serve actions from the Library panel are no longer discarded when the panel closes; Font Analysis without Fonts no longer turns a GUI run into analysis-only; settings search status is translated; project names are shown untranslated.
- Fixture generators: the `rust/fixtures` path left over from the repository restructure is corrected to `fixtures`, so the parity exporters write where the tests read.
- AI budget: a saved `ai_max_calls_per_download` of 0 falls back to 3 like Python (and the regenerated fixture).
- CLI: the async runtime now runs on a dedicated 16 MiB-stack thread. A CYOAP asset download overflowed the 1 MiB Windows main-thread stack in debug builds (stack overflow crash, reproduced on the pure Python-vs-Rust parity run).
- Pure Website Auto: failure reports name the viewer entry URL as `Source CYOA`, not the captured `project.json` (Python passes the entry URL).
- Project discovery no longer lists an inline script loader a second time (`inline_script_N`) when its `app.*.js` bundle was fetched successfully; the inline text is still kept when the fetch fails. Matches Python.
- `fixtures/export_cyoap_site.py` runs the Python CLI from `old/` again after the repository restructure, and the regenerated fixture is unchanged.
- URL primitives (differential fuzz against Python): scheme detection follows `urlsplit` (ASCII-letter first character, scheme characters only), an all-dots host is rejected after trimming, the port is validated lazily (`isdigit` and 0–65535) so path-only helpers behave like `urllib`, and `truncate_display_url` handles netloc-less text like Python.
- Project payload detection retries a failed lookbehind one character later like Python's regex engine, so a quoted key right after a digit is still scored.
- CYOAP asset candidates resolve `//host/...` against the real base and follow CPython `urljoin` for absolute, foreign-scheme and empty-base values (differential fuzz against Python).
- Archive checkpoints: metadata floats are serialized like Python's `repr` (`1e-07`, `1e+20`) and checkpoint DB names canonicalize the folder like `abspath`/`realpath` (dot segments, mixed separators, trailing spaces/dots), so Rust and Python agree on the checkpoint file.
- Audio: the invalid-JSON fallback also patches full non-YouTube URLs and already-local `bgmId` paths; ffmpeg is found outside PATH (registry PATH, winget/scoop/choco/yt-dlp/Downloads locations); valid project JSON keeps Python's float text.
- Image cache: a verified hit refreshes the payload's mtime, so eviction stays LRU instead of FIFO.
- Settings load: a one-time secret migration re-reads the file under the write lock and merges only its own changes, so a concurrent save is not overwritten.
- Offline viewers: Python truthiness (`[]`/`{}` are false) and percent-decoding of viewer paths; a plugin engine detector stops after cancellation.
- AI Assist: "Clear key" always drops the live session key; limit fields accept the settings schema's ranges; "Test" works with AI mode off; Auto-detect and Pre-flight probes use the Cloudflare/FlareSolverr configuration.
- CYOA Manager: an unset enabled flag defaults to "on when a library DB is found", like Python.
- Integrity check: CSS comments are stripped before dynamic path inference (no ghost references).
- Archive route manifest: Rust records synthetic route-redirect link bases for resume; `# Project Base` in `failed_images.txt` is a documented Rust addition (see `docs/RUST_GUIDE.md`).
- Output naming removes tab/CR/LF characters from the URL and strips leading control characters like `urlsplit` (differential fuzz against Python).
- Archive validation replays the member checks over the raw central directory in Python's order (the `zip` crate's by-name index hides exact duplicates), so duplicate paths, symlink-vs-unsafe-path priority and stored metadata match `zipfile`.

## v1.1.9 — December 2, 2026

### Fixes
- Audit fixes (round 3): redirect hops are checked against private addresses, DNS honours record TTLs and tries alternate addresses, sturdier JSON5, Retry Images resolves relative paths using `# Project Base` in `failed_images.txt`, YouTube-only progress, Wayback recovery only when enabled, partial archives report real failure counts, itch.io HTML5 cache validation and redacted signed URLs, CSS `content:` strings preserved, JS module imports and CDN chunk maps localized, bounded DNS/AI helper threads, closest compatible registered viewer version fallback.
- Cloudflare Auto mode remembers an unsolved challenge for 10 minutes for the same scheme, host, and solver settings. Challenged assets can proceed to browser fallback without repeating the solver timeout for each image.
- Image-search proxy links (DuckDuckGo `iu/?u=`, Google `imgres`) that no longer answer fall back to the original image they wrap.
- CYOAP Vue assets download in parallel using the configured worker count, capped at 16.
- A rejected Discord bot token (HTTP 401/403) is reported once and expired Discord links are skipped for the rest of the run, instead of failing every link.
- Batch lists with an unknown file extension are read as plain text (falling back to CSV) instead of being rejected.
- Audit fixes (downloads): quoted CSS `url("a (1).png")` and cache-busted Markdown images are found; document links (`.pdf`, `.html`) are no longer fetched as images; malformed `Content-Type` values never reach project JSON; CYOAP skips HTML error pages served as assets or nodes; template image guesses no longer produce `-suffix` or root-level noise; failures of cache-busted guesses whose file was saved one folder deeper are dropped.
- Audit fixes (Serve): the CLI no longer clears saved game progress unless `serve_clear_on_start` is on, only serves the folder a single download produced, ignores `--serve` in batch mode, and exits non-zero when the server cannot start; byte-range requests (media seeking), port 80, `.cjs` scripts and non-ASCII file names work; links to folders outside the preview answer 404.
- Audit fixes (GUI): job status, progress card, Retry results, update results and several labels follow the selected language; network settings save only edited fields; session AI keys stay bound to their provider; credential tests honour the VPN guard; a moved preview folder reopens the picker; withdrawn releases clear their button.
- Audit fixes (safety): credentials are not forwarded to FlareSolverr or written to AI error logs; integrity and verify checks ignore links and special files; verify matches 404 reports by exact status and package path; viewer selection skips registered viewers whose archive is gone; the viewer registry is locked across app instances.
- Audit fixes (network, storage): truncated UDP DNS replies retry over TCP, DoH honours the port override, DNS names are length-checked and ISP-block marks expire; FlareSolverr sessions start with the selected proxy and its URL keeps `/v1` in the path; the image cache never deletes foreign files, never stores what it cannot read back, checks bucket links on read and keeps other instances' mappings on a read error; checkpoint relocation keeps WAL data and survives a failed move; ZIPs with over-long path components are rejected before extraction.
- Audit fixes (engine): parallel CYOAP assets claim shared paths deterministically and stop on a write error; template guesses respect the site budgets and Windows case; deep scan only skips a reference whose exact local file exists; Wayback is a per-download setting; mirror fallbacks are tracked under the mirror host; cached files keep their real media type; itch.io success requires this game's files; `--analyse-fonts` alone writes no archive; script discovery honours `<base href>`; Serve Tools never inject inside a textarea; busy cache actions say so instead of vanishing.
- Desktop GUI: Indonesian mode now translates the whole app (Settings, dialogs, CYOA Manager, Reports, AI panel, progress and status lines, viewer recommendations); English mode no longer shows Indonesian text in Pre-flight and Retry Assets.
- Wayback fallback is a Settings switch (off by default) and `--wayback` flag.
- Interrupted downloads: an unfinished website folder is marked, `--verify` fails it, and downloading again restarts it in place instead of leaving the half-finished copy next to a new `_1` folder.
- Settings import keeps Serve, itch.io, gallery-dl, theme, UI scale, Discord refresh, CYOAP Vue first and Wayback settings instead of dropping them as unknown; `settings.json` records the running app version.
- CLI Modernize works without `--viewer-collection` (uses the registered offline viewers) and honours the proxy, DNS and VPN guard.
- `--verify`: analytics scripts, a missing `favicon.ico`, and dependencies with a matching HTTP 404/410 in the package reports are notes. A folder holding only logs fails.
- `-L` with a missing local file says so; `--write-manifest` requires `--verify` instead of being ignored.
- Help / Guide: CLI examples use `cyoa-downloader.exe` and the current flags.
- CYOAP Vue sites are detected automatically in ICC Folder/ZIP modes, not only when CYOAP mode or "CYOAP Vue first" is chosen.
- Custom JS sites: images named in story data and loaded through a script template (`image/${name}.webp`, `imageSrc + "card/" + id + ".webp"`) are now downloaded, checked folder by folder and fetched in parallel.
- Pure Website / ICC folders: files the saved pages still reference but no stage fetched are downloaded before the report is written.
- Reports no longer list hundreds of false failures: guessed paths that the server does not have, a file found under another folder, or a Google Fonts file re-resolved against the stylesheet host.
- Clearer errors: deleted pages report HTTP 404 or 410, rate-limited pages report HTTP 429, and unreachable asset hosts report a connection failure.
- Output names no longer include the page file: `CYOAs/BranchingHeart/index.html` is saved as `CYOAs_BranchingHeart`, not `CYOAs_BranchingHeart_index.html`.

## v1.1.8 — December 2, 2026

### Fixes
- Network: the VPN guard is re-checked before every redirect hop and POST; CDN headers follow redirects; a corporate proxy on a private address is no longer blocked, while a direct request to that proxy host still is; a date-form `Retry-After` no longer stalls a download; oversized or broken downloads report the real error (and are retried) instead of "cancelled"; custom DNS-over-TCP/TLS tries every server address without one dead address using up the timeout.
- Reports: `failed_assets.txt` is appended to instead of overwritten by later batch rows or resumes; the Reports Center shows real asset errors, including for jobs that fail at the end.
- Cancellation: Retry Assets/Images/Audio and modernization stop on Cancel (including an in-flight fetch); yt-dlp/ffmpeg and plugin child processes are killed with their whole process tree, also when the app is closed.
- Modernization uses the network settings you just applied (VPN/proxy/DNS), not an older saved copy.
- AI keys: moving to keyring storage never deletes a key before it is safely in the keyring; Clear Key and the Enabled toggle no longer bring back a cleared key or drop the session key after reopening Settings.
- Offline viewers: a registration rejected because `viewers.json` is unreadable leaves the existing archive untouched; registering and removing viewers at the same time is safe.
- Retry Images no longer corrupts longer JSON-escaped URLs that share a prefix.
- YouTube music: an outdated yt-dlp is updated automatically (fixes HTTP 403 on tracks); `yt:ID` track links are recognised.
- Images: expired DeviantArt links get a fresh token; blocked Gelbooru servers and DNS-blocked hosts (e.g. neocities) are reached through a working mirror or public DNS; files the origin deleted (404/410) can be recovered from the Wayback Machine when archived.
- CYOA.CAFE: credit links in text are no longer treated as missing images; ICC builds with the project inside `app.js` download in full; custom-engine sites keep all their assets.
- Offline viewers: analytics scripts are skipped, bundle-internal module names are no longer fetched, and reports say "HTTP 404" instead of "request failed".
- Cache: "Access is denied" while antivirus scans a new file is retried instead of failing.
- Plus the pass 5–6 bug-hunt fixes across CYOAP, CYOA.CAFE, fonts, routes, itch, ZIP output, DNS, preview, audio, embedding, verify, updates and the CYOA Manager (see the commit history).

## v1.1.7 — November 26, 2026

### Fixes
- Settings: a temporary read failure of `settings.json` is reported instead of silently falling back to defaults that a later save would write over your preferences. CLI network/Cloudflare saves no longer overwrite AI flags saved in the same run.
- AI keys: clearing the OpenAI key no longer erases the Anthropic key; saving the AI panel no longer wipes other providers' plaintext keys; Clear Key removes the provider's key from both settings and the OS keyring.
- Safety: writes no longer follow linked `audio`/`fonts` folders or a linked `failed_urls.txt` out of the output folder; crafted itch.io file names cannot escape `itch_assets`; the browser-profile cleanup only removes its own profiles; preview and checkpoints no longer hang on named pipes.
- Cancellation: ZIP packaging, static CYOA.CAFE galleries, cyoap_vue sites, itch HTML5 preparation and archive route recovery stop on Cancel instead of publishing partial results as success; `--serve` stops on Ctrl+C.
- Downloads: HTTP 304/206 responses and empty images are no longer saved as successful downloads; cyoap_vue fails when the entry page is missing and keeps extensionless images byte-exact; an explicit `…/index.html` entry is saved in place; a refreshed Discord attachment URL always gets its own attempt.
- Parsing and scanning: a commented-out declaration no longer wins over the live project; `/*/` comments, cache-busted BGM tracks (`?v=2`) and CR-only batch TXT files are handled; deep scan no longer drops candidates beyond the per-round cap or rewrites hostnames during Vite retries; large bundles scan in linear time.
- Robustness: concurrent audio conversions and font downloads cannot overwrite each other; history updates within one process are serialized; legacy checkpoint migration keeps records still in the SQLite WAL; very long URL paths produce a bounded folder name; ZIP64 is used for members of 4 GiB or more; `\\server\share` paths stay UNC paths; a `*` proxy bypass also covers IP literals.
- Modernizer: failed sites count as failed (CLI exit code) and an output folder inside the library is no longer copied into itself.

- More fixes: inline scripts that create elements are no longer dropped; JSON-escaped asset paths no longer add bogus failed assets; deep-scan Vite/CSS/route/AI retries respect the run budget; CYOA.CAFE slug refresh picks up a changed viewer; cyoap_vue follows entry redirects for relative assets; route resumes keep saved link bases; a cached failed fallback can still be repaired by browser capture; headless route fallbacks that redirect out of the story are rejected; download history is locked across processes; DNS answers for unrelated names are ignored (CNAME chains followed); malformed DoH endpoints are rejected; a scheme-less `HTTPS_PROXY` also routes the browser fallback.

### Serve preview
- Serve now injects native **Serve Tools** into served HTML pages: a ⚡ Tools bar (Clear state, Reveal UI, Clean preview, help) and the ⚙ cheat panel (points, select/deselect, audio unlock; follows the Cheat panel setting). `/__serve_tools__` explains them; `?no_tools=1` gives a clean page. Downloaded files are never modified and no third-party script is loaded.

### Desktop GUI
- **Serve preview** card: port, open browser on start, inject Serve Tools on/off, start with cleared storage, serve automatically after a website download (`serve_*`, also read by the CLI); **⧉ Copy URL** next to Stop Serve.
- **Modernize CYOAs**: a whole library or one CYOA folder, viewers from the registered offline viewers or a collection folder, analyze-only report, optional internet fetch for missing viewer assets, live progress, Cancel and Open output.
- **Appearance** (Settings → Download): theme mode, accent presets + custom color picker/hex, per-color overrides for dark and light palettes, UI scale 80–150 %, reset to defaults (moved out of the header; saved as `theme_mode`, `theme_accent_color`, `theme_custom`, `ui_scale`).
- **JavaScript Archive presets** (Fast / Balanced / Complete offline) fill all archive limits in one click.
- **Deep Scan limits**: rounds, candidates per round, max file size, max requests and total size (`deep_scan_*`, also used by the CLI) with presets; defaults unchanged.
- **Serve preview port** setting (`serve_port`, 0 = random); the CLI uses it when `--serve-port` is not given.
- Fixed a startup crash when a new Download feature switch had no badge color.
- **Start Serve** is always clickable; without a website from this session it asks for a folder.
- Maintenance: **Verify output** (verify / write manifest) and **Modernize library** cards.
- Download settings: **CYOAP Vue first** switch; itch.io options (mirror web builds, itch.io only, parallel downloads). Analyse fonts without Fonts runs analysis only, like the CLI.
- Network: session-only **Allow internal network hosts**. Integrations: gallery-dl mode / executable / config controls.
- The main-window **AI Assist** checkbox now works (it was a placeholder) and is saved as `ai_enabled`.
- AI panel: new fields for max AI calls, HTML/JS character budgets and temperature.
- Header accent-color presets (`theme_accent_color`).
- Discord card: toggle to turn attachment-URL refresh on or off (`discord_refresh_enabled`, also honoured by the CLI).
- The itch.io downloader toggle now actually runs the itch-dl backend for itch.io URLs, as in the CLI.
- **Cheat panel** toggle now controls the cheat overlay in generated offline viewers.
- Shown values now match what runs: HTTP/2 is read from `settings.json`; JavaScript interaction **Off** really runs off; gallery-dl **force** mode is kept when toggled; manual **Serve** respects the Serve preview toggle.

## v1.1.6 — November 22, 2026

### Rust application (primary)
- Windows releases provide a standalone desktop `.exe` and a companion third-party license archive; the CLI remains available from source.

- The Rust CLI and desktop app are now the primary application; the runnable Python reference remains under `old/`. Rust crates and parity fixtures are in root `crates/` and `fixtures/` folders.
- Native Rust CLI and desktop app with Python-identical outputs on the
  regression fixtures and on real sites (see `docs/TEST_RESULTS.md`).
- Browser fallback runs behind a local relay that blocks internal addresses
  and keeps proxy passwords out of the browser.
- Windows uses the system TLS stack, so sites with bot protection serve the
  Rust app like the Python app.
- Website downloads retry rate-limited requests like the Python app and run an
  automatic recovery pass for assets that still failed.
- Settings export also removes passwords and keys embedded in URLs.
- Cookies from installed browsers are used for protected assets and YouTube
  audio; Retry Assets continues interrupted route archives; viewer archives
  shipped next to the program are registered automatically.


- Keep website archive checkpoint databases in the application profile instead
  of creating `_audit` inside downloaded stories. Preserve interrupted-archive
  recovery and migrate owned legacy databases without removing unrelated files.
- Prepare download output names, modes and resume identities in the worker from
  a frozen queue copy. Yield between batches so Tk can service input and Cancel
  while large queues are prepared; later edits cannot change the active run.
- Validate existing cached payloads with streaming SHA-256. Skip unchanged
  index flushes and snapshot only changed aliases for ordinary merges. Reject
  older same-process flushes after Clear so stale aliases cannot reappear.
- Page Reports Center cards and share row fonts; prepare snapshots, export CSV,
  and format failed-item copies in window-owned workers. Keep full exports
  independent of the visible page/filter, and preserve previous CSV files on
  cancellation or failed writes.
- Keep incremental generated-image metadata during deep scans instead of all
  scanned bundle bodies. Reuse up to 8,192 canonical URLs within one scan and
  avoid repeating a full constructor search for each generated Entry class.
  The compatibility inference helper preserves joined-source fragment behavior.
- Keep sidebar mouse hover local to the touched mode row; avoid reselecting the
  active mode, refreshing its description, and reading settings on every leave.
  Reuse unchanged row styles and build the current progress workspace directly
  instead of constructing and destroying the obsolete three-card workspace.
- Stop hidden/idle progress animations, draw changing progress only when visible,
  and use one paced animation timer for visible unknown-length transfers. Restore
  current telemetry when details or the window become visible again.
- Measure GUI startup through main-window mapping and a delivered Tk event.
  Omit pandas development-test data and Selenium helpers for other platforms
  from Windows packages while retaining native helpers and runtime integrations.
- Add atomic mirror asset/route checkpoints and verified interrupted-archive
  continuation through Retry Assets, including recovery before a final manifest
  exists. Reject changed hashes, profiles/cookies and superseded metadata writers.
- Validate eligible native binary assets with conditional GET on explicit resume;
  preserve complete URL queries and keep full-fetch fallbacks for unsafe metadata.
- Skip unchanged text localization passes and reuse unchanged queue checkpoint
  metadata during catalog refresh. Keep the readable `Title/index.html` layout.
- Add paired scan/resume benchmarks and extracted-package source/runtime checks.

## v1.1.5 — November 15, 2026

- Store real-queue viewers directly as `Title/index.html`, keeping internal IDs,
  staging, and process logs in `_audit`. Preserve authored title tags, use numeric
  suffixes for duplicate names, and provide a recoverable organizer for older
  `Title [ID]/archive` outputs without downloading assets again.
- Consolidate performance reports into an English guide and a current roadmap.
  Keep generated downloads, audit output, caches, and Windows build artifacts
  outside the source distribution. Publish both standalone and portable builds.
- Reuse completed native source-response headers in successful GUI history
  records, avoiding a second metadata request when URL/query, session, and
  profile match. Keep one small header snapshot per job, discard stale or
  superseded snapshots, and retain background probes for compressed, varied,
  redirected, streaming, conditional, partial, or otherwise ineligible responses.
- Persist successful GUI download history before optional network metadata
  collection. Run probes on one bounded background worker, coalesce repeated
  URLs, discard superseded/profile-changed/cancelled results, and retain the
  synchronous history API. Report incomplete metadata baselines explicitly
  during update checks instead of marking them current.
- Poll runtime settling/scroll waits in cancellable 50 ms slices and drain
  completed responses during waits. Keep delayed-asset budgets, exclude known
  archive noise from ready-gate pending checks, scope request tracking to each
  route, and release browser references before native mirroring.
- Reuse completed small runtime GET responses as run-scoped temporary files
  instead of fetching them again. Keep URL/query identity, normal CSS/JS and
  safety checks, fallback for large/compressed/partial/unknown-size bodies,
  cleanup on cancellation, and captured/reused counters in the archive manifest.
  Release browser transport between archive phases without disabling later recovery.
- Pass gallery-dl output to standard project media jobs as hashed temporary
  files in 64 KiB chunks instead of reading a complete asset into memory.
  Preserve the byte API and older plugin callables, clean extractor scratch,
  and propagate job spool failures without starting another backend.
- Let the project media loop own 429/500/502/503/504 status retries, avoiding
  multiplication by shared HTTP adapter retries. Keep transport connection/read
  retry behavior and thread isolation, honor Retry-After dates for media errors,
  report the last HTTP status, and extract browser cookies only after auth errors.
- Reuse a job-owned browser transport on one dedicated thread for project
  fallback and website fetches. Serialize browser body transfer to files,
  rotate pages after eight responses or 32 MiB, and isolate contexts when the
  origin, HTTP cookie/session/agent, or proxy changes. Stream temporary browser
  files through website responses and remove them on close. Cancel admission
  promptly, discard late results, and join the owner before cleaning its files.
- Stream embedded JSON and base64 directly to atomic UTF-8 output for standard
  embed/both jobs. Spool media in all project modes, reuse committed media in
  both mode, retain the string-returning API, and clean temporary files on
  cancellation or disk failure. Validate JSON and register Manager projects
  without loading complete base64 bodies. Preserve existing data URIs and keep
  image credit text out of generated base64 values.
- Share HTTP admission across independent sessions/executors: at most 20 active
  leases globally and 12 per hostname, including streamed bodies, cookie and
  cloudscraper sessions, and HTTP/2 deep scan. Prioritize waiting downloads over
  history checks, cancel queued admission promptly, and release slots on body
  completion, close, transport failure, or abandoned-response cleanup. Close
  retryable error bodies before asset backoff and Discord URL refresh.
- Read library/history data and prepare local Manager viewers off Tk. Page
  large lists with at most 12 cards, debounce library search, preserve selection
  across pages/filters, and queue bulk selections in bounded commits. Coalesce
  history progress, cancel queued probes on panel close, discard stale results,
  keep failure messages visible, and include unreachable entries in Errors.
- Virtualize the editable queue with a bounded row pool. Keep filenames,
  modes, drag/reorder, remove, retry highlights, and offscreen progress tied
  to item IDs, and prepare imports in bounded model batches. Pin an active
  editor/drag target during row reuse, share fonts, scale row geometry, and
  stop pending render timers on close. Snapshot job order so queue edits
  during a download cannot move a status update onto a different item.
- Move cache statistics, clearing, and limit persistence/eviction off Tk's
  owner thread in both Settings and Cache Center. Share one maintenance task,
  disable duplicate actions, detach destroyed views, and wait asynchronously
  for an active disk transaction when closing the app. Report a failed limit
  commit before eviction instead of showing a successful save.
- Stream project image/audio bodies to run-owned files for folder/ZIP output.
  Compute hashes during transfer, reuse them for image deduplication, read/write
  persistent cache files in chunks, and commit the first output by rename.
  Preserve buffered embed/both behavior and existing authored-path rules.
  Validate decoded body lengths and clean partial files after cancellation,
  interrupted transfers, or failed disk writes; join producers before cleanup.
- Start Auto queue downloads after resolving the current item, with just one
  following item prepared in the background. Preserve row identities, resume,
  cancellation, and CYOA.CAFE custom-viewer handling. Remove speculative ICC
  filename probes from mode selection and reuse small validated CYOAP JSON
  pairs during archiving without retaining failed or partial probes.
- Measure real Tk scheduling and log-presentation latency under offline bursts.
  Batch colored log inserts within a short time budget, drain progress counters
  promptly, and coalesce widget redraws while preserving lifecycle updates and
  the final pending frame. Keep idle polling and queue memory bounded.
- Parse queue lists off-thread, build rows in short GUI turns, and share queue
  fonts. Prevent partial imports from starting/exporting, cancel pending rows
  on Clear/close, and restore controls after parser failures or cancellation.
- Yield GUI progress work within a short time budget under heavy callback load.
  Advance stable opening gates without a full fixed pause, retain settling for
  delayed/final content, and skip repeat settling when no scrolling occurred.
  Avoid the CYOA.CAFE shell probe on unrelated hosts during project discovery.
- Exercise real CSV queues with isolated workers, resumable checkpoints, duplicate
  URL removal, offline-browser reports, and a local catalogue that serves each
  viewer at its own HTTP root.
- Archive tiled image-overlay pages, conditional language data scripts, project
  custom CSS dependencies, HJSON application data, and public Perchance HTML
  application manifests. Ignore Vite virtual module keys during file discovery.
- Keep localized application-bundle media URLs valid in both DOM and module
  contexts when the offline viewer serves the archive at its own HTTP root.
- Follow explicit original-image links on MediaWiki File pages before browser
  fallback. Avoid duplicate request throttling and VPN discovery for CLI logs
  when the VPN guard is disabled.
- Recognize image URLs fused to credit text and filenames containing apostrophes.
  Successful plain image fields become usable local paths while source-project
  backups retain the original credits.
- Keep source-tooltip attribution links out of image/audio download queues,
  while retaining explicit inline badge images. This avoids hundreds of wiki,
  social-post, and gallery-page browser fallbacks on large Plus 2 projects.
- Handle staged opening buttons and changed labels, share solved HTTP-session
  cookies with Chromium, tolerate cookie decryption failures, and supply missing
  collection defaults when older Plus 2 projects use a newer offline viewer.
- Keep original and redirected source URLs while rescanning saved CDN assets.
  Resolve CSS imports and image/font paths against their stylesheet origin,
  preserving protocol-relative URLs and repeated authored directory names.
- Reuse one folder traversal per deep-scan round for both candidate discovery
  and the disk index. Skip modernization backups, protect recovery files from
  active references, and check cancellation between scanned files.
- Supply existing successful asset URLs and source mappings to deep scan so
  relocated files keep their dependency context without repeated downloads.
- Tokenize responsive image candidates once across scanning, localization, and
  integrity checks. Preserve data URLs, commas in image queries, candidate
  order and descriptors, including separators without following spaces.
- Eliminate repeated copies of the remaining `srcset` input and verify all
  responsive attributes, including `data-srcset`, without false missing-file
  reports for inline image payloads.
- Keep deep-scan filenames literal through saving and cache registration.
  Reserve registered output paths to prevent later asset overwrites and
  reject invalid cache paths without normalizing them into unrelated files.
- Archive same-origin iframe documents and their assets without overwriting the
  entry page. Reuse active documents for cycles and bound nested HTML to 16
  levels; retain cross-origin and `srcdoc` frame markup.
- Preserve SVG fragments and encode literal asset filenames in HTML, CSS and
  JavaScript links. Handle quoted CSS filenames with spaces or parentheses,
  SVG `href`/`xlink:href`, and redirected CSS/JavaScript dependency bases.
- Skip JavaScript path inference in CSS, including inline styles. Check SVG
  and object dependencies during integrity validation, and release responses
  and waiting workers when asset path allocation fails.
- Reuse the archived entry source during Smart/Browser crawling and skip
  repeated audio-player scans of unchanged scripts. Resolve page assets and
  navigation against the final HTTP redirect URL.
- Preserve literal manifest filenames, original route link bases, and queued
  routes across resume. Retry failed or deleted pages without reinterpreting
  existing offline links. Reject non-HTML responses as navigable routes.
- Commit mirrored HTML and patched audio scripts atomically, and observe
  cancellation while waiting for another worker's asset download.
- Add an optional portable folder build (`-Layout onedir`) to avoid one-file
  runtime extraction at each launch, with the same modules and integrations.
- Add an offline packaged-EXE check covering diagnostics, all nine output modes,
  ZIP checksums, embedded images, and recovery from transient HTTP 503 responses.
- Bound outstanding asset futures to twice the configured worker count across
  project images, deep scans, JavaScript preload lists, and CYOAP downloads.
  Poll cancellation while workers are blocked and cancel queued work on exit.
- Reuse directory-enumeration metadata during cache limit checks while keeping
  the same size limit, LRU eviction order, and symlink/junction exclusions.
- Defer GUI compatibility composition for CLI information commands. Preserve
  imported facade symbols and initialize the complete patch stack for GUI use.
- Make HTTP retry/backoff and `Retry-After` waits cancellable. Read one consistent
  network settings snapshot during GUI worker setup.
- Honor Unicode BOMs in local TXT/CSV queues and contain damaged Excel reader
  failures. Reject ambiguous TXT exports without overwriting existing files.
- Report excessive JSON nesting and oversized numeric settings as validation
  failures. Check decoded project asset references containing Unicode, spaces,
  escaped separators, and query strings.
- Preserve literal itch.io HTML5 ZIP filenames and decode CYOAP asset URLs once.
  Keep escaped URL delimiters in asset filenames and skip malformed scan values.
- Stop cancelled HTTP redirect chains and avoid starting cancelled file streams.

## v1.1.4 — October 14, 2026

- Preserve an explicitly selected Classic strategy when saving settings.
- Honor environment proxy scheme overrides and `NO_PROXY` in HTTP, DoH,
  FlareSolverr, and browser transports. Rebuild reusable browser sessions when
  their proxy profile changes and verify TLS in all Playwright paths.
- Keep Selenium diagnostics offline and handle unavailable driver helpers.
- Contain failed GUI worker setup, retain failed status, and finalize the run.
- Reject truncated remote batch bodies and handle unreadable local TXT lists.
- Decode Unicode BOMs without relying on optional charset detectors.
- Reject Windows path aliases, ZIP links, duplicate paths, and file/directory
  conflicts before extraction. Skip cache junctions during cleanup.
- Preserve literal filenames during local copying, ZIP creation, and manifest
  verification; encode local route links before adding fragment anchors.
- Keep crawling inside the decoded story scope and recognize default ports.
- Recover later project candidates after a damaged ZIP member, preserve runtime
  assets after browser cleanup errors, and close abandoned HTTP responses.
- Observe cancellation before and after browser navigation and body reads.
- Consolidate English documentation and remove outdated and duplicate guides.
- Add 83 regression/control cases. Local validation: 1,034 tests and all 37
  self-tests passed, with four Windows symlink tests skipped. Live GUI/browser
  checks and all five CLI output variants passed.

## v1.1.3 — cross-platform previews

- Skip invalid manifest paths before resolving previews, fixing Linux failures
  while allowing later valid entries to resolve the requested route.
- Refresh Windows packages and release checksums.

## v1.1.2 — download reliability

- Contain malformed settings, resume state, history, and recovery manifests.
- Improve remote batch imports, Unicode handling, and literal CSV/Excel values.
- Preserve unrelated partial files and existing outputs during atomic writes.
- Fix ZIP self-inclusion, compressed-content checks, and cancellation before
  committing output files.
- Improve progress totals, cache concurrency, response cleanup, and GUI results.
- Harden DNS parsing, IPv6, CNAME handling, proxy validation, and VPN discovery.
- Improve Discord, AI, gallery-dl, font, and audio error handling.
- Recover missing website assets and interrupted route archives independently.
- Improve viewer registry transactions, project extraction, responsive image
  discovery, and query-aware previews.
- Consolidate the main regression suite in `tests/test_program.py`.

## v1.1.1 — offline reliability and itch.io HTML5 support

- Resolve origin-root assets and retry missing entry scripts in website packages.
- Protect local font paths and contain interrupted HTML responses.
- Refresh CYOA Manager previews when their viewer archive changes.
- Detect standard Windows CYOA Manager installations.
- Report empty itch-dl results as failures and clarify API key requirements.
- Prepare HTML5 ZIPs as cached offline folders while retaining original archives.

## v1.1.0 — offline archives and local previews

- Improve catalog resolution, concurrent asset caching, JavaScript routes, and
  CYOAP Vue discovery.
- Add CYOA Manager JSON/ZIP compatibility, library browsing, and local previews.
- Expand local preview helpers with choice search, point editing, and reset.
- Improve itch-dl backend selection, cancellation, parallelism, and reporting.
- Update AI Assist presets and make release-check failures visible.

## v1.0.9 — offline viewer modernization

- Add opt-in JSON viewer injection and full ICC website modernization.
- Select compatible ICC Original, Plus Legacy, Plus 2, Remix, and Lt. Ouroumov
  runtimes; require local/offline bundles for ICC Plus 2.
- Register viewer ZIPs, RARs, and folders, and preserve publisher assets and
  original overwritten files.
- Make modernization repeat-safe and validate templates before overlaying files.
- Preserve failed asset references instead of substituting placeholders.
- Reduce idle GUI work and improve Linux CI package installation.

## v1.0.8 — website reliability and network profiles

- Improve CYOA.CAFE metadata resolution and concurrent website asset caching.
- Fix manual proxy bypass and isolate FlareSolverr sessions by effective route.
- Add `--version` and Windows executable version metadata.
- Add synchronized network profiles, proxy scheme overrides, DNS transports,
  IPv6 controls, and a fail-closed VPN interface guard.
- Replace public favicon tests with offline configuration validation.
- Fix Windows build path checks and Python selection in Linux CI.

## v1.0.7 — release consistency

- Synchronize runtime metadata, Windows resources, documentation, and tests.
- Improve first-run guidance and Windows build checks.
- Use the same Windows build script locally and in GitHub Actions.

## v1.0.6 — runtime diagnostics and packaging

- Expand diagnostics for media runtimes, browsers, RAR helpers, and frozen apps.
- Improve YouTube extraction errors and Windows runtime discovery.
- Add reproducible Windows packaging and GitHub build automation.
- Improve CYOA.CAFE resolution and local preview handling.

## v1.0.5 — GUI queue editing and export

- Edit a queued job's output mode without removing its URL.
- Export queues as CSV or TXT with filenames and modes intact.

## v1.0.2 — integrity verification

- Add `--verify` and opt-in `--write-manifest` checksums.
- Unify GUI/CLI batch-mode dispatch and normalize mode aliases.
- Fix image-cache locking, callbacks after window destruction, RAR cleanup,
  malformed charset handling, and accidental queue clearing.
- Expand offline self-tests and correct the in-app guides.

## v1.0.1 — stabilization

- Improve dependency diagnostics and optional FFmpeg handling.
- Persist System, Dark, and Light themes and improve the dark-mode divider.
- Retain bundled logo assets and handle missing optional images.
- Improve English documentation, issue templates, and repository organization.

## v1.0 — initial release

- GUI and CLI downloads, batch queues, progress, logs, and local previews.
- Parallel asset downloads, ICC project discovery, CYOAP Vue support, and
  website folder/ZIP output.
- Settings import/export, dependency diagnostics, and offline self-tests.
- URL and path validation, archive limits, atomic writes, and log redaction.
