# ADR 0138: Linux recording stays visible without entering the video

- Status: Accepted
- Date: 2026-12-01

## Context

On Linux, starting a recording hid the countdown and then showed nothing on the
desktop. The recording was already running. The first visible confirmation was
“Recording Saved” after stop. macOS and Windows show a timer bar and a thin
region outline for the whole session. Linux omitted both because portal and
X11 capture cannot exclude a Kiri window, and the tray menu did not change
when a recording began. GNOME often has no visible tray icon unless an
extension is installed.

Linux encodes only the selected rectangle. A window that does not overlap that
rectangle cannot appear in the file. A window that does overlap it is encoded.
Wayland does not honor application window positions, so a bar requested beside
the selection may land inside it.

## Decision

- When the window manager applies positions, show the existing recording
  control bar fully outside the selection. Prefer below, above, then beside it.
  Do not show the bar when it cannot fit there, and do not allow dragging it
  into the selection. A window manager that clamps positions must not be able
  to push the bar into the crop.
- Draw the monochrome outline as a click-through stroke just outside the
  selection, on edges that have room. Do not cover the encoded rectangle.
- On Wayland, do not show those positioned windows. If the top notification
  band is outside the selection, post a critical shell notification that stays
  until the recording stops or pauses. Do not post it when that band would be
  recorded.
- While a recording is active or paused, change the tray icon and tooltip, and
  add a disabled Recording status plus Pause and Stop to the tray menu. Remove
  them when the recording returns to idle.
- Failure to show any of these indicators does not cancel an otherwise valid
  recording. Capture feedback windows stay hidden so they are not encoded.

## Consequences

A partial or window selection on X11 shows the same timer and an outline
without writing them into the video. A selection that covers the display has
no safe on-screen geometry; the tray is the ongoing indicator, and desktops
without a tray still need the recording shortcuts or commands. Wayland GNOME
shows the notification when the selection leaves the top of the display clear,
and otherwise relies on the tray plus the desktop’s own screen-share indicator.
Real GNOME Wayland and fractional-scale placement remain separate acceptance.
