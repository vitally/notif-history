# notif-history

A standalone companion for [Hokum](https://hokum.app): a session-only history of notifications
you missed, shown in a keyboard-driven window drawn with
[Rune](https://github.com/anomalyco/rune).

Hokum stays the notification daemon. `notif-history` does not fork, patch, or replace it:
packaged `hokum-bin` keeps updating normally. A background service passively watches the session
bus, remembers notifications you did not act on, and opens its review window on demand. There
are no notification actions here — Hokum remains the place to act on a notification while it is
on screen.

![notif-history demo](docs/demo.png)

## What gets kept

History lives in memory in the background service. It survives closing the window, but is lost
when the service quits or the session ends.

A notification is recorded when Hokum replies to its D-Bus `Notify` call, with these rules
mirroring Hokum's own card semantics:

- **Kept**
  - notifications that time out or expire (`NotificationClosed` reason 1), including ones held by
    Do not disturb or hidden by a Hokum routing rule;
  - notifications an app closes itself or that are replaced (`NotificationClosed` reason 3).
- **Removed** when you explicitly interacted with them:
  - clicking/invoking an action (`ActionInvoked`);
  - dismissing the card (`NotificationClosed` reason 2).
- **Not recorded**: `transient` notifications (HUDs/OSDs), and calls Hokum rejects.
- **Updated in place** (and moved to the top): a new notification with the same `replaces_id`, or
  the same app with the same stack tag (`x-dunst-stack-tag` /
  `x-canonical-private-synchronous`).
- Body/summary markup is stripped to plain text, bodies longer than 280 characters are shortened,
  and app names are cleaned the same way Hokum cleans them (falling back to the `desktop-entry`
  hint, then `Notification`).

In the window, critical notifications (urgency 2) get Hokum's red border and a small red marker.

## Using it

```text
notif-history [toggle]       show or hide the window (starts the service when needed)
notif-history show           show and focus the window
notif-history hide           hide the window
notif-history list [--json]  list missed notifications from the running service
notif-history status         report service/window state and history size
notif-history quit           stop the service (clears session history)
notif-history service        run the service in the foreground
```

### Keyboard

| Key | Action |
| --- | --- |
| `↑` / `↓`, `j` / `k` | Move through notifications |
| `Home` / `End`, `g` / `G` | Jump to top / bottom |
| `PageUp` / `PageDown` | Move five rows |
| `Space` / `x` | Select or unselect the current notification |
| `d` / `Delete` | Dismiss the current notification |
| `Shift` + `D` | Dismiss all selected notifications |
| `Shift` + `A` | Dismiss every notification |
| `q` / `Esc` | Close the window (history stays in the service) |

### Mouse

- Click a card to move the cursor there and toggle its selection.
- Right-click a card to dismiss it.
- Header buttons dismiss the selection or everything.
- The mouse wheel scrolls the list.

Dismissing from the window removes the entry from the service's history too. The list refreshes
live when new notifications arrive while the window is open, keeping the cursor on the same
notification when possible.

## How it works

```text
notify-send / apps ──► Hokum (org.freedesktop.Notifications)
                            │
                            │ session D-Bus (monitored read-only)
                            ▼
                    notif-history service
                    ├─ D-Bus monitor thread ──► History (in memory)
                    ├─ Unix socket server   ◄── notif-history CLI
                    └─ windowless Rune app  ──► window on demand
```

- One long-running process (`notif-history service`) owns the history, the D-Bus monitor, a
  windowless Rune app, and a Unix socket at `$XDG_RUNTIME_DIR/notif-history.sock` (falling back
  to `/tmp/notif-history-<uid>.sock`). The Rune window is created on demand and destroyed when
  hidden.
- The CLI checks the socket and starts the service when needed: first via
  `systemctl --user start notif-history.service` if the user unit is installed, otherwise by
  spawning a detached `notif-history service`.
- The monitor uses a separate D-Bus monitor connection (`BecomeMonitor`) and never owns
  `org.freedesktop.Notifications` or intercepts messages. It reconnects if the bus drops.
- If the CLI was launched from a compositor shortcut, its `XDG_ACTIVATION_TOKEN` /
  `DESKTOP_STARTUP_ID` is forwarded over the socket so the window can take keyboard focus.
- The window is 620×700, floating, fixed-size, with app id `notif-history` and title
  `Notifications`. It mirrors Hokum's `omarchy` theme (square corners, IBM Plex Mono, `#121212`
  background, `#bebebe` text, `#e68e0d` accent, 2px card borders, flat shadows, `#D35F5F`
  critical).

## Build and test

Requires Rust (edition 2024) and the system libraries Rune needs (same as Hokum). The first
build fetches the pinned Rune revision.

```sh
cargo build --release
cargo test --release
```

The binary is `target/release/notif-history`.

### Headless Rune renders

Rune's tooling flags are routed straight to the UI without starting the service:

```sh
notif-history --list-scenes
notif-history --snap demo.png --scene demo
notif-history --snap empty.png --scene empty
notif-history --snap selected.png --scene selected
notif-history --snap long.png --scene long --scale 1
```

Scenes: `demo` (default), `empty`, `selected`, `long`.

## Installing (optional)

None of this is applied automatically; the app runs fine from `target/release` too.

1. Install the binary somewhere on your `PATH` (the unit below expects `~/.local/bin`):

   ```sh
   install -Dm755 target/release/notif-history ~/.local/bin/notif-history
   ```

2. Install the user service so history starts with the graphical session:

   ```sh
   install -Dm644 contrib/notif-history.service ~/.config/systemd/user/notif-history.service
   systemctl --user daemon-reload
   systemctl --user enable --now notif-history.service
   ```

   Without the unit, `notif-history toggle` still works: it starts a detached service on first
   use. `contrib/notif-history.service` passes `--user` unit checks with systemd-analyze once the
   binary is at `~/.local/bin/notif-history`.

3. Suggested Hyprland binding. The existing Hokum comma bindings in
   `~/.config/hypr/bindings.lua` leave `SUPER + SHIFT + ALT + comma` unbound after a previous
   `hl.unbind`; add:

   ```lua
   o.bind("SUPER + SHIFT + ALT + comma", "Toggle notification history", "notif-history toggle")
   ```

   (For a classic `hyprland.conf`: `bind = SUPER SHIFT ALT, comma, exec, notif-history toggle`.)

## Notes and limits

- History is session-only by design; there is no persistence to disk.
- Notifications that happen before the service starts are not captured.
- `notif-history` never takes over notification display or actions and does not modify Hokum's
  configuration or package.
- One window; closing it hides it without clearing history. `notif-history quit` clears history
  and stops monitoring until the service is started again.
