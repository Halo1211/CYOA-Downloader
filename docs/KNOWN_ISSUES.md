# Known issues

| ID | Area | Issue |
|---|---|---|
| KI-1 | Network | Local-resolution SOCKS proxies (`socks4://` and `socks5://`) try only the first resolved address. Use `socks4a://` or `socks5h://` if the proxy can resolve the hostname. |
| KI-2 | Discord | Signed Discord CDN attachment links expire. Refresh requires a working bot token and an attachment still available from Discord. |
| KI-3 | Asset hosts | Some hosts block downloads. For example, rule34 assets returned HTTP 403 in real-site testing. |
| KI-4 | Website mirroring | Image names inferred from JavaScript templates can still produce a failure for a file the site never had, such as `corrupted.webp`. |
| KI-5 | Browser cookies | An open browser can lock its cookie database. App-bound encryption can also prevent yt-dlp from exporting Chromium cookies. For YouTube audio, an exported cookies.txt is an alternative. |
| KI-6 | Network | Redirects through a remote-resolving proxy can fail when the downloader cannot enforce the destination check on that hop. See the [network guide](NETWORK_GUIDE.md). |
| KI-7 | Project parsing | Integers beyond the u64 range (for example `"points": 123456789012345678901`) are parsed as f64 by `serde_json` and lose precision when a project payload is re-normalized. Python keeps arbitrary-precision integers. Fixing this needs `serde_json`'s `arbitrary_precision`, which would change number handling across the whole workspace. |
| KI-8 | Reports | `atomic_write_json` formats floats with serde_json (`1e16`, `0.00001`) where Python's `json.dumps` writes `1e+16` / `1e-05`. No current history/resume value is a float; a custom writer would be needed to match Python bytes. |
| KI-9 | Plugins (Unix) | On Unix, a timed-out or cancelled plugin kills only the direct child process; its descendants can survive (Windows uses `taskkill /T`). Not reproducible on the supported Windows build. |
