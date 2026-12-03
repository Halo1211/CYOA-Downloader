# Known issues

| ID | Area | Issue |
|---|---|---|
| KI-1 | Network | Local-resolution SOCKS proxies (`socks4://` and `socks5://`) try only the first resolved address. Use `socks4a://` or `socks5h://` if the proxy can resolve the hostname. |
| KI-2 | Discord | Signed Discord CDN attachment links expire. Refresh requires a working bot token and an attachment still available from Discord. |
| KI-3 | Asset hosts | Some hosts block downloads. For example, rule34 assets returned HTTP 403 in real-site testing. |
| KI-4 | Website mirroring | Image names inferred from JavaScript templates can still produce a failure for a file the site never had, such as `corrupted.webp`. |
| KI-5 | Browser cookies | An open browser can lock its cookie database. App-bound encryption can also prevent yt-dlp from exporting Chromium cookies. For YouTube audio, an exported cookies.txt is an alternative. |
| KI-6 | Network | Redirects through a remote-resolving proxy can fail when the downloader cannot enforce the destination check on that hop. See the [network guide](NETWORK_GUIDE.md). |
