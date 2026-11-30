#!/usr/bin/env python3
"""Measure native GTK/WebKit coordinates on a private Xvfb display.

This does not run Kiri or access a capture library. It records the effective
font DPI separately from GTK device scaling before testing a candidate zoom.
"""

import argparse
import json
import os
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--dpi", type=int, choices=(96, 144, 192), required=True)
args = parser.parse_args()
subprocess.run(["xprop", "-root", "-f", "RESOURCE_MANAGER", "8s", "-set",
                "RESOURCE_MANAGER", f"Xft.dpi:\t{args.dpi}\n"], check=True)

# Set the private X resource before GTK initializes its settings.
import gi
gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import GLib, Gtk, WebKit2

window = Gtk.Window()
view = WebKit2.WebView()
scale = window.get_scale_factor()
window.set_default_size(1280 // scale, 800 // scale)
window.set_decorated(False)
window.add(view)
screen = window.get_screen()
report = {"xft_resource_dpi": args.dpi,
          "gdk_dpi_scale": os.environ.get("GDK_DPI_SCALE"),
          "gtk_xft_dpi": window.get_settings().get_property("gtk-xft-dpi") / 1024,
          "gtk_resolution": screen.get_resolution(), "gtk_device_scale": scale,
          "webkit_version": [WebKit2.get_major_version(), WebKit2.get_minor_version(),
                             WebKit2.get_micro_version()]}
failed = True


def measure(stage):
    def completed(webview, result, *_):
        global failed
        try:
            value = webview.evaluate_javascript_finish(result)
            report[stage] = {"viewport": json.loads(value.to_string()),
                             "zoom": view.get_zoom_level(), "gtk_device_scale": view.get_scale_factor(),
                             "gtk_allocation": [view.get_allocated_width(), view.get_allocated_height()]}
            if stage == "default":
                # Exercise WebKit's native zoom API independently of Kiri.
                # Installed-app QA separately checks actual capture pixels.
                view.set_zoom_level(96 / screen.get_resolution())
                GLib.timeout_add(500, measure, "inverse_font_zoom")
            else:
                viewport = report[stage]["viewport"]
                assert [viewport["width"], viewport["height"]] == report[stage]["gtk_allocation"], report[stage]
                assert abs(viewport["dpr"] - view.get_scale_factor()) < 0.001, report[stage]
                failed = False
                Gtk.main_quit()
        except Exception as error:
            report["error"] = str(error)
            Gtk.main_quit()

    view.evaluate_javascript(
        "JSON.stringify({width:innerWidth,height:innerHeight,dpr:devicePixelRatio})",
        -1, None, None, None, completed, None)
    return False


def loaded(_view, event):
    if event == WebKit2.LoadEvent.FINISHED:
        GLib.timeout_add(500, measure, "default")


def timed_out():
    report["error"] = "Native WebKit coordinate measurement timed out"
    Gtk.main_quit()
    return False


view.connect("load-changed", loaded)
view.load_html("<!doctype html><style>html,body{margin:0;width:100%;height:100%}</style>", None)
window.show_all()
GLib.timeout_add_seconds(20, timed_out)
Gtk.main()
window.destroy()
print(json.dumps(report, sort_keys=True), flush=True)
raise SystemExit(1 if failed else 0)
