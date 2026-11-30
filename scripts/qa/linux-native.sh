#!/usr/bin/env bash
# Run only against a fresh virtual desktop and throwaway user profile.
set -euo pipefail

if [[ "$(uname -s)" != Linux ]]; then
  echo "Linux native QA requires Linux with Xvfb and a window manager." >&2
  exit 1
fi

repository_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
executable="$(realpath "${1:-$repository_root/src-tauri/target/release/kiri}")"
output="${KIRI_LINUX_QA_DIR:-$repository_root/linux-native-review}"
mkdir -p "$output"
output="$(realpath "$output")"
test -x "$executable"
qa_driver=linux-native.py
qa_scale=1
if [[ "${2:-full}" == hidpi ]]; then
  qa_driver=linux-x11-hidpi.py
  case "${KIRI_X11_QA_DPI:-}" in
    96|144) qa_scale=1 ;;
    192) qa_scale=2 ;;
    *) echo 'HiDPI QA requires KIRI_X11_QA_DPI=96,144,192.' >&2; exit 1 ;;
  esac
elif [[ "${2:-full}" != full ]]; then
  echo 'Unknown Linux QA scenario.' >&2
  exit 1
fi
for command in xvfb-run dbus-run-session openbox xdotool xclip xprop xwininfo; do
  command -v "$command" >/dev/null
done

qa_profile="$(mktemp -d "${TMPDIR:-/tmp}/kiri-linux-qa.XXXXXXXX")"
cleanup_profile() {
  # This variable is assigned only by this script's mktemp call above.
  local created_profile="$qa_profile"
  qa_profile=''
  [[ -n "$created_profile" ]] || return 0

  local document_mount="$created_profile/runtime/doc"
  local mount_type unmount_command
  if ! command -v findmnt >/dev/null; then
    printf 'QA profile retained (findmnt unavailable): %s\n' "$created_profile" >&2
    return 0
  fi
  if mount_type="$(findmnt --noheadings --raw --output FSTYPE --mountpoint "$document_mount" 2>/dev/null)"; then
    case "$mount_type" in
      fuse|fuse.*)
        if command -v fusermount3 >/dev/null; then
          unmount_command=fusermount3
        elif command -v fusermount >/dev/null; then
          unmount_command=fusermount
        else
          printf 'QA profile retained (FUSE unmount tool unavailable): %s\n' "$created_profile" >&2
          return 0
        fi
        if ! "$unmount_command" -u -- "$document_mount"; then
          printf 'QA profile retained (document portal unmount failed): %s\n' "$created_profile" >&2
          return 0
        fi
        if findmnt --mountpoint "$document_mount" >/dev/null 2>&1; then
          printf 'QA profile retained (document portal is still mounted): %s\n' "$created_profile" >&2
          return 0
        fi
        ;;
      *)
        printf 'QA profile retained (unexpected mount type %s): %s\n' "$mount_type" "$created_profile" >&2
        return 0
        ;;
    esac
  fi
  if ! rm -rf --one-file-system -- "$created_profile"; then
    printf 'QA profile cleanup incomplete; retained at: %s\n' "$created_profile" >&2
  fi
  return 0
}

cleanup_on_exit() {
  local qa_exit_status=$?
  trap - EXIT
  cleanup_profile
  exit "$qa_exit_status"
}
trap cleanup_on_exit EXIT
mkdir -p "$qa_profile"/{home,config,data,cache,state,runtime,tmp}
chmod 700 "$qa_profile/runtime"

# No Kiri runtime test switches: HOME/XDG isolate the ordinary production
# library and recording segments while Xvfb provides real X11 windows for
# the native capture backend. Accessibility is enabled only on this session bus.
# Xvfb has no hardware compositor: WebKit can expose a loaded DOM but paint
# nothing with software GL (https://github.com/tauri-apps/tauri/issues/15936).
# Disable compositing only inside this QA process tree, never in the app or
# the user's GNOME session, and record this rendering limit in report.json.
env -u DISPLAY -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DBUS_SESSION_BUS_ADDRESS -u NO_AT_BRIDGE \
  -u HYPRLAND_INSTANCE_SIGNATURE -u SWAYSOCK \
  HOME="$qa_profile/home" \
  XDG_CONFIG_HOME="$qa_profile/config" \
  XDG_DATA_HOME="$qa_profile/data" \
  XDG_CACHE_HOME="$qa_profile/cache" \
  XDG_STATE_HOME="$qa_profile/state" \
  XDG_RUNTIME_DIR="$qa_profile/runtime" \
  TMPDIR="$qa_profile/tmp" \
  XDG_SESSION_TYPE=x11 \
  XDG_CURRENT_DESKTOP=Openbox \
  GDK_BACKEND=x11 GDK_SCALE="$qa_scale" GDK_DPI_SCALE=1 \
  LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_COMPOSITING_MODE=1 GSETTINGS_BACKEND=memory \
  RUST_LOG=info RUST_BACKTRACE=1 \
  LANG=C.UTF-8 LC_ALL=C.UTF-8 \
  KIRI_QA_PROFILE="$qa_profile" \
  xvfb-run --auto-servernum --server-args='-screen 0 1280x800x24 -noreset -nolisten tcp' \
  dbus-run-session -- /usr/bin/python3 "$repository_root/scripts/qa/$qa_driver" \
  --executable "$executable" --output "$output"
