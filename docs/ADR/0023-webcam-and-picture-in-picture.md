# ADR 0023 — 2.x phase 3.5–3.6: webcam and picture-in-picture

Status: accepted (2026-12-01). Owner-approved plan `docs/FEATURES_PLAN.md` (2026-11-29),
items 3.5 (webcam 1:1 and in groups) and 3.6 (picture-in-picture); owner request of
2026-12-01 to implement them. Windows scope per ADR 0012.

## Context

Spec §1 lists "видеокамера и видеозвонки с камерой" and §9 lists "PiP" as out of scope of
version 1. The owner's 2.x plan (a messenger for a few friends) adds both. This ADR records
how they are added without weakening the spec's requirements for voice and screen share
(§4, §5, §13 performance targets).

## Decision

* **One video pipeline.** A camera is a `ShareSource::Camera(index)` of the existing share
  pipeline: Media Foundation source reader bound to the pipeline's D3D11 device, asked for
  NV12 (the reader converts YUY2 / MJPG on the GPU where the driver can), its D3D11 sample
  copied on the GPU into the pipeline's NV12 texture, scaled by the D3D11 video processor
  and encoded by the OS (hardware) H.264 encoder (ADR 0009). The CPU touches pixels only
  when a driver hands out system-memory samples (one upload, no conversion). Same two
  layers and adaptation as a share (ADR 0011): high ≤ 720p at the camera's rate (≤ 30) and
  ≈ 1.5 Mbit/s, low ≈ 320 px at 15 fps.
* **Transport.** Two more video m-lines (camera high, camera low) offered only to servers
  that list the `camera` feature: an older SFU assigns every video m-line after the first
  to its preview line and would break previews. Old clients keep their 4 m-lines and never
  hear about cameras.
* **Per-viewer subscriptions, invisible tiles cost nothing.** A viewer tells the server
  which camera tiles it shows large (high layer, ≤ 4) and small (low layer); others are not
  forwarded at all, and only received streams are decoded. The client asks for: nothing
  while the call screen is hidden, large tiles for up to four people, small tiles for more
  people or in the strip under a watched share, and large for a camera shown over other
  windows. No server transcoding (spec §5.3).
* **Decoding** of cameras uses the preview decoder (one thread, OS decoder without DXVA per
  stream, newest picture per stream) — at most four 720p and a handful of 320 px streams.
  Our own tile shows our low layer decoded locally, so the camera device is opened once.
* **Picture-in-picture** is the share window (ADR 0019) in a small frameless mode, above
  all windows (`HWND_TOPMOST`), in the corner of the main window's monitor, draggable by
  its picture, showing the watched share (GPU path as before) or one member's camera.
  It never takes focus by itself; double click returns to a normal window.

## Consequences

* The camera adds a fixed client cost only while it is on or a camera tile is visible; idle
  memory and idle CPU are unchanged (nothing is created before use).
* Load: the SFU forwards camera packets like previews; `benchmarks/harness` has a camera
  scenario (`sfu-camera`) next to the share scenarios.
* Not verified here: real cameras (the dev machine has none: the synthetic NV12 path and the
  SFU routing are tested; capture from a device is owner-assisted), camera latency, a
  borderless topmost window above exclusive-fullscreen games.
