# JavaScript Website Archive Guide

This guide explains archive strategies, crawl limits, output structure, and
operational safeguards for CYOA websites that expose content after JavaScript
runs.

## Choose a strategy

| Strategy | Behavior | Recommended use |
| --- | --- | --- |
| Classic | Downloads the entry page and statically discoverable assets | Standard ICC projects and maximum historical compatibility |
| Smart | Classic plus a bounded same-origin story-route crawl | Choices navigate to distinct URLs or pages |
| Browser | Smart plus runtime response and lazy-load capture | SPAs, Next.js, runtime arrays, and JavaScript-only assets |
| Auto | Profiles the target and selects a structured adapter or strategy | Default choice for an unfamiliar URL |

Classic remains available as the historical baseline. Auto, Smart, and Browser
are bounded additions rather than unrestricted crawlers.

### How Auto selects an archive path

1. CYOA.CAFE records with `cyoa_pages` become offline galleries; records with
   `iframe_url` resolve the creator's viewer before profiling.
2. Valid project JSON selects the Classic project-first workflow and avoids
   redundant browser scans.
3. In-scope story links select Smart, or Browser when runtime evidence is strong.
4. JavaScript applications without project data select Browser. Ordinary
   static pages select Classic.

ICC Folder and ICC ZIP also probe the CYOAP Vue `dist/` structure. A matching
site uses the CYOAP workflow and fetches assets in parallel using the
configured worker count, capped at 16.

The manifest records the requested and effective policy, the Auto profile,
route state, scrolls, interactions, blocked requests, and stopping reasons.
CYOA.CAFE galleries also include page images and `cyoa_cafe_metadata.json`.

## GUI setup

1. Choose **Pure Website Folder** for a custom site without normal ICC project
   data.
2. Open **Settings → JavaScript Archive Policy**.
3. Choose **Auto**, or an explicit strategy for diagnosis.
4. Set **Maximum pages** (`1..5000`) and **Maximum depth** (`0..100`).
5. Select **Safe** or **Off** interaction and configure runtime limits.
6. Save the policy and start the queue normally.

Every number is a safety cap, not a work target. Crawling and runtime capture
stop early when they no longer discover useful routes, assets, or responses.

## Offline viewer automation

For repeatable CSV runs with checkpoints and real offline-browser checks, see
the [live queue guide](LIVE_QUEUE_GUIDE.md).

Viewer injection and website modernization are opt-in. Both switches default
to **Off**, so upgrading the application does not silently change historical
download output.

Open **Settings → Viewers** and configure the two workflows independently:

| Option | Effect |
| --- | --- |
| JSON-only downloads | Creates a separate playable viewer folder beside the downloaded JSON and local assets |
| Full ICC website downloads | Patches an existing compatible viewer or installs the matching local runtime for direct `file://` use |
| Auto (recommended) | Uses source-HTML runtime markers first, then checks the project schema and version |
| Specific viewer | Forces one registered archive; intended for testing when Auto makes the wrong choice |

Auto selection uses these compatibility rules:

- ICC Plus 2 HTML markers or `project.json` version `2.x` → ICC Plus 2 Local Viewer.
- Advanced unversioned ICC schema → ICC Plus Legacy/New Viewer.
- Classic unversioned ICC schema → ICC Original Viewer.
- ICC Remix marker/template → ICC Remix Local Viewer.
- Lt. Ouroumov bundle marker → exact Lt. Ouroumov viewer when available, otherwise the compatible Legacy fallback.
- Non-ICC JSON and custom/landing HTML are not forced into an ICC viewer.

Before enabling Auto, register the viewer families needed by your projects:
ICC Original, ICC Plus Legacy, ICC Plus 2 Local, ICC Remix, and
Lt. Ouroumov-compatible viewers. Replacement keeps publisher title,
favicon, inline fonts/styles, loading CSS, and unrelated custom scripts. Files
that must be overwritten are retained under `__original_site__`.

Use **Archive…** for a `.zip`/`.rar`, or **Folder…** for an unpacked viewer
such as Lt. Ouroumov's Modded Creator. The folder is packaged into the app's
viewer registry; the source directory is left untouched. For ICC Plus 2, the
release updater and automatic selector require a local/offline/standalone
bundle. An online-only asset is reported as unavailable. Auto skips missing registered
archives. When multiple registered versions in the detected family can be
compared, it prefers the version closest to the one requested by the project.

Replacement archives are validated before files are overlaid. Modernization is
repeat-safe: running it again updates embedded project data while preserving
the first `__original_site__` backup. Runtime cleanup targets only known or
generated bundle names; publisher-owned `app.*` scripts and styles are retained
when they are not identified as viewer runtime files.

## Settings reference

| Option | Purpose | Guidance |
| --- | --- | --- |
| Auto | Profiles project data, CYOA.CAFE metadata, routes, and runtime signals | Start here; inspect `archive_manifest.json` before forcing Browser |
| Classic | Uses historical entry-page and static-asset behavior | Lowest cost, but it does not follow story routes or runtime-only assets |
| Smart | Adds a same-origin story-route crawl | Use when links change URLs but assets do not require rendering |
| Browser | Adds JavaScript rendering, response observation, scrolling, and optional safe interaction | Most expensive; use when runtime evidence requires it |
| Safe interaction | Scrolls incrementally and activates a narrow non-form allowlist | Mutation requests and risky controls remain blocked |
| Interaction Off | Renders and scrolls without activating controls | Use when the website state must not be changed |
| Maximum pages | Hard cap for saved same-origin routes | Increase only when the manifest reports the cap was reached |
| Maximum depth | Route hops from the entry page | `0` means entry only; 30 is a practical start for a large branching story |
| Runtime pages | Maximum routes rendered in the browser engine | Keep below the overall page cap because rendering is expensive |
| Settle time | Wait after load, scroll, or safe interaction | Increase for slow animations or delayed requests |
| Scroll steps | Maximum incremental lazy-load scrolls | High values are useful only for unusually long pages |
| Safe clicks | Maximum allowlisted activations per runtime page | `0` disables clicks without disabling rendering and scrolling |
| No-progress rounds | Consecutive rounds without useful discoveries before stopping | 2 is fast; 3–4 may help slowly staged sites |

Important relationships:

- Maximum pages caps the complete route crawl; Runtime pages caps only the
  subset opened by the browser.
- Maximum depth limits distance from the entry, while Maximum pages still caps
  total route count.
- Scroll, safe-click, settle, and no-progress limits apply only to Browser or
  an Auto decision that includes Browser.
- Safe interaction is not unrestricted automation: non-GET/HEAD requests,
  forms, and dangerous controls remain blocked.

## Suggested starting profiles

- One-page runtime gallery: Browser, 50 pages, depth 10.
- Medium branching story: Auto + Safe, 300 pages, depth 30, 12 runtime pages.
- Large story: Auto + Safe, 800 pages, depth 30, 20 runtime pages.
- Conventional linked pages: Smart, 300 pages, depth 30, interaction Off.

## Processing sequence

1. Classic saves the entry HTML and discoverable assets.
2. Auto inspects CYOA.CAFE metadata, project JSON, routes, and runtime signals.
3. Static scanning examines HTML, CSS, JavaScript, `srcset`, and known dynamic
   asset patterns. Supported image templates such as `image/${name}.webp` can
   be paired with names from story data and fetched in parallel within the
   archive budgets.
4. Smart follows in-scope same-origin story links.
5. Routes are mapped to `routes/<slug>/index.html` and references are rewritten.
6. Browser capture scrolls incrementally and feeds observed assets back through
   the normal downloader pipeline.
7. Safe interaction activates allowlisted controls inside a read-mostly sandbox.
8. `archive_manifest.json` records the policy, Auto profile, route map,
   failures, limits, and runtime result.
9. Integrity verification examines actual dependencies instead of treating
   arbitrary JavaScript words such as `href` or `url` as references.

## Scope and limitations

- Crawling is restricted to HTTP(S), the same origin, and the initial story
  scope.
- Login, authentication, API, mail, telemetry, and external-domain links are
  not story routes.
- Queries that affect content remain part of cache keys and local names. Common
  cache-buster queries may be normalized.
- Page assets and route links use the final HTTP response URL after redirects.
  Explicit non-HTML response types do not consume the HTML page budget.
- Smart/Browser crawling reuses the already saved entry page and scans unchanged
  audio-player scripts once. Modified scripts are checked again automatically.
- Same-origin iframe documents and their assets are saved separately from the
  entry page. Active document cycles reuse their local paths; nested HTML is
  limited to 16 levels. Cross-origin iframe references and `srcdoc` markup are
  preserved. Dependencies embedded inside `srcdoc` are not localized.
- SVG symbols keep their fragment identifiers, including `href` and
  `xlink:href` references. Local asset URLs encode literal filename characters
  such as spaces, `#`, and `%`. Quoted CSS filenames can include spaces and
  parentheses; CSS/JavaScript redirects supply the dependency base URL.
- CSS processing skips JavaScript path inference while preserving CSS imports,
  URL rewriting, media conditions, and quoted `content:` strings. Static
  module imports, module preloads, and recognized CDN chunk maps are localized
  when their targets can be fetched. Integrity checks include SVG references
  and object documents and ignore iframe `src` values superseded by `srcdoc`.
- Next.js `/_next/image` requests are mapped back to the original image,
  including `srcset` and `imagesrcset` entries.
- Responsive image scanning, localization, and integrity checks share the
  [HTML srcset tokenization rules](https://html.spec.whatwg.org/multipage/images.html#parse-a-srcset-attribute).
  Inline data URLs and commas inside image URLs remain intact; separators do
  not require a following space. Descriptors remain available for the browser
  to select an image. All `srcset`, `imagesrcset`, and `data-srcset` values are
  checked without interpreting inline image payloads as missing files.
- Deep-scan output names are decoded once and registered as literal filesystem
  paths. Registered files retain their names when later downloads collide,
  and are reused by the normal asset cache.
- Deep scan retains original/final response URLs when saved assets are moved
  into local folders. Relative CSS imports and image/font URLs use the
  stylesheet base, including its origin and scheme. JavaScript document-relative
  path rules remain separate; CSS paths are not rewritten by Vite heuristics.
- Each deep-scan round refreshes its disk index during candidate discovery.
  Existing successful downloads are reused, cancellation is checked between
  files, and `__original_site__` recovery copies are excluded from scanning
  and from deep-scan writes, including references from active pages.
- The downloader does not bypass CAPTCHA, paywalls, age verification, or login.
- Safe interaction rejects login, send, report, vote, payment, delete, upload,
  and comment controls. Forms and non-GET/HEAD requests are not permitted.
- CYOA.CAFE records with `cyoa_pages` become direct offline galleries. Records
  with `iframe_url` resolve the real viewer instead of being misclassified as
  static images.
- A website that depends on a private backend cannot become fully offline by
  copying only its frontend.

## Inspect the output

Use **Serve** in the GUI or another local HTTP server. The GUI opens a folder
picker if the last preview folder has moved. With the CLI, use `--serve` on a
single folder download. The saved port applies unless you pass `--serve-port`.
The server supports media seeking, and saved progress is kept unless you enable
**Start with cleared browser storage**. Important files include:

- `index.html`: archive entry point;
- `routes/.../index.html`: saved story routes;
- `archive_manifest.json`: decisions, mappings, progress, and failures;
- `backup_report.txt` and failure logs: unresolved dependencies.

**Retry Assets** uses the manifest or route checkpoints to continue an archive.
It retries failed or deleted pages and retains queued routes when the page cap
is reached. It preserves original HTML link bases,
including `<base href>`, and keeps existing localized navigation intact. Raise
Maximum pages before resuming an archive that already reached its cap. New
manifests store these bases and pending URLs; older manifests still resume from
the available pages and failure records. Missing base metadata in an older
archive may require a fresh download to recover the original relative links.
An interrupted website folder is marked incomplete. Verify rejects it, and
starting the same download again restarts that folder in place.

If an image, audio file, font, stylesheet, script, or iframe dependency cannot
be downloaded, its authored reference is preserved. The downloader does not
delete the tag, replace the reference, or generate placeholder content. The
failure is recorded in `failed_assets.txt`, `failed_images.txt`,
`backup_report.txt`, or `skipped_youtube_audio.txt` as appropriate. The final
failure count covers unique assets still missing after recovery, including
failures from the mirror and deep scan. Verify notes missing `favicon.ico`,
analytics, and dependencies reported as gone at the source. A recorded HTTP
404 or 410 must match the dependency's URL or package path.
It also does not replace a missing filename with a same-stem file using a
different extension. Preserved viewer assets use the same cross-origin
private-host protection as the main downloader; blocked requests remain in the
markup and are explained in the failure report.

Direct `file://` loading can fail because of modules, CORS, fetch, or service
worker restrictions. That failure does not by itself prove that archive files
are missing.

## Troubleshooting

- **Crawl stops exactly at the cap:** increase Maximum pages and create a new
  output.
- **An image appears only after interaction:** use Browser with Safe interaction;
  complex site-specific workflows may still need custom handling.
- **Entry page works but choices fail:** inspect the manifest and use Serve.
- **Entry page returns HTTP 404 or 410:** the page is gone. An HTTP 429 indicates
  rate limiting. Retry later if the host is limiting requests.
- **Many 404s resemble code fragments:** use the current integrity checker;
  older scanners could misread JavaScript expressions.
- **Cloudflare challenge:** configure Cloudflare/FlareSolverr in Settings and
  retry.

## Development rules

- Preserve Classic defaults and historical output contracts unless a migration
  is provided.
- Keep every universal stage bounded by origin, scope, page count, depth,
  timeout, and runtime page limits.
- Route runtime assets through the normal pipeline so retries, SSRF protection,
  caching, collision handling, and reports remain active.
- Do not rewrite dynamic fragments that JavaScript still needs to compose.
- Add a regression test for each framework or site pattern that causes a bug.
- Verify results through local HTTP and inspect both the console and local
  dependencies.
