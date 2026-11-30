# Notifications and UI sounds

Client modules: `apps/desktop/src/alerts.rs` (policy, sinks, silent mode),
`sounds.rs` (synthesis, player thread), `taskbar.rs` (badge, flash, focus), `tray.rs`
(notifications, click). Decision record: [ADR 0021](ADR/0021-notifications-and-ui-sounds.md).

## Policy

"Focused" means that the main window is shown, not minimized and the foreground window
(`GetForegroundWindow`, checked when the alert fires). "Open" means that the chat of that
conversation is on screen (not the call view).

| Event | Focused, conversation open | Focused, other view | Not focused / hidden / minimized |
|---|---|---|---|
| New message from someone else | nothing | sound | sound + notification + taskbar flash |
| Incoming call | ringtone (in-app card) | ringtone | ringtone + notification + flash |

* Messages: only live `message.created` events (`Update::Incoming` of the messenger
  service) by another account that are new to this device. Own messages (also from
  another device of the same account), edits, deletions, receipts and history loaded by
  a resync never alert. The same message id never alerts twice.
* At most one message sound per 700 ms. Notifications within 5 s of each other merge into
  "N новых сообщений" (the click opens the newest conversation); otherwise the title is
  the author (" · group" in groups) and the text is the first 100 characters on one line.
* Incoming call: the ringtone loops until the invitation is no longer pending —
  accepted or declined here (stops at once and never rings again for that call),
  cancelled, ended, timed out or answered on another device (the call list says so). A
  forgotten loop stops by itself after 90 s.
* Our call waiting for answers (state "inviting", started by us): a soft ringback loop.
* Calls: our join / leave (the server confirmed the room; a rejoin after a reconnect is
  silent), others joining / leaving our call, our mute / unmute, our screen share start /
  stop.
* Connection: "lost" when the banner shows offline/reconnecting after the app was online
  once (at most once per 30 s against flapping links), "restored" only after an announced
  loss.
* Unread badge: the sum of unread messages over all conversations on the taskbar button
  (red circle, 1–9 or "9+", hidden at 0) and in the tray tooltip.
* Clicking a notification restores the window and opens the conversation (for a call: the
  conversation of the call).
* Settings (`settings/<profile>.conf`): `notifications`, `sounds`, `sound_volume` (0–100,
  default 70). Files without these keys load the defaults.
* **Muted chats (2.x):** a chat muted for 1 h / 8 h / 1 day / for ever makes no sound and
  no notification, except a message that mentions this user (`@username`) or everyone
  (`@все`, `@all`) — the shared parser `turbo_pancake_protocol::mentions` decides.
* **"Не беспокоить" (2.x, FEATURES_PLAN 5.2 / 6.3):** while the user's status is "Не
  беспокоить", or during the daily quiet hours (Settings → Уведомления, e.g. 23:00–08:00,
  may cross midnight; checked once a minute), messages make no sound and no notification,
  and an incoming call does not ring or notify — the in-app call card still shows it
  (`Alerts::set_quiet`, settings keys `quiet_hours`, `quiet_from`, `quiet_to` in minutes).

## Actions in Windows notifications (2.x, FEATURES_PLAN 6.1)

Notifications are Windows toasts (`apps/desktop/src/toast.rs`, WinRT
`ToastNotificationManager`) under the app's own AppUserModelID `turbo-pancake.desktop`,
registered per user under `HKCU\Software\Classes\AppUserModelId` (display name only; no
Start-menu shortcut needed):

* a message toast has a reply field with **"Отправить"** (sends the text to that chat and
  marks it read) and **"Прочитано"**;
* an incoming call toast (`scenario="incomingCall"`, stays on screen) has **"Принять"**
  and **"Отклонить"**;
* a click on the toast body restores the window and opens the conversation.

Clicks arrive in-process (`ToastNotification.Activated`, on a system thread, forwarded to
the UI thread) while the app runs — toasts are only shown by the running app, which keeps
running in the tray. Toasts carry no sound (the app plays its own cues). When toasts are
unavailable (notifications switched off for the app, an old shell) the tray balloon is
used as before.

## Silent mode

With `--no-activate` (every trial and smoke run) or `TURBO_PANCAKE_SILENT=1` nothing is
played, shown or flashed. Each alert that would fire prints one line on stderr instead:

```
TURBO_PANCAKE_ALERT kind=message conv=<id> actions=sound:message,notify,flash
TURBO_PANCAKE_ALERT kind=incoming_ring conv=<id> actions=loop:incoming_ring,notify,flash
TURBO_PANCAKE_ALERT kind=ring_stop actions=loop:stop
TURBO_PANCAKE_ALERT kind=call_join actions=sound:call_join
TURBO_PANCAKE_ALERT kind=badge unread=2 actions=badge:2
```

No message text or author appears in these lines (spec: no message content in logs).
The S6 trial (`benchmarks/scripts/s6-trial.ps1`) requires `message`, `incoming_ring`,
`ring_stop` and `call_join` lines from real client processes. Unit tests drive the
policy with a recording sink and never call the playback or notification APIs.

## Sounds

Original cues synthesized in Rust at first use (24 kHz mono 16-bit, a few enveloped
tones each; attack and release ramps, so no clicks; peak below -3 dBFS; volume applied at
synthesis, cache rebuilt when it changes). Played with
`PlaySoundW(SND_MEMORY | SND_ASYNC | SND_NODEFAULT)` (`SND_LOOP` for the ringtones) by one
worker thread fed through a channel: callers on the UI, call or messenger threads never
wait.

## Limitations

* UI sounds play on the **default output device**, not on the device chosen for the
  call. `PlaySound` has no device choice; routing cues through the call's audio engine
  would mean mixing them into the voice output path (and keeping that engine running
  outside calls).
* One sound at a time per process (`PlaySound`): while the incoming ringtone loops, other
  cues are dropped; the outgoing ringback is interrupted by a cue and resumes after it.
* A click on a toast left in the notification center reaches the app only while it runs
  (no COM activator is registered; starting the app from the notification center is not
  supported). The tray-balloon fallback has no actions. Without a tray icon (smoke runs,
  a shell without a notification area) the fallback shows nothing.
* Our own process is excluded from screen-share system-audio capture, so cues never reach
  viewers; they stay in-process for that reason (no helper process).
