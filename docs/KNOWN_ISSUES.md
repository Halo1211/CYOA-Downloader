# Known issues

| ID | Area | Issue |
|---|---|---|
| KI-2 | Discord | Signed Discord CDN attachment links expire. Refresh requires a working bot token and an attachment still available from Discord. |
| KI-3 | Asset hosts | Some hosts block downloads. For example, rule34 assets returned HTTP 403 in real-site testing. |
| KI-4 | Website mirroring | Image names inferred from JavaScript templates can still produce a failure for a file the site never had, such as `corrupted.webp`. |
| KI-5 | Browser cookies | An open browser can lock its cookie database. App-bound encryption can also prevent yt-dlp from exporting Chromium cookies. For YouTube audio, an exported cookies.txt is an alternative. |
| KI-6 | Network | Redirects through a remote-resolving proxy can fail when the downloader cannot enforce the destination check on that hop. See the [network guide](NETWORK_GUIDE.md). |
| KI-8 | Reports | `atomic_write_json` formats floats with serde_json (`1e16`, `0.00001`) where Python's `json.dumps` writes `1e+16` / `1e-05`. No current history/resume value is a float; a custom writer would be needed to match Python bytes. |
| KI-9 | Plugins (Unix) | Timeout and cancellation stop the plugin's process group. A descendant that explicitly starts a separate process group or session can outlive that cleanup. |
