# Release build 2.0.0

Date: 2026-12-01. Script: `deploy/release.ps1`. Commit `32e1523`; rustc 1.99.1 (58cf8f9c3 2026-10-13).

| File | Bytes | SHA-256 |
|---|---|---|
| `release.json` | 2124 | `ade8eade663371525ca6695d5d25452d2f58f0bf807bac0920d5da8dff07a4b1` |
| `server/install-server.sh` | 8654 | `94e16150413b1d3251f51746276f73551f4b27607843e2cf4602e0d9473be735` |
| `server/SERVER_FRIEND_GUIDE.md` | 24676 | `fa24db3e91d273ba0f01356ac79d2f52f863f2aaa92d8ce91e2258e36bdeb6d2` |
| `server/SHA256SUMS` | 250 | `0515528dad6abeea1fbe50aa3462fd769ef6fff08c5c269bc94857906a22b1b2` |
| `server/src.tar.gz` | 3179952 | `19b488c3271089c914ab0b643a869e70071ddd34c11e941d9114bed20f5568e3` |
| `SERVER_FRIEND_GUIDE.md` | 24676 | `fa24db3e91d273ba0f01356ac79d2f52f863f2aaa92d8ce91e2258e36bdeb6d2` |
| `tools/turbo-pancake-update.exe` | 2079232 | `e65fe6ea1ff047d28774e42639c7f95c80eb3d2f7b2d9ec6b8437bf4dbdfb7b3` |
| `windows/client/turbo-pancake.exe` | 758272 | `56ab23756d04e8f4fa23b2e95f4e3c63a9b674ad6a6e5e5cbf1887c59c76f9ac` |
| `windows/client/turbo-pancake-desktop.exe` | 40096768 | `21e38b750bb533022043ed456abf8d6797508fca92331c02057b64e059773f2a` |
| `windows/turbo-pancake-setup-2.0.0.exe` | 19397120 | `c29e565ac29d9bf3d687c9b0584f97d0655895fe42fd6116e86104c67e33014a` |

* Installer: 18.5 MiB (limit 30 MB).
* Default server built in: False; private CA built in: False; update keys pinned: 0; signed update: False.
* Checksums: 10 files match (`release.ps1 -Verify`).
* Build time: 933 s.
