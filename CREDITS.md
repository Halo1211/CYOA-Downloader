# Credits

CYOA Downloader is distributed under the [MIT License](LICENSE).

## Bundled localhost helper credit

The project includes a bundled localhost/offline helper inspired by IntCyoaEnhancer.

- Name: IntCyoaEnhancer
- Author: agreg
- License: MIT
- Source: [IntCyoaEnhancer on GreasyFork](https://greasyfork.org/en/scripts/438947-intcyoaenhancer)

The bundled helper is provided only for localhost/offline preview, debugging, accessibility checks, and quality-of-life testing. This repository does not claim ownership of the original IntCyoaEnhancer project.

## Optional external tools and libraries

The Rust app can use installed Chromium browsers (Chrome, Edge, or Brave),
FlareSolverr, yt-dlp and FFmpeg, gallery-dl, itch-dl, and system `tar` for RAR
viewers. It also integrates with CYOA Manager for local library registration.
See [Third-party notices](docs/THIRD_PARTY_NOTICES.md) for bundled Rust libraries
and fonts.

The Python reference under `old/` uses these optional tools and libraries:

- requests / urllib3 for HTTP downloads and retry handling.
- BeautifulSoup / bs4 for HTML parsing.
- customtkinter and Pillow for GUI and image/logo rendering.
- pandas, openpyxl, and xlrd for batch spreadsheet import.
- json5 for relaxed JSON parsing.
- tldextract for domain parsing.
- httpx for optional HTTP/2 requests.
- cloudscraper and FlareSolverr for optional Cloudflare recovery.
- yt-dlp for optional YouTube/SoundCloud media recovery.
- gallery-dl for optional gallery/post fallback.
- selenium / playwright for optional browser-based fallback detection.
- keyring for optional safer AI API key storage.

Each third-party project remains under its own license.

## Responsible-use note

CYOA Downloader is intended for content you are permitted to archive. Local Serve helpers and recovery tooling should be used responsibly and only where allowed.
