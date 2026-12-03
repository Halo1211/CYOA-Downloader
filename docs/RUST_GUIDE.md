# CYOA Downloader — Rust application

The Rust CLI and desktop app are the primary CYOA Downloader implementation. The Python reference remains available under `old/`. Build and run Rust commands from the repository root.

Files:
- `cyoa-downloader.exe`: the command-line tool.
- `cyoa-desktop.exe`: the desktop window.
- `LICENSES/` and `THIRD_PARTY_NOTICES.md`: licences of the bundled libraries.

Both programs read and write the same settings file as the Python app: `%USERPROFILE%\.cyoa_downloader\settings.json`. They share the image cache too.

## Supported

- **Project parsing:** accepts supported JSON5 syntax in addition to JSON, including comments, unquoted keys and trailing commas.
- **Output modes:** embedded JSON, ZIP with external assets, or both. Fixture tests check the Python output format. See [Feature parity](FEATURE_PARITY.md) for intentional differences, including output names and `failed_images.txt` headers.
- **Reports:**
  - `<name>_metadata.json`
  - `failed_images.txt`: Retry Images uses `# Project Base` to resolve relative image paths and re-embed recovered images.
  - `failed_assets.txt`, or the existing `backup_report.txt` gets the failures appended. The final archive count includes unique asset failures left after recovery.
  - `cyoa_downloader.log`: rotated at 5 MB; tokens and passwords are masked.
- **Batch lists:** `.txt` files with lines of the form `url | filename | mode`, CSV, XLSX, and XLS. Local lists with unfamiliar extensions or no extension also work. Failed URLs go to `failed_urls.txt`.
- **Network:**
  - Proxy: from the environment, manual, or off; per-scheme proxies and bypass hosts.
  - Custom DNS: UDP, TCP, DNS-over-TLS, DNS-over-HTTPS, BebasDNS.
  - VPN guard: refuses to download unless a VPN interface is up.
  - Network flags given on the command line are saved to `settings.json`, as in the Python app.
- **CYOA Manager:** with `--cyoa-manager` or the desktop checkbox, finished downloads are added to the CYOA Manager library. ZIP downloads are extracted beside the archive first.

- **Website modes:** ICC ZIP/folder, Pure Website, CYOAP Vue, with Classic, Smart, Browser (Chrome/Edge/Brave over CDP) and Auto archive strategies; deep scan, route crawl, runtime capture, automatic recovery of failed assets, Retry Assets. ICC ZIP/folder detects CYOAP Vue sites automatically. Pure Website and ICC folders fetch dependencies still referenced by the saved pages before writing the final report.
- **Offline viewers:** packaging with registered viewers (ICC Plus, ICC Remix, Viewer 1.8, Lt. Ouroumov and others), the cheat panel, `--modernize-library`, the local preview server (`--serve`). Modernization uses the registered viewers when `--viewer-collection` is omitted. Auto can select the closest available version in the detected family.
- **Fallbacks:** yt-dlp YouTube audio, gallery-dl, Cloudflare Auto and FlareSolverr, browser transport, Discord attachment refresh, and opt-in Wayback recovery (`--wayback` or the saved setting). Failed DuckDuckGo and Google image-search proxy links can be retried at the original image URL.
- **Font analysis:** Use `--analyse-fonts` without `--fonts` to inspect fonts without publishing an archive.
- **Integrations:** itch.io (itch-dl, HTML5 offline preparation), AI Assist (Anthropic, OpenAI, Gemini, Ollama, OpenAI-compatible custom endpoints), external plugins (`docs/PLUGINS.md`).
- **Security:** the browser runs behind a local relay that blocks internal addresses and keeps proxy passwords out of the browser; on Windows the system TLS stack is used.

- **Browser cookies:** cookies from installed Chrome/Edge/Brave/Chromium/Firefox profiles for authenticated assets and YouTube audio (read through `yt-dlp --cookies-from-browser`; set `CYOA_DISABLE_BROWSER_COOKIES=1` to turn it off). A browser that is open can lock its cookie database, and newer Chrome/Edge app-bound encryption can refuse the export; close the browser or supply an exported cookies.txt.
- **Retry Assets** also continues interrupted or failed route archives.
- **Verify:** `--verify FOLDER` checks a saved output folder. Add `--write-manifest` to write checksums. Interrupted website folders and log-only folders fail verification.
- **Serve:** `--serve` previews the folder produced by a single download. It uses the saved port unless `--serve-port` is supplied, and keeps saved game progress unless `serve_clear_on_start` is enabled. Batch downloads skip Serve with a warning.
- **Bundled viewers:** viewer archives next to the program (including `ICCPlus-main.zip`) are registered at startup.

## Differences from the Python app

`docs/FEATURE_PARITY.md` lists every known difference. Notable ones: the cloudscraper JavaScript-challenge solver is not included (both apps use FlareSolverr for current Cloudflare challenges); resumed route archives use the route crawler without a new browser runtime capture.

## Command line

```
cyoa-downloader <url> [filename] [-o DIR] [-z | -b] [-t N] [-w SECONDS]
cyoa-downloader -L list.txt -o DIR
cyoa-downloader <url> --cyoa-manager
cyoa-downloader <url> --proxy http://127.0.0.1:7890
cyoa-downloader <url> --dns tls://one.one.one.one --dns-protocol dot
cyoa-downloader <url> --vpn-policy require
```

`cyoa-downloader --help` lists every option.

**Exit codes:**
- 0: success.
- 1: a download failed or the requested preview server could not start.
- 2: invalid arguments or network configuration.
- 130: cancelled with Ctrl-C.

## Known limitations

See [Known issues](KNOWN_ISSUES.md) for remaining limitations. The desktop saves its output folder, mode, and worker count in `settings.json` alongside shared CLI and GUI settings.
