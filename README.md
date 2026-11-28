# turbo-pancake

Minimal native messenger for direct/group chats, voice calls, screen sharing, photos and files
(up to 25 MiB). No server/channel UI or decorative feed. Rust + Slint + str0m; Windows client,
Linux server. The frame clock and call signaling sleep when no call/video is active.
Requirements: `TECHNICAL_SPEC_MESSENGER_RU.md` v1.0 (owner's spec). Current status:
[docs/PROJECT_STATE.md](docs/PROJECT_STATE.md).

## Quick start

Prerequisites: `rustup` (toolchain pinned by `rust-toolchain.toml`), platform C toolchain
(MSVC Build Tools on Windows). Linux packages: see `.github/workflows/ci.yml`.
For a new Windows environment, follow [the onboarding guide](docs/ONBOARDING.md)
first (APM/LLVM tools, PostgreSQL, and local build configuration).

```bash
cargo test --workspace
cargo run --release -p turbo-pancake-app-server            # dev signaling server on 127.0.0.1:7878
cargo run --release -p turbo-pancake-desktop               # native client (default: local server)
```

Docs: [Architecture](docs/ARCHITECTURE.md) · [API](docs/API.md) · [Testing](docs/TESTING.md) ·
[Stages](docs/STAGES.md) · [ADR](docs/ADR) · [Benchmarks](benchmarks/README.md)

## Windows client 1.0.0

The Windows x64 installer is published in [GitHub Releases](https://github.com/slvx666/turbo-pancake/releases).
The generic build has **no remote server configured**: its fallback is `127.0.0.1` for local
development. For the actual server, get its `wss://…:7878/v1/signal` address and (for a private
CA) `ca.pem` from the administrator. Do not request or share `ca.key`, `server.key` or passwords.
The launcher forwards these arguments to the client:

```powershell
turbo-pancake.exe --server wss://<address>:7878/v1/signal --server-ca <path>\ca.pem
```

For a zero-configuration user installer, the owner builds a separate release with
`deploy/release.ps1 -Version 1.0.0 -DefaultServer <wss-address> -DefaultServerCa <ca.pem>`.
The address and CA are build inputs, never committed. A public web-PKI certificate needs no
`--server-ca`. TLS certificate verification cannot be disabled.

The public generic build has no pinned automatic-update signing key and is not Authenticode-signed.
That limitation must be explicit in release notes; do not present updates as configured.

Third-party: UI built with [Slint](https://slint.dev). The Royalty-free license's attribution
condition is implemented by the `AboutSlint` widget in Settings → Account (see ADR 0002).
Server setup for the administrator: [SERVER_FRIEND_GUIDE.md](docs/SERVER_FRIEND_GUIDE.md).
