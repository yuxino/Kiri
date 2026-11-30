"""Focused installed-app X11 capture on an isolated Xvfb/Xft desktop.

Invoke through linux-native.sh with the hidpi scenario. The application gets
ordinary capture input and its normal disposable HOME/XDG library.
"""

import argparse
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import traceback

from PIL import Image, ImageChops, ImageGrab, ImageStat
from linux_desktop_fixture import DesktopFixture


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--executable", required=True, type=Path)
parser.add_argument("--output", required=True, type=Path)
args = parser.parse_args()
profile = Path(os.environ.get("KIRI_QA_PROFILE", "/missing")).resolve()
if sys.platform != "linux" or not profile.is_dir() or os.environ.get("XDG_SESSION_TYPE") != "x11":
    raise SystemExit("Use linux-native.sh to create an isolated X11 desktop")
for name in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR", "TMPDIR"):
    if not Path(os.environ[name]).resolve().is_relative_to(profile):
        raise SystemExit(f"{name} must be inside the disposable QA profile")
dpi = int(os.environ["KIRI_X11_QA_DPI"])
if dpi not in (96, 144, 192):
    raise SystemExit("Expected Xft DPI96,144,192")
output = args.output.resolve()
output.mkdir(parents=True, exist_ok=True)
report = {"success": False, "xft_dpi": dpi, "gdk_scale": os.environ["GDK_SCALE"],
          "not_tested": ["physical/mixed-scale multiple monitors", "HiDPI scrolling", "hardware"]}
process = manager = fixture = None


def command(*arguments, check=True):
    return subprocess.run(arguments, check=check, capture_output=True, timeout=12)


def wait_for(label, predicate, timeout=30):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if process is not None and process.poll() is not None:
            raise RuntimeError(f"Kiri exited during {label}: {process.returncode}")
        value = predicate()
        if value:
            return value
        time.sleep(0.1)
    raise RuntimeError(f"Timed out: {label}")


def overlay():
    result = command("xdotool", "search", "--onlyvisible", "--pid", str(process.pid), check=False)
    for window in result.stdout.decode().split():
        info = command("xwininfo", "-id", window).stdout.decode()
        bounds = {}
        for key, label in (("x", "Absolute upper-left X"), ("y", "Absolute upper-left Y"),
                           ("width", "Width"), ("height", "Height")):
            match = re.search(rf"^\s*{re.escape(label)}:\s*(-?\d+)\s*$", info, re.MULTILINE)
            if match:
                bounds[key] = int(match.group(1))
        if bounds == {"x": 0, "y": 0, "width": 1280, "height": 800}:
            return window
    return None


def clipboard_png():
    result = command("xclip", "-selection", "clipboard", "-t", "image/png", "-o", check=False)
    if result.returncode == 0 and result.stdout.startswith(b"\x89PNG"):
        return result.stdout
    return None


def stop(child):
    if child is not None and child.poll() is None:
        child.terminate()
        try:
            child.wait(timeout=10)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait(timeout=5)


try:
    with (output / "openbox.log").open("wb") as log:
        manager = subprocess.Popen(["openbox"], stdout=log, stderr=subprocess.STDOUT)
    wait_for("window manager", lambda: b"window id" in command(
        "xprop", "-root", "_NET_SUPPORTING_WM_CHECK", check=False).stdout)
    command("xprop", "-root", "-f", "RESOURCE_MANAGER", "8s", "-set", "RESOURCE_MANAGER", f"Xft.dpi:\t{dpi}\n")
    report["resource_manager"] = command("xprop", "-root", "RESOURCE_MANAGER").stdout.decode()
    fixture = DesktopFixture(output)
    fixture.request("show")
    time.sleep(0.5)
    source = ImageGrab.grab().convert("RGB")
    assert source.size == (1280, 800)
    source.save(output / "source.png")
    # At 144/192 DPI the old production from_point call scales this raw
    # position beyond the only physical output, before any overlay is created.
    command("xdotool", "mousemove", "--sync", "1000", "600")
    with (output / "app.log").open("wb") as log:
        process = subprocess.Popen([str(args.executable.resolve()), "--capture"], stdout=log, stderr=subprocess.STDOUT)
    report["overlay_window"] = wait_for("full-display overlay at physical pointer1000,600", overlay)
    wait_for("painted overlay", lambda: sum(ImageStat.Stat(ImageChops.difference(
        ImageGrab.grab().convert("RGB"), source)).mean) > 1)
    time.sleep(0.5)
    ImageGrab.grab().save(output / "overlay.png")
    region = (220, 240, 900, 620)
    command("xdotool", "mousemove", "--sync", str(region[0]), str(region[1]), "mousedown", "1")
    for step in range(1, 5):
        x = region[0] + (region[2] - region[0]) * step // 4
        y = region[1] + (region[3] - region[1]) * step // 4
        command("xdotool", "mousemove", "--sync", str(x), str(y))
        time.sleep(0.05)
    command("xdotool", "mouseup", "1")
    time.sleep(0.5)
    command("xdotool", "key", "Return")
    png = wait_for("confirmed screenshot clipboard pixels", clipboard_png)
    wait_for("capture overlay closes", lambda: overlay() is None)
    (output / "clipboard.png").write_bytes(png)
    actual = Image.open(io.BytesIO(png)).convert("RGB")
    expected = source.crop(region)
    if actual.size != expected.size:
        raise RuntimeError(f"Physical crop size {actual.size}, expected {expected.size}")
    difference = ImageChops.difference(actual, expected)
    error = sum(ImageStat.Stat(difference).mean) / 3
    report["crop"] = {"physical_region": region, "size": actual.size, "mean_pixel_error": error}
    if error > 1.5:
        difference.save(output / "difference.png")
        raise RuntimeError(f"Captured pixels differ from the actual desktop crop: {error}")
    library = Path(os.environ["XDG_DATA_HOME"]) / "kiri"
    index = library / "library.json"

    def saved_capture():
        saved = json.loads(index.read_text()) if index.is_file() else []
        return saved if len(saved) == 1 else None

    saved = wait_for("one saved library capture", saved_capture)
    asset = saved[0]
    if asset["kind"] != "image" or (asset["pixelWidth"], asset["pixelHeight"]) != expected.size:
        raise RuntimeError(f"Saved capture has incorrect image metadata: {asset}")
    filename = Path(asset["filename"])
    if filename.name != str(filename):
        raise RuntimeError("Saved capture filename escaped the isolated library")
    with Image.open(library / "Assets" / filename) as saved_image:
        saved_pixels = saved_image.convert("RGB")
    if saved_pixels.size != expected.size or ImageChops.difference(saved_pixels, actual).getbbox():
        raise RuntimeError("Saved image pixels differ from the verified clipboard capture")
    report["saved_asset_count"] = len(saved)
    report["success"] = True
except Exception:
    report["error"] = traceback.format_exc()
    ImageGrab.grab().save(output / "failure.png")
    raise
finally:
    stop(process)
    if fixture is not None:
        fixture.close()
    stop(manager)
    (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
