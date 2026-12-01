# turbo-pancake API

Canonical schemas: [`proto/turbo_pancake/v1/`](../proto/turbo_pancake/v1). This document describes
transport, semantics and error handling. Contract tests:
`crates/protocol/tests/contract.rs`, behaviour tests: `apps/app-server/tests/signaling.rs`.

Status legend: **implemented** (code + tests exist), **planned** (stage in brackets).

## HTTP endpoints

| Method | Path | Status | Response |
|---|---|---|---|
| GET | `/healthz` | implemented | `200 ok` while the process serves requests |
| GET | `/readyz` | implemented | `200 ready`; `503 connection limit reached` (WebSockets) or `503 database unavailable` (no answer to `SELECT 1` within 2 s, S8) |
| GET | `/v1/version` | implemented | `{"server_version":"x.y.z","protocol_version":1,"messenger":true,"features":[…]}`; `features` since 2.x (see "Server features") |
| GET | `/v1/server-stats` | implemented (S8) | operator metrics, aggregate counts only: `{"connections","max_connections","db_pool":{"max","size","idle","in_use"},"password_hashing":{"concurrency","queue","running","waiting","peak_running","refused","done"}}` (`db_pool` is `null` without the messenger) |
| GET | `/v1/signal` | implemented | WebSocket upgrade (below); `503` when connection limit reached |
| POST | `/v1/auth/register` | implemented (S5) | `RegisterRequest` → `201 AuthResponse`; `409` username taken |
| POST | `/v1/auth/login` | implemented (S5) | `LoginRequest` → `AuthResponse`; `401` for unknown user *and* wrong password (same body, same cost) |
| POST | `/v1/auth/refresh` | implemented (S5) | → `AuthResponse` with a new token; the old token stops working |
| POST | `/v1/auth/logout` | implemented (S5) | → `Empty`; revokes this session, its WebSocket gets `SessionRevoked` and closes |
| GET / PATCH | `/v1/me` | implemented (S5) | → `User`; PATCH `UpdateProfileRequest{display_name, about?}` (an empty name keeps the old one; `about` since 2.x) |
| POST | `/v1/me/password` | implemented (S5) | `ChangePasswordRequest` → `AuthResponse` (this session, new token); every other session revoked; `403` wrong current password |
| GET | `/v1/sessions` | implemented (S5) | → `SessionList` (active sessions, `current` marks the caller) |
| DELETE | `/v1/sessions/{id}` | implemented (S5) | → `Empty`; `404` not the caller's |
| GET | `/v1/users/lookup?username=` | implemented (S5) | → `User`; exact, case-insensitive match; `404` none |
| GET | `/v1/blocks` | implemented (S5) | → `UserList` (users the caller blocked) |
| PUT / DELETE | `/v1/blocks/{user_id}` | implemented (S5) | → `Empty`, idempotent |
| GET | `/v1/conversations` | implemented (S5) | → `ConversationList` |
| POST | `/v1/conversations/direct` | implemented (S5) | `CreateDirectRequest{user_id}` → `Conversation` (one per pair, idempotent) |
| GET | `/v1/conversations/{id}/messages?before=&limit=` | implemented (S5) | → `MessagePage`, newest first below `before` (≤ 100) |
| POST | `/v1/conversations/{id}/messages` | implemented (S5) | `SendMessageRequest` → `201 ChatMessage`; `200` with the stored message for a repeated `client_nonce`; `403` block; optional `attachment_id` |
| PUT | `/v1/conversations/{id}/attachments?id=&name=` | implemented | authenticated raw `application/octet-stream`, streamed, default limit 25 MiB → `Attachment`; the client UUID makes retries idempotent; `413` above limit/quota |
| GET | `/v1/attachments/{id}` | implemented | authorized current members (or the uploader before sending); streamed bytes, verified length, `nosniff` + attachment disposition |
| PATCH / DELETE | `/v1/conversations/{id}/messages/{message_id}` | implemented (S5) | `EditMessageRequest` → `ChatMessage`; DELETE → tombstone; author only (`403`) |
| GET | `/v1/conversations/{id}/changes?after=&limit=` | implemented (S5) | → `MessagePage` of changes after a `change_seq` (≤ 500), tombstones included |
| POST | `/v1/conversations/{id}/read` | implemented (S5) | `MarkReadRequest` → `Receipt` (only goes up, clamped to the newest message) |
| POST | `/v1/conversations/{id}/members` | implemented (S6) | groups (see "Group conversations") |
| POST | `/v1/conversations/{id}/leave` | implemented (2.x) | `Empty` → `Empty`; groups only, the caller leaves |
| POST | `/v1/conversations/{id}/clear` | implemented (2.x) | `ClearHistoryRequest{hide}` → `Empty`; history boundary for the caller only |
| POST | `/v1/conversations/{id}/messages/{message_id}/reactions` | implemented (2.x) | `ReactRequest{emoji, remove}` → `ChatMessage` (feature `reactions`) |
| POST | `/v1/conversations/{id}/messages/{message_id}/pin` | implemented (2.x) | `PinRequest{pinned}` → `ChatMessage`; any member (feature `pins`) |
| GET | `/v1/conversations/{id}/pins` | implemented (2.x) | → `MessagePage`, newest pin first (≤ 100) |
| POST | `/v1/conversations/{id}/hide` | implemented (2.x) | `HideMessagesRequest{message_ids}` (1..=100) → `Empty`: "delete for me" (feature `hide_messages`) |
| POST | `/v1/conversations/{id}/typing` | implemented (2.x) | `Empty` → `Empty`; event only, ≤ 1 per 4 s and member (feature `typing`) |
| PUT | `/v1/conversations/{id}/settings` | implemented (2.x) | `ConversationSettings{muted_until_ms?, pinned?}` → `Conversation` (feature `chat_settings`) |
| POST | `/v1/conversations/saved` | implemented (2.x) | `Empty` → `Conversation`: the caller's "Saved messages", created once (feature `saved_messages`) |
| GET | `/v1/conversations/{id}/media?kind=&before=&limit=` | implemented (2.x) | → `MessagePage`, kind `media` / `file` / `voice` / `link`, newest first (feature `media_lists`) |
| GET | `/v1/search?q=&conversation=&from=&kind=&after_ms=&before_ms=&cursor=&limit=` | implemented (2.x) | → `SearchResult{messages, next_cursor}`, newest first (≤ 50; feature `search`) |
| GET | `/v1/attachments/{id}/thumbnail` | implemented (2.x) | JPEG ≤ 320 px for pictures with `Attachment.thumbnail` (feature `thumbnails`) |
| GET | `/v1/link-preview?url=` | implemented (2.x) | → `LinkPreview`; `404` none / not fetchable, `503` switched off (feature `link_previews`) |
| PUT / DELETE | `/v1/me/avatar` | implemented (2.x) | raw picture (PNG/JPEG/GIF/WebP ≤ 10 MiB) → `User`; DELETE → `User` (feature `avatars`) |
| PUT / DELETE | `/v1/conversations/{id}/avatar` | implemented (2.x) | the same for a group, any member → `Conversation`; writes a `GROUP_AVATAR` line |
| GET | `/v1/avatars/{hash}?size=64\|256` | implemented (2.x) | JPEG, signed-in users, immutable (cache by hash) |
| PUT | `/v1/me/status` | implemented (2.x) | `SetStatusRequest{presence, text, expires_at_ms}` → `User` (feature `statuses`) |
| GET / PUT | `/v1/me/privacy` | implemented (2.x) | `PrivacySettings{last_seen_hidden}` (feature `last_seen`) |
| GET | `/v1/friends` | implemented (2.x) | → `UserList` (feature `friends`) |
| PUT / DELETE | `/v1/friends/{user_id}` | implemented (2.x) | → `Empty`, idempotent |
| POST | `/v1/calls`, `/v1/calls/{id}/join`, `/v1/calls/{id}/leave` | planned (S1/S2/S6) | |
| GET | `/v1/update/manifest` | implemented (S7) | signed envelope `{"key_id","manifest":base64,"signature":base64}` (JSON, ≤ 64 KiB, `no-cache`); `404` none published; no authentication (ADR 0016) |
| GET | `/v1/update/files/{version}/{*path}` | implemented (S7) | release file, `application/octet-stream` with `Content-Length`; `404` for paths outside the rules (`x.y.z`, `[A-Za-z0-9._-]` segments); `503` + `Retry-After` above 8 concurrent downloads |

### Updates (S7, ADR 0016)

The manifest (format 1) is JSON: `format`, `product` (`turbo-pancake-desktop`),
`platform` (`windows-x86_64`), `version`, `published_at_ms`, `expires_at_ms`, optional
`notes`, `files[{path,size,sha256}]` (must include `turbo-pancake-desktop.exe`); unknown
fields are rejected. The Ed25519 signature covers the exact manifest bytes; clients pin
the public keys at build time, accept only newer, unexpired, not-rolled-back versions and
download files only from this server with size and SHA-256 checks. The server never
holds the signing key (`turbo-pancake-update sign` runs offline; `--update-dir` serves
its output).

### Transport security (ADR 0014)

With `--tls-cert/--tls-key` every endpoint (HTTP API and `/v1/signal`) is served over
HTTPS / WSS on the same port. Clients always verify the certificate: against the private
CA given with `--server-ca`, otherwise against the public web PKI; there is no option to
skip verification. Setup and rotation: `docs/DEPLOY-TLS.md`.

### Messenger API conventions (S5, ADR 0013)

* Bodies are protobuf (`proto/turbo_pancake/v1/api.proto`), `Content-Type:
  application/x-protobuf`, ≤ 64 KiB (`413` above). File upload is the separate raw
  `application/octet-stream` endpoint above (streamed, 25 MiB default), not a protobuf body.
  Authenticated calls send
  `Authorization: Bearer <token>`; a missing, unknown, expired or revoked token is `401`.
* Every error is an HTTP status plus `ApiError{code, message}`: `BAD_REQUEST` 400,
  `UNAUTHENTICATED` 401, `FORBIDDEN` 403, `NOT_FOUND` 404, `CONFLICT` 409,
  `PAYLOAD_TOO_LARGE` 413, `RATE_LIMITED` 429, `UNAVAILABLE` 503, `INTERNAL` 500. A
  conversation the caller is not in, and a malformed id, are `404` (nothing about its
  existence leaks).
* `503 UNAVAILABLE` always carries `Retry-After: 2` and means "the server's state, retry
  later", never a verdict on the request (S8 step 4): server without a database; database
  busy (pool exhausted for 3 s), unavailable (connection failures, PostgreSQL shutting
  down) or out of resources (SQLSTATE class 53, e.g. disk full); file upload has a five-minute
  upper bound instead of the normal 30 s request timeout; password hashing
  saturated (`server busy`: register, login and password change are bounded, a correct
  password is never answered `401` because of load); a handler running longer than 30 s
  (`request timed out`, its transaction is rolled back).
* Connections: at most 4096 open TCP/TLS connections (further clients wait in the OS
  backlog); request headers must be complete within 10 s or the connection is closed.
* IDs are UUID strings; times are Unix milliseconds.
* Usernames: 3–32 chars of `[a-z0-9_]`, case-insensitive, start with a letter, no trailing or
  doubled `_`, reserved service names refused. Passwords: 8–128 characters. Messages: 1–4000
  characters, not blank. Device names ≤ 64 characters.
* Rate limits (per address: register, login; per user: lookup, conversation creation,
  message writes) answer `429`.
* Order and sync: `server_sequence` orders messages inside a conversation (gap-free);
  `change_seq` grows with every create/edit/delete. A client keeps the highest applied
  `change_seq` per conversation, drops events at or below it and fetches `/changes?after=`
  when an event skips ahead or after any reconnect.
* Blocks: in a direct conversation with a block in either direction, sending and editing
  are `403 "you cannot message this user"` (same text whoever blocked), presence is hidden
  both ways, deleting your own messages still works.

## WebSocket `/v1/signal` (protocol v1)

* One **binary** frame = one protobuf envelope. Client sends `ClientEnvelope`, server
  sends `ServerEnvelope`. Text frames are answered with `ERROR_CODE_BAD_REQUEST`.
* Maximum frame: **64 KiB** (`MAX_FRAME_BYTES`). Larger frames close the connection.
* `protocol_version` must be `1` in every envelope. Any other value → `Error{UNSUPPORTED_VERSION}`
  followed by close.
* `request_id` (client-chosen, non-zero when a reply is wanted) is echoed in the direct
  reply or error. Unsolicited events carry `request_id = 0`.
* `event_id` is a per-connection, gap-free counter starting at 1 for every server frame.
* Unknown fields are ignored (forward compatibility within v1, tested).

### Session lifecycle

1. Client → `Hello{client_version, display_name, auth_token}` (must be first; anything
   else → `HELLO_REQUIRED`). With a token the connection is signed in (the display name
   comes from the account); a bad token → `UNAUTHENTICATED` and close. Without a token the
   display name (1–64 printable chars, no leading/trailing spaces) is required and the
   connection may only use calls — and only when the server allows anonymous calls
   (default on loopback, `--anonymous-calls`); otherwise `UNAUTHENTICATED` and close.
2. Server → `Welcome{peer_id, server_version, heartbeat_interval_ms, max_frame_bytes, user}`.
3. The client must send *some* frame (e.g. `Ping`) at least every
   `heartbeat_interval_ms`; after 30 s of silence (default) the server drops the
   connection and announces `PeerLeft{reason=TIMEOUT}`.

Messenger events on signed-in connections (`request_id = 0`, at-least-once):

| Event | When |
|---|---|
| `MessageCreated` / `MessageEdited` / `MessageDeleted{message}` | to every member of the conversation (the nonce only to the author) |
| `ReadUpdated{Receipt}` | a member's delivered/read position went up |
| `PresenceChanged{user_id, online}` | a contact's first connection opened / last one closed or timed out; also after a block change |
| `ConversationUpdated{conversation_id}` | a conversation appeared, or its members, names or block state changed: refetch it |
| `SessionRevoked{session_id}` | logout, revoke or password change elsewhere; the server closes the connection |

Presence = at least one live signed-in connection; a silent connection is dropped after the
heartbeat timeout, so a crashed client turns offline within 30 s. Server shutdown closes all
connections.

### Group conversations (S6)

All group endpoints require a valid account token. Bodies and snapshots use protobuf.

| Method and path | Request | Response |
|---|---|---|
| `POST /v1/conversations/group` | `CreateGroupRequest{title, usernames[]}` | `Conversation` |
| `PATCH /v1/conversations/{id}` | `RenameGroupRequest{title}` | `Conversation` |
| `POST /v1/conversations/{id}/members` | `AddGroupMemberRequest{username}` | `Conversation` |
| `DELETE /v1/conversations/{id}/members/{user_id}` | none | `Conversation` |

Creation includes the caller as creator and resolves 1–99 distinct other accounts by
exact case-insensitive username; invalid/missing accounts roll back the whole creation.
Titles contain 1–100 printable Unicode characters, cannot be blank, and are trimmed.
Since 2.x (feature `member_manage`) every active member can rename the group and add
members (a group of friends); only the creator removes members (403 for other active
members, 404 for outsiders); the creator cannot be removed. These endpoints cannot manage direct
conversations. Creation and management use the per-user conversation rate limit.

The limit is 100 active members including the creator (409 for a new member when
full). Add/remove are idempotent; re-adding a removed member restores access to the
existing history and keeps receipt cursors. Removal immediately denies server history,
message writes and receipts. Membership mutations and message writes serialize on the
conversation row, with rights rechecked after acquiring the lock. Direct blocks do not
prevent shared-group messages; presence privacy continues to apply.

`ConversationUpdated` goes to affected accounts, including a removed account. Clients
refetch the authoritative conversation list and discard entries no longer listed;
reconnect performs the same refresh to repair missed invalidations. Message change
cursors remain dedicated to message changes; metadata never consumes their sequence.
`Member.membership_revision` (field 5, starts at 1) increments on re-add, so a client
can detect removal followed by re-add even when both invalidations were missed.
On a change to its own revision the client discards the previous membership's pending
operations, drafts and message cursor, closes the old composer, and reloads history.
History messages carry `author_display_name` (ChatMessage field 12), so removing an
author from the active member list does not erase the author label in old messages
or replies. SQLite migration 3 refreshes existing group cursors to fill that field;
the cached message bodies and pending operations remain intact.

### Server features, service lines, leaving and clearing (2.x, FEATURES_PLAN phase 1)

`/v1/version` lists `features` the server offers: `leave_group`, `clear_history`,
`service_messages`, `call_history`, `member_manage`, and `attachments` when file storage
is configured. A server without the field is older: `1.x` has `attachments`, `0.1.x`
nothing optional. Clients hide or explain what the server cannot do.

**Service lines** (PostgreSQL migration 4). The server writes a message about an event
into the conversation: group created, member added / removed / left, group renamed, and
when a call ends — `CALL_ENDED` (duration: direct from the answer, group from the
start), `CALL_MISSED` (direct: no answer or the caller hung up; group: nobody joined),
`CALL_DECLINED`. The line is a normal message in the order and change feed
(`ChatMessage.service`, field 14: `ServiceEvent{code, target_user_id,
target_display_name, text, duration_ms}`), authored by the member who caused it, so
offline catch-up, unread counts and notifications need nothing new. `body` keeps a
readable Russian fallback for older clients. Service lines cannot be edited or deleted
(403). Call lines are written in the background after the call ended.

**Leave** (`POST /v1/conversations/{id}/leave`): groups only (403 for a direct one). The
`MEMBER_LEFT` line is written first, then the caller loses access like a removed member
(`ConversationUpdated` to everybody, 404 afterwards). A creator who leaves hands the
group to the member who has been in it longest.

**Clear** (`POST /v1/conversations/{id}/clear`, `ClearHistoryRequest{hide}`): only for the
caller. Under the conversation lock the caller's `cleared_sequence` becomes the newest
`server_sequence`; history and change pages stop serving older messages to them, and the
conversation counts as read. `Conversation.cleared_sequence` (field 10) tells the
caller's devices to drop their cached copies. `hide: true` ("delete chat") also leaves
the conversation out of the caller's list until a newer message arrives or the caller
opens it again with `POST /v1/conversations/direct`. Nobody else is affected.

**Stickers** (feature `stickers`): the pictures are embedded in the clients; a message
carries only the id (`SendMessageRequest.sticker` = 5, `ChatMessage.sticker` = 15,
`[a-z0-9_]{1,32}`, the body must be empty). The server stores the id, writes `[стикер]`
as the body for older clients and refuses to edit a sticker (403); deleting clears it.
A client without that sticker in its pack shows a placeholder.

### Messaging, search, media and profile (2.x, FEATURES_PLAN phases 2, 4, 5)

One PostgreSQL migration (`0005`) adds all three phases; every field and endpoint is an
addition, field numbers are pinned by `crates/protocol/tests/contract.rs`, and a client
uses a function only when `/v1/version` lists its feature: `reactions`, `typing`,
`mentions`, `pins`, `forward`, `chat_settings`, `hide_messages`, `saved_messages`,
`search`, `media_lists`, `avatars`, `statuses`, `last_seen`, `about`, `friends`; with
file storage also `albums`, `thumbnails`, `voice_messages`; `link_previews` unless the
administrator switched previews off (`--no-link-previews`).

**Changes of a message** (reaction, pin, "delete for me") move its `change_seq` under the
conversation lock, like an edit: devices get `message_edited` live and the change feed
serves the newest state, so offline catch-up needs nothing new. `ChatMessage` fields
16–23: `attachments` (album, the first is also field 13), `forwarded_from`
(`ForwardInfo{user_id, display_name}`), `reactions` (`Reaction{emoji, user_ids}` in order
of first use; ≤ 3 emoji per member, ≤ 20 per message), `pinned_at_ms` / `pinned_by`,
`mentions` / `mention_all`, `hidden`.

* **Mentions**: the server finds `@username` of current members and `@все` / `@всем` /
  `@all` / `@everyone` in the text (`turbo_pancake_protocol::mentions`, shared with the
  clients; e-mail addresses do not count) and counts unread ones per member
  (`Conversation.unread_mentions`, field 11).
* **Pins**: any member; pinning writes a `MESSAGE_PINNED` line (`text` = the start of the
  message, `message_id` = the message).
* **Forward**: `SendMessageRequest.forward_from_id` (field 7) with nothing else but the
  nonce; the copy carries the original author (a forward of a forward keeps it) and links
  the same files: nothing is uploaded again, a member of the target conversation may
  download them. The source must be readable by the caller.
* **Delete for me**: the message stays for the others; the caller's devices get it as a
  tombstone (`deleted` and `hidden`, no content) and drop it; history, search and pins
  leave it out for the caller. Only the caller's devices get the event.
* **Typing**: `TypingChanged` (server envelope field 36) to the other members, nothing is
  stored; at most one per 4 s and member; clients show it for 6 s or until the member's
  next message.
* **Chat settings**: `muted_until_ms` (-1 = for ever, 0 = not muted) and `pinned_at_ms`
  (Conversation fields 12, 13) are the caller's own and reach all their devices through
  `ConversationUpdated`.
* **Saved messages**: a conversation of one member (`Conversation.saved`, field 14);
  older clients see a one-member group.

**Search**: the generated `messages.search` column (Russian stemming + exact words, GIN)
over `messages.search_text`, the body lower-cased by the server (Unicode rules of the
server, so a database created with the C locale still finds Cyrillic). A query matches
as Russian words or as word prefixes ("прив" finds "привет"); only messages the caller
may read are searched (membership, history boundary, not deleted, not hidden). Paging
by `next_cursor`. Clients search their SQLite cache (FTS5, word prefixes) when the
server cannot be asked.

**Files**: up to 10 uploads per message (`SendMessageRequest.attachment_ids`, field 6).
Pictures get their size, a JPEG thumbnail (≤ 320 px) and a tiny blurred preview
(`Attachment` fields 7–10) at upload. Voice messages: upload with `voice=1`,
`duration_ms` and `waveform` (hex, ≤ 100 bars 0..=255); the body must be Ogg.

**Link previews**: fetched by the server only for `http`/`https` without user names,
only to public addresses (checked for every address the name resolves to and for every
redirect, ≤ 3), ≤ 1 MiB, 3 s in total; the answer (also a failure) is cached; the
administrator can switch previews off.

**Profile**: avatars are cropped to the centre square and stored as 64 and 256 px JPEG,
addressed by the SHA-256 of the large one (`User.avatar`, field 5; group:
`Conversation.avatar`, field 15); clients cache them by hash. A changed group avatar
writes a `GROUP_AVATAR` line whose `text` is the new hash ("" = removed). Presence:
`User` fields 6–9 and `PresenceChanged` fields 3–6 — DND is shown to others, INVISIBLE
only to the user (others see offline); the status text expires at
`status_expires_at_ms`; `last_seen_at_ms` unless the user hid it
(`PrivacySettings.last_seen_hidden`). "About me" (≤ 190 characters, `User.about`) via
`PATCH /v1/me`. Friends = direct-chat partners plus people added by id, minus removed
ones and blocks either way; presence only between people who see each other.

### Voice and screen (2.x, FEATURES_PLAN phase 3)

Migration `0006`; every field and endpoint is an addition (pinned by
`phase_3_fields_are_additive_and_pinned` in `crates/protocol/tests/contract.rs`); features
`voice_channels`, `voice_state`, `call_waiting`, `activity`, and `echo_test` when the
server has media.

* **A group's call is its voice chat** (`ConversationCall.voice_channel`, field 8;
  `started_at_ms`, field 9): `POST /v1/calls` in a group joins silently — nobody is rung,
  members see a `VOICE_STARTED` line (service code 11) and the call in the conversation
  list; it lives while anyone is inside and ends with a `CALL_ENDED` line carrying its
  length (never "missed"). Direct calls ring as before.
* **Who is in voice**: the conversation snapshot carries the current call
  (`Conversation.voice`, field 16); later changes are the call events. Each participant
  has the voice state they reported (`CallParticipant` fields 3–6: `muted`, `deafened`,
  `sharing`, `joined_at_ms`): `PUT /v1/calls/{id}/state` (`CallVoiceState` with the
  participation lease) → event `call_participant_updated` (server envelope field 37, the
  whole call) — only when the state changed.
* **Call waiting**: calling someone busy in another call rings them (older servers
  answered 409 "user is busy"); answering moves them to the new call (one call per user).
* **Connection test**: `POST /v1/calls/echo` → `CallParticipation` with `echo = true`
  (field 10) and no conversation; media is joined as for a call (`JoinCallMedia`), the
  room name starts with `call_echo_`, and the SFU sends the member's own voice back
  `ECHO_DELAY_MS` (1.5 s) later. Nobody else sees it; it ends on leave, disconnect, a real
  call or after `ECHO_MAX_MS` (60 s). Refused with 409 during a call.
* **Now playing**: `PUT /v1/me/activity` (`ActivityRequest{activity}`, ≤ 64 characters, ""
  clears) → `User.activity` (field 11) and `PresenceChanged.activity` (field 7) to the
  people who see the user's presence. Memory only; gone with the user's last connection;
  clients send it only when the user switched it on (off by default).
* **Call log**: calls stay in the server's memory; `calls` / `call_participants` (0006)
  record them in order (one writer task) and are refreshed about once a minute while a
  call is open. At start the server ends calls the log still has open
  (`end_reason = 'restart'`) at the time they were last known alive and writes their
  history lines, so a restart in the middle of a call loses nothing.

### Webcam (2.x, FEATURES_PLAN 3.5, ADR 0023)

Feature `camera` (servers with media). No migration: camera state lives in the SFU and
the call's voice state. Additions pinned by `phase_3_5_camera_fields_are_additive_and_pinned`.

* A client that sees `camera` offers two more H.264 m-lines (the session then has **four
  video m-lines**: share high, share preview, camera high, camera low). It never offers
  them to an older server: that SFU would take the extra lines for its preview line.
* Our camera is the share pipeline with a camera source (Media Foundation → NV12 on the
  GPU → hardware H.264): high layer ≤ 1280×720 at the camera's rate (≤ 30), ≈ 1.5 Mbit/s;
  low layer ≈ 320 px, 15 fps, ≈ 150 kbit/s.
* The server announces every member's camera streams to sessions with four video
  m-lines: `TrackPublished{kind: TRACK_KIND_CAMERA(4) | TRACK_KIND_CAMERA_LOW(5), ssrc,
  rtx_ssrc}` (and `TrackUnpublished`).

| Client request | Effect | Errors |
|---|---|---|
| `CameraState{room_id, active, width, height, fps, low}` (client envelope 21) | Camera on / changed / off; sides 1–1920, fps 1–60 when active. The room is told (`PeerCamera`). Sent again after every new media offer. | `BAD_REQUEST`, `NOT_IN_ROOM`, `INTERNAL` |
| `SubscribeCameras{room_id, high, low}` (client envelope 22) | The camera tiles this member shows: `high` large (at most `MAX_HIGH_CAMERAS` = 4 get the high layer, the rest the low one), `low` small; ≤ 50 distinct ids in total, none in both. **Cameras in neither list are not sent at all** (an invisible tile costs neither the server's uplink nor the viewer's decoder). Replaces the previous lists. | `BAD_REQUEST`, `NOT_IN_ROOM`, `INTERNAL` |
| `PUT /v1/calls/{id}/state` with `CallVoiceState.camera` (field 5) | The camera flag shown to the others (`CallParticipant.camera`, field 7). | as in phase 3 |

| Event | Meaning |
|---|---|
| `PeerCamera{room_id, peer_id, active, width, height, fps, low}` (server envelope 38) | A member's camera is on / changed / off. Sent for every camera that is on when the media session is accepted, then on changes; only to sessions with four video m-lines. |

A viewer's keyframe request (PLI) on a camera stream reaches its owner for that layer
(coalesced per layer, ≤ 1 per 100 ms). Camera RTP is counted in the SFU statistics as
`camera_in` / `camera_out` (not in `video_*`), subscriptions as
`camera_high_subscriptions` / `camera_low_subscriptions`.

### Rooms and relay

Account calls (S6, ADR 0015): `GET /v1/calls -> CallList`,
`POST /v1/calls (CreateCallRequest) -> CallParticipation`,
`POST /v1/calls/{id}/join -> CallParticipation`,
`POST /v1/calls/{id}/leave (LeaveCallRequest) -> Empty`,
`POST /v1/calls/{id}/decline -> Empty`. All require account authentication and current
conversation membership; direct create/join refuses blocks. Creating a direct call to
a participant already busy elsewhere returns 409. Accept/join switches the caller's
old participation across all devices; a retry by the owning session keeps its lease.
Only that session and participation id can leave; stale leave is a no-op.

Media attaches with `JoinCallMedia{call_id, participation_id}` on an authenticated
WebSocket. Regular `JoinRoom` is anonymous development only and cannot use `call_`
room ids. A removed/blocked/revoked/switched participant loses the hub/SFU session;
stale media offers cannot restore it. `CallStarted`, `CallParticipantJoined`,
`CallParticipantLeft`, `CallEnded` carry a full `ConversationCall` snapshot with a
monotonic revision. List snapshots repair missed events. The live call state is
ephemeral: restart ends calls, never restores media from old ids. Unattached leases
and unanswered invitations expire in 30 seconds; disconnect grace is 10 seconds.

| Client request | Success reply | Errors |
|---|---|---|
| `JoinRoom{room_id}` | `RoomJoined{room_id, peers[]}` (existing members); others get `PeerJoined`. While in another room: first `RoomLeft{old room}` (event, `request_id` 0), the old room's members get `PeerLeft{reason=SWITCHED}` and the media session ends; then `RoomJoined`. Same room again: `RoomJoined` with the current members, nobody else is told | `BAD_REQUEST` (invalid id), `ROOM_FULL` (default 100; checked before leaving, so the current call goes on) |
| `LeaveRoom{room_id}` | `RoomLeft{room_id}`; others get `PeerLeft{reason=LEFT}`. Not in that room: `RoomLeft` all the same, nothing changes (idempotent) | — |
| `Signal{room_id, to_peer_id, description \| ice_candidate}` | none; target gets `SignalRelay{from_peer_id, ...}` | `NOT_IN_ROOM`, `PEER_NOT_FOUND`, `BAD_REQUEST` (self-target, missing payload, SDP > 32 KiB, untyped SDP, candidate > 1 KiB) |
| `Ping{client_time_us}` | `Pong{client_time_us}` | — |

* An anonymous development connection is in at most one room at a time: a new join
  closes the previous room. `ALREADY_IN_ROOM` stays reserved. Authenticated S6 calls
  enforce one participation per account across devices through the lease described
  above, and cannot use this anonymous `JoinRoom` path.
* A `RoomLeft` for the room the client is in, without its own leave, means the server
  ended the membership; the desktop client ends the call and does not rejoin by itself.
* Room id: 1–64 chars of `[A-Za-z0-9_-]`.
* Abrupt disconnects announce `PeerLeft{reason=DISCONNECTED}`.
* Ordering guarantee: `RoomJoined` is always delivered to the joiner before any
  `SignalRelay` from members who reacted to its `PeerJoined`.
* Slow consumers: each connection has a bounded outbound queue (256 frames); a peer
  whose queue overflows is disconnected rather than buffering without limit.
* The server never logs SDP/ICE contents or media datagrams.

### Media through the server (SFU, ADR 0007)

| Client request | Success reply | Errors |
|---|---|---|
| `MediaOffer{room_id, sdp, transport, dialed_ip}` (in the joined room) | `MediaAnswer{room_id, sdp, transport}` with the same `request_id` | `NOT_IN_ROOM`, `BAD_REQUEST` (no transport, empty SDP or > 32 KiB, offer rejected e.g. UDP disabled), `INTERNAL` (media server busy/unavailable) |
| `MediaDatagram{data}` (transport `WEBSOCKET` only) | none; the server sends `MediaDatagram` back | dropped silently when invalid (empty, > 2048 bytes) or without a media session |

* The client offers one sendrecv Opus m-line; the server is ICE-lite, its candidates are in
  the answer: for `UDP` the IP the client dialed, configured public IPs and its LAN
  address, all with the media port (default: the WebSocket port number, UDP); for
  `WEBSOCKET` a virtual address — datagrams then travel inside `MediaDatagram` frames.
* A new `MediaOffer` replaces the connection's media session; `LeaveRoom` and a closed
  connection end it.
* Media datagrams to a slow connection are dropped (like packet loss), never queued
  without bound, and never disconnect it.

Server events (ADR 0008, spec §11 `media.track_published/unpublished`):

| Event | Meaning |
|---|---|
| `TrackPublished{room_id, peer_id, ssrc, kind, rtx_ssrc}` | The member's stream arrives on this connection's media session as the RTP stream `ssrc`: `kind` `AUDIO` (0, voice; what S2 servers sent without the field), `SCREEN` (H.264 video, with its RTX stream `rtx_ssrc`) or `SCREEN_AUDIO` (the share's system audio). Sent for every member already present when the client's media session is accepted, then whenever another member's session starts. |
| `TrackUnpublished{room_id, peer_id, ssrc, kind}` | That stream ended (member left, its session was replaced or died). |

* Every other member is its own SSRC on the one audio m-line; no renegotiation. A
  member's new session gets a new SSRC (its `TrackUnpublished` for the old one comes
  first). The server answers without the RTP `mid` header extension, so streams are told
  apart by SSRC only; packets of an SSRC not announced yet are dropped by the client.

### Screen share (S3, ADR 0010)

The client's offer has three m-lines (four since S4, see below): voice (Opus), screen video (H.264, packetization
mode 1, RTX) and the share's system audio (Opus). Requests need a media session in the
joined room.

| Client request | Effect | Errors |
|---|---|---|
| `ScreenShare{room_id, active, width, height, fps}` | Starts/updates (`active`, size 1..=4096, fps 1..=240) or stops this member's share; every other member gets `ScreenShareState`. Send it again after every new `MediaOffer` (a new media session forgets the share). | `BAD_REQUEST` (validation), `NOT_IN_ROOM` (no room or no media session), `INTERNAL` (media server busy) |
| `SubscribeScreen{room_id, peer_id}` | Watch that member's share (`""` = none); replaces the previous subscription. The server forwards the share's video and system audio only to its subscribers and asks the sharer for a keyframe. | as above |

| Event | Meaning |
|---|---|
| `ScreenShareState{room_id, peer_id, active, width, height, fps}` | A member started, changed or stopped sharing. Sent for every active share when the client's media session is accepted, then on every change; a member who leaves or loses its media session stops sharing. |

* Loss repair: NACK/RTX on each leg (client ↔ server), keyframe requests (PLI/FIR) from a
  viewer reach the sharer. The sending client paces video (12 Mbit/s cap).

### Layers and previews (S4, ADR 0011)

A client that can carry previews offers a fourth m-line (second H.264 video m-line) on
which it sends the low preview layer of its share (≈ 320 px longest side, ≈ 10 fps, same
RTP timestamps as the high layer). The server announces every member's preview stream as
`TrackPublished{kind: TRACK_KIND_SCREEN_PREVIEW(3), ssrc, rtx_ssrc}` — only to sessions
with four m-lines (an S3 client would read an unknown kind as audio).

| Client request | Effect | Errors |
|---|---|---|
| `ScreenShare{…, bitrate_kbps, preview}` | As in S3, plus the high layer's target bitrate (≤ 100 000, used for the server's high-stream budget) and whether a preview layer is sent. Sent again when adaptation changes size, rate or bitrate. | as above |
| `SubscribeScreen{room_id, peer_id, layer}` | `layer`: `SCREEN_LAYER_AUTO(0)` (default: high unless the viewer's downlink loses packets or the budget is used up), `HIGH(1)`, `LOW(2)`. The same peer with another layer switches the running stream at the next keyframe of the new layer (sequence numbers continue). Unknown layer → `BAD_REQUEST`. | as above |
| `SubscribePreviews{room_id, peer_ids}` | The shares shown as previews (≤ `MAX_PREVIEWS` = 50 distinct non-empty ids), replacing the previous list; `[]` = none. Previews of members not sharing wait until they do. | `BAD_REQUEST`, `NOT_IN_ROOM`, `INTERNAL` |

| Event | Meaning |
|---|---|
| `ScreenShareState{…, bitrate_kbps, preview}` | `preview`: a preview layer can be received for this share. |
| `VoiceFeedback{room_id, listeners_loss_percent}` | The worst packet loss (percent) on the way from the server to any *other* member of the room, from their receiver reports, smoothed (falls by a fifth per report). Sent to a member with a media session when the value changes. The client prepares its voice encoder for it (expected loss 10–30 %, ADR 0018); clients that do not know the message ignore it. |
| `ScreenSubscription{room_id, peer_id, requested, layer, reason}` | spec §11 `subscription.updated`: the layer (`HIGH`/`LOW`) the watched share flows with now or after the pending switch, and why: `REQUESTED(1)`, `NETWORK(2)` (auto, ≥ 8 % loss in two receiver reports or ≥ 20 % in one; back up after 8 clean reports and a hold that doubles after a failed probe, 8–64 s), `ADMISSION(3)` (server budget `--max-high-egress-mbps` used up; earlier subscriptions keep theirs), `SINGLE_LAYER(4)` (the sharer sends no preview). Sent after every `SubscribeScreen` and on every change. |

### Error codes

`UNSUPPORTED_VERSION(1)`, `BAD_REQUEST(2)`, `PAYLOAD_TOO_LARGE(3)`, `HELLO_REQUIRED(4)`,
`ALREADY_IN_ROOM(5)`, `NOT_IN_ROOM(6)`, `PEER_NOT_FOUND(7)`, `ROOM_FULL(8)`, `INTERNAL(9)`,
`UNAUTHENTICATED(10)`.
`Error.message` is human-readable and never contains secrets or user content.

## Compatibility policy

* Field numbers are never reused; removed fields become `reserved`.
* Adding fields / oneof variants is allowed within v1; clients must ignore unknown ones.
* Breaking changes → new package `turbo_pancake.v2`, new `PROTOCOL_VERSION`, server supports
  both for one release cycle.
* Binary encodings of representative messages are pinned in contract tests.
