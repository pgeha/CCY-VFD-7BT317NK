# VFD Status Display Plugin (Antigravity)

Streams real-time Antigravity agent lifecycle events (`SessionStart`, `PreInvocation`, `PostToolUse`, `PostInvocation`, `Stop`) to your `CCY-VFD-7BT317NK` display.

- When `vfd-desktop` (GPUI Kit) is running, events are relayed to `127.0.0.1:47890` in ~1ms for multi-harness aggregation and USB/Wi-Fi forwarding.
- When `vfd-desktop` is closed, `bin/vfd-emit.exe` automatically falls back to direct LAN UDP (`device_udp` in `~/.config/vfd-link/config.json`).
- Deliberately skips `PreToolUse` so Antigravity permission policies remain completely untouched.
