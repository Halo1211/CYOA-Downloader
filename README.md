<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.png">
    <img alt="CYOA Downloader logo" src="assets/logo-light.png" width="170">
  </picture>
</p>

<h1 align="center">CYOA Downloader</h1>

<p align="center">
  Back up interactive CYOA projects and websites for offline use.
  Includes a desktop GUI, CLI, batch queues, media recovery, and local previews.
</p>

<p align="center">
  <a href="https://github.com/Halo1211/CYOA-Downloader/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Halo1211/CYOA-Downloader/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/Halo1211/CYOA-Downloader/releases/latest"><img alt="Version" src="https://img.shields.io/badge/version-v1.1.14-20c997.svg"></a>
  <img alt="Rust 1.100+" src="https://img.shields.io/badge/Rust-1.100%2B-3aa6d0.svg">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/License-MIT-green.svg"></a>
</p>

> Download only content you are permitted to access and retain. This independent
> community tool is not affiliated with CYOA.CAFE or the websites it downloads.

<p align="center">
  <img src="assets/gui-screenshot.png" alt="CYOA Downloader main window" width="900">
</p>

## Download

Download the standalone Rust desktop app from [GitHub Releases](https://github.com/Halo1211/CYOA-Downloader/releases). A companion third-party license archive is provided with each Rust release. The Rust CLI remains available from source.

## Features

- Save ICC/CYOA projects as embedded JSON, a ZIP with local assets, or both.
- Archive viewer websites and custom JavaScript sites as folders or ZIPs.
- Follow story routes, capture runtime assets, and recover images, fonts, and audio.
- Import and export batch queues; retry failed downloads and verify output files.
- Modernize compatible offline viewers while preserving original files.
- Configure proxies, DNS, Cloudflare recovery, and an optional VPN interface guard.
- Browse CYOA Manager libraries and serve downloaded projects locally.
- Check previously downloaded CYOAs for changes in the desktop Batch Check Center. Both the CLI and desktop save completed downloads in the shared history.
- Use the English or Indonesian desktop interface, including Settings and reports.

## Quick start

### Windows executable

1. Download the standalone desktop executable and companion third-party license archive from
   [GitHub Releases](https://github.com/Halo1211/CYOA-Downloader/releases).
2. Run the downloaded executable.
3. Open **Diagnostics** and check the requirements for your chosen features.
4. Paste a project URL, choose an output mode, and select **Download All**.

The executable is unsigned; Windows SmartScreen may require confirmation.
FFmpeg, JavaScript runtimes, browser installations, and RAR helpers are external
dependencies. Missing optional helpers affect only the related features.

### Run the Rust application from source

Requires Rust 1.100 or newer. From the repository root:

```powershell
cargo run --release -p cyoa-desktop
```

Run the command-line tool with `cargo run --release -p cyoa-cli -- --help`.
To build both applications, run `cargo build --release -p cyoa-cli -p cyoa-desktop`.

### Python reference application

The original Python implementation and its tests remain runnable under `old/`.
Requires Python 3.10 or newer. On Windows:

```powershell
py -3 -m venv .venv
.\.venv\Scripts\Activate.ps1
python -m pip install --upgrade pip
python -m pip install -r old/requirements.txt
python old/cyoa_downloader.py --help
python old/cyoa_downloader.py
```

Optional Python integrations are listed in `old/requirements-optional.txt`.

## Choose an output

| Output | Use |
| --- | --- |
| Embedded JSON | A project with supported assets embedded as data URIs |
| ZIP / Both | A project with separate local assets, optionally also embedded JSON |
| ICC Folder / ICC ZIP | An ICC viewer website and its project assets |
| Pure Website Folder / ZIP | A custom website without requiring ICC project data |
| CYOAP Vue Folder / ZIP | A dedicated backup workflow for CYOAP Vue projects |

ICC Folder and ICC ZIP automatically detect CYOAP Vue sites. For an unfamiliar
JavaScript site, choose **Pure Website Folder**, open
**Settings → JavaScript Archive Policy**, and select **Auto**. Set the page and
depth caps, add the URL, and download. Use **Serve** to open the result through
local HTTP; modules, fetch, and service workers may fail under `file://`.

ICC, CYOAP Vue, and Pure Website downloads with the same output name use separate folders
while both are active. After a crash, run the same URL, mode, and output name
again to restart in its interrupted folder. The output directory keeps a
`.cyoa-site-locks` subdirectory for coordination between running instances.

| Archive strategy | Behavior |
| --- | --- |
| Classic | Saves the entry page and statically discoverable assets |
| Smart | Adds a bounded same-origin story-route crawl |
| Browser | Adds JavaScript rendering, lazy-load capture, and optional safe interaction |
| Auto | Profiles the site and selects a suitable workflow |

Limits are safety caps, not download targets. Safe interaction permits a narrow
allowlist of controls and blocks forms, mutation requests, and risky actions.
Sites that require a private backend may not work completely offline.

## Rust CLI examples

```powershell
# Embedded project
cargo run --release -p cyoa-cli -- "https://example.com/story/" -o "output"

# Test the TRAWL API
cargo run --release -p cyoa-cli -- --cloudflare trawl --solver-test

# Download with TRAWL available for Cloudflare challenges
cargo run --release -p cyoa-cli -- "https://example.com/story/" --cloudflare trawl -o "output"

# Project ZIP and embedded JSON
cargo run --release -p cyoa-cli -- "https://example.com/story/" --both -o "output"

# Custom website folder
cargo run --release -p cyoa-cli -- "https://example.com/story/" `
  --pure-website-folder --archive-strategy auto `
  --archive-max-pages 800 --archive-max-depth 30 -o "output"

# Batch queue
cargo run --release -p cyoa-cli -- --list "examples/batch_urls.csv" -o "output"

# Check a completed output folder and write checksums
cargo run --release -p cyoa-cli -- --verify "output/story_site" --write-manifest
```

Run `cargo run --release -p cyoa-cli -- --help` for all options. Queue mode editing,
CSV/TXT export, and import formats are covered in the
[GUI queue guide](docs/GUI_QUEUE_GUIDE.md). For a remote `--list`, the CLI reports
HTTP errors and uses the final `.csv` or `.txt` URL after redirects to select the
parser. Press Ctrl+C to cancel the fetch.

For desktop use, start your [TRAWL instance](https://github.com/germondai/trawl#quick-start).
Open **Settings → Integrations → Cloudflare**, select **TRAWL**, and select
**Test** to save the settings and check the connection. TRAWL defaults to
`http://localhost:8191/v1` in both the desktop app and CLI. For a remote instance,
set **Solver API URL** or pass `--solver-url`. Downloads contact TRAWL when the
origin presents a Cloudflare challenge.

ZIP packaging skips linked files and directory junctions. Checksum manifest
generation reports linked or unreadable entries before publishing a manifest.

The desktop waits for active downloads before retrying assets, images, or audio.
Image retry leaves project files alone if they change while an image is fetched.
Batch update checks report when no shared metadata is available for comparison.
Website recovery skips archives being written by another instance. Cancelling
recovery keeps the original failure report for the interrupted archive.

Pre-flight checks validate project data before reporting a candidate as found.
CYOA Manager previews of the same project share a build lock and reuse completed
viewers whose entry page is in a subfolder.

The itch.io workflow prepares only ZIPs for the requested game or files it
downloaded during that run. Concurrent imports of the same ZIP into CYOA
Manager share an import lock. Failed image and audio reports retain existing
entries when multiple instances append to them.

Use `--serve` with a single folder
download to preview it over local HTTP. The CLI keeps saved game progress
unless **Start with cleared browser storage** is enabled in the Serve preview settings.
Default output names drop a trailing `index.html`, `index.htm`, or `index.php`
and strip `.html` or `.htm` from other page names.

## Offline viewer modernization

Automatic viewer injection and modernization are **off by default**. Enable
them independently under **Settings → Viewers**. **Auto** checks source HTML,
then the project schema, to select ICC Original, ICC Plus Legacy, ICC Plus 2,
ICC Remix, or a compatible Lt. Ouroumov viewer.

Register a viewer ZIP, RAR, or unpacked folder. ICC Plus 2 requires a matching
local, offline, or standalone runtime. To modernize an existing library:

```powershell
cargo run --release -p cyoa-cli -- `
  --modernize-library "E:\CYOA" `
  --viewer-collection "E:\CYOA Viewer Collection" `
  --modernize-output "E:\CYOA\_edited"
```

Omit `--viewer-collection` to use the registered offline viewers. When multiple registered versions in the detected family can be compared,
Auto prefers the closest version. The destination must be absent or empty.
The original library is preserved;
`conversion_report.json` records results. Replaced runtime files are backed up
under `__original_site__`, and publisher-specific assets are retained. CLI
modernization uses the configured proxy, DNS, and VPN guard for network fetches.
See the [JavaScript archive guide](docs/JAVASCRIPT_ARCHIVE_GUIDE.md) for
compatibility, runtime limits, output structure, and troubleshooting.

## Network and credentials

Open **Settings → Network** for manual or environment proxies, per-scheme
overrides, bypass hosts, UDP/TCP/DoH/DoT DNS, and the VPN guard. **Validate
offline** checks configuration and local interfaces without probing a website.
The guard checks an existing VPN interface; it does not create a VPN tunnel.
See the [network guide](docs/NETWORK_GUIDE.md) for configuration examples.

Expired Discord attachment URLs can be refreshed with a bot token supplied
through **Settings → Integrations**, `DISCORD_BOT_TOKEN`, or `--discord-token`.
Read the [Discord attachment recovery guide](docs/DISCORD_ATTACHMENTS_GUIDE.md).

Expired DeviantArt image links are refreshed automatically, and blocked
Gelbooru servers or DNS-blocked hosts are retried through a working mirror or
public DNS. Files a site has deleted (HTTP 404/410) can be fetched from the
Internet Archive when **Wayback fallback** is enabled in **Settings → Download**
or `--wayback` is passed. It is off by default.

Active settings live in `~/.cyoa_downloader/settings.json`. Portable export
removes secret fields, but active settings may contain credentials. Never
commit settings, tokens, API keys, cookies, or downloaded content.
Under **Settings → Maintenance → Image cache**, a busy message appears if you
request another cache operation while one is running.

## Optional integrations

- **CYOA Manager:** browse local libraries, queue source URLs, or select
  **Serve Local** for a saved project. JSON-only entries receive a local viewer.
- **Serve Tools:** preview helpers, including the optional cheat panel, operate
  in the local browser session. Attribution is listed in [Credits](CREDITS.md).
- **itch.io:** enable the GUI downloader or use `--itch-only` with an installed
  `itch-dl` backend and an `ITCH_API_KEY`. HTML5 ZIPs receive cached offline
  folders. The downloader validates the source ZIP before reusing a cached
  folder and retains the original archive.
- **Media recovery:** YouTube extraction may require current `yt-dlp`,
  `yt-dlp-ejs`, Deno or another supported JavaScript runtime, and FFmpeg.

## Troubleshooting

```powershell
cargo run --release -p cyoa-cli -- --version
cargo run --release -p cyoa-cli -- --dependency-check
cargo run --release -p cyoa-cli -- --self-test
```

For incomplete downloads, inspect `backup_report.txt`, `failed_assets.txt`,
`failed_images.txt`, or `skipped_youtube_audio.txt`, then use **Verify**,
**Retry Assets**, **Retry Images**, or **Retry Audio**. Retry Images uses the
`# Project Base` line in `failed_images.txt` to resolve relative paths. Keep
that line with the report. Partial archives report the assets still missing
after recovery. Missing assets retain their original references.

Deleted entry pages report HTTP 404 or 410. An HTTP 429 means the server
limited the request. Verify treats a missing `favicon.ico`, analytics scripts,
and dependencies recorded as gone at the source as notes. Verify fails an
unfinished website folder. Download the same URL again to restart it in place.

Include your version, output mode, reproduction steps, and sanitized logs in
[a bug report](https://github.com/Halo1211/CYOA-Downloader/issues/new/choose).
Report security issues through the process in [SECURITY.md](SECURITY.md).

## Rust application

The Rust CLI and desktop application are the primary implementation. The
workspace manifest is at the repository root; crates live in `crates/`.
The Rust application shares settings and fixture-tested output formats with the
Python reference. [Feature parity](docs/FEATURE_PARITY.md) records intentional
differences.

```powershell
cargo build --release -p cyoa-cli -p cyoa-desktop
.\target\release\cyoa-downloader.exe --help
.\target\release\cyoa-desktop.exe
```

See the [Rust application guide](docs/RUST_GUIDE.md) and
[test results](docs/TEST_RESULTS.md).

## Development and Windows builds

```powershell
python -m pip install -r old/requirements-dev.txt
python -m compileall -q old/cyoa_downloader_app old/cyoa_downloader.py
python -m pytest -q old/tests
python -m ruff check old
python old/tools/benchmark_runtime.py
python old/tools/benchmark_media_streaming.py
```

Performance work covers Auto preparation, file-backed media and embedded
JSON, paged library/history panels, virtual queue rows, shared HTTP admission,
browser ownership, runtime response reuse, and background history metadata.
See [performance measurements](docs/PERFORMANCE.md) for reproducible fixtures,
request counts, memory results, and limitations. The
[optimization roadmap](docs/OPTIMIZATION_ROADMAP.md) tracks the remaining work.

Benchmarks use temporary data. Run them separately from builds and heavy tests.
Browser fixtures require Playwright Chromium; GUI fixtures require a desktop.

The Rust workspace has 510 passing tests. The four parity scripts are listed
in the [contribution guide](CONTRIBUTING.md). For optional Python reference
checks, set
`CYOA_GUI_SMOKE=1` and `CYOA_RUNTIME_SMOKE=1` with a graphical desktop and
installed Playwright Chromium. Run a focused group with `pytest -k`, such as
`python -m pytest -q old/tests -k discord_attachments`.

The Python reference can still be packaged from `old/` when needed; current
Windows releases provide the standalone Rust desktop executable.

Read [CONTRIBUTING.md](CONTRIBUTING.md) before submitting changes and
[CHANGELOG.md](CHANGELOG.md) for release history. CYOA Downloader is available
under the [MIT License](LICENSE).
