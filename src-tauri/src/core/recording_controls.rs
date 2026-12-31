//! Placement in global logical display coordinates. The recording region is
//! fixed; only the controls adapt to the available desktop and their content.

use super::geometry::Rect;

/// Match display identity before computing the controls' work-area bounds.
/// macOS scales each monitor's origin independently; those physical rectangles
/// can overlap, so compare in the shared logical desktop coordinate space.
pub fn monitor_contains_screen(
    screen: Rect,
    screen_scale: f64,
    monitor_physical: Rect,
    monitor_scale: f64,
) -> bool {
    let (screen_factor, monitor_factor) = if cfg!(target_os = "macos") {
        (1.0, 1.0 / monitor_scale)
    } else {
        (screen_scale, 1.0)
    };
    let x = (screen.x + screen.width / 2.0) * screen_factor;
    let y = (screen.y + screen.height / 2.0) * screen_factor;
    x >= monitor_physical.x * monitor_factor
        && y >= monitor_physical.y * monitor_factor
        && x < (monitor_physical.x + monitor_physical.width) * monitor_factor
        && y < (monitor_physical.y + monitor_physical.height) * monitor_factor
}

pub fn controls_frame(
    work_area: Rect,
    region: Rect,
    size: (f64, f64),
    preferred: Option<(f64, f64)>,
) -> Rect {
    let margin = 8.0_f64
        .min(work_area.width / 4.0)
        .min(work_area.height / 4.0);
    let bounds = Rect::new(
        work_area.x + margin,
        work_area.y + margin,
        (work_area.width - margin * 2.0).max(1.0),
        (work_area.height - margin * 2.0).max(1.0),
    );
    let width = size.0.min(bounds.width);
    let height = size.1.min(bounds.height);
    let right = bounds.x + bounds.width - width;
    let bottom = bounds.y + bounds.height - height;
    let fit = |x: f64, y: f64| {
        Rect::new(
            x.clamp(bounds.x, right),
            y.clamp(bounds.y, bottom),
            width,
            height,
        )
    };
    if let Some((x, y)) = preferred {
        return fit(x, y);
    }

    let x = region.x + region.width - width;
    let y = region.y + region.height - height;
    let below = region.y + region.height + 8.0;
    if below >= bounds.y && below <= bottom {
        return fit(x, below);
    }
    let above = region.y - height - 8.0;
    if above >= bounds.y && above <= bottom {
        return fit(x, above);
    }
    let beside = region.x + region.width + 8.0;
    if beside >= bounds.x && beside <= right {
        return fit(beside, y);
    }
    let left = region.x - width - 8.0;
    if left >= bounds.x && left <= right {
        return fit(left, y);
    }
    // Full-display / near-full-display recording: keep controls accessible
    // inside the work area, above the Dock/taskbar. Capture excludes them.
    fit(x - 8.0, y - 8.0)
}

pub fn expand_controls_up(work_area: Rect, current: Rect) -> bool {
    current.y + current.height / 2.0 > work_area.y + work_area.height / 2.0
}

/// Choose an edge at placement or after dragging. Reuse it during resizes
/// because the expanded panel's midpoint can cross the display midpoint.
pub fn resize_at_controls(
    work_area: Rect, current: Rect, size: (f64, f64), expand_up: Option<bool>,
) -> ((f64, f64), bool) {
    let up = expand_up.unwrap_or_else(|| expand_controls_up(work_area, current));
    let x = current.x + current.width - size.0;
    let y = if up { current.y + current.height - size.1 } else { current.y };
    ((x, y), up)
}

#[cfg(any(target_os = "linux", test))]
const OUTSIDE_GAP: f64 = 8.0;
#[cfg(any(target_os = "linux", test))]
const MIN_VISIBLE_CONTROLS_WIDTH: f64 = 96.0;
#[cfg(any(target_os = "linux", test))]
const MIN_VISIBLE_CONTROLS_HEIGHT: f64 = 28.0;
/// Shell notifications on GNOME and KDE occupy the top of the display.
#[cfg(any(target_os = "linux", test))]
const NOTIFICATION_BAND_HEIGHT: f64 = 120.0;

#[cfg(any(target_os = "linux", test))]
fn finite_positive(rect: Rect) -> bool {
    [rect.x, rect.y, rect.width, rect.height]
        .iter()
        .all(|value| value.is_finite())
        && rect.width > 0.0
        && rect.height > 0.0
}

#[cfg(any(target_os = "linux", test))]
fn intersects(a: Rect, b: Rect) -> bool {
    a.width > 0.0
        && a.height > 0.0
        && b.width > 0.0
        && b.height > 0.0
        && a.x < b.x + b.width
        && a.x + a.width > b.x
        && a.y < b.y + b.height
        && a.y + a.height > b.y
}

#[cfg(any(target_os = "linux", test))]
fn intersection(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    Rect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
}

#[cfg(any(target_os = "linux", test))]
fn clamp_origin(origin: f64, length: f64, screen_origin: f64, screen_length: f64) -> f64 {
    if length >= screen_length {
        screen_origin
    } else {
        origin.clamp(screen_origin, screen_origin + screen_length - length)
    }
}

/// The bar must lie fully on screen and stay one point clear of the selection
/// so a scaled window border cannot cross into the crop.
#[cfg(any(target_os = "linux", test))]
fn outside_panel_is_recordable(panel: Rect, screen: Rect, region: Rect) -> bool {
    let visible = intersection(panel, screen);
    (visible.width - panel.width).abs() < 0.01
        && (visible.height - panel.height).abs() < 0.01
        && panel.width + 0.01 >= MIN_VISIBLE_CONTROLS_WIDTH
        && panel.height + 0.01 >= MIN_VISIBLE_CONTROLS_HEIGHT
        && !intersects(panel, Rect::new(region.x - 1.0, region.y - 1.0, region.width + 2.0, region.height + 2.0))
}

#[cfg(any(target_os = "linux", test))]
fn outside_candidate(screen: Rect, region: Rect, size: (f64, f64), x: f64, y: f64) -> Option<Rect> {
    let width = size.0.min(screen.width).max(1.0);
    let height = size.1;
    // Prefer a fully on-screen bar. If clamping would pull it into the
    // selection, keep the overhanging position instead.
    let clamped = Rect::new(clamp_origin(x, width, screen.x, screen.width), y, width, height);
    if outside_panel_is_recordable(clamped, screen, region) {
        return Some(clamped);
    }
    let raw = Rect::new(x, y, width, height);
    outside_panel_is_recordable(raw, screen, region).then_some(raw)
}

/// Place recording controls in global logical points so the window cannot be
/// encoded. Linux capture is cropped to the selection and cannot exclude a
/// window that overlaps it. macOS and Windows keep using [`controls_frame`],
/// which may sit inside the region because those captures skip Kiri's windows.
#[cfg(any(target_os = "linux", test))]
pub fn controls_frame_outside_capture(screen: Rect, region: Rect, size: (f64, f64)) -> Option<Rect> {
    if !finite_positive(screen) || !finite_positive(region) || !size.0.is_finite() || !size.1.is_finite()
        || size.0 < MIN_VISIBLE_CONTROLS_WIDTH || size.1 < MIN_VISIBLE_CONTROLS_HEIGHT
    {
        return None;
    }
    let width = size.0.min(screen.width);
    let height = size.1;
    let preferred_x = region.x + region.width - width;
    let preferred_y = region.y + region.height - height;

    let mut candidates = Vec::with_capacity(8);
    let below = region.y + region.height + OUTSIDE_GAP;
    if below + height <= screen.y + screen.height {
        candidates.push((preferred_x, below));
    }
    let above = region.y - OUTSIDE_GAP - height;
    if above >= screen.y {
        candidates.push((preferred_x, above));
    }
    let right = region.x + region.width + OUTSIDE_GAP;
    if right + width <= screen.x + screen.width {
        candidates.push((right, preferred_y));
    }
    let left = region.x - OUTSIDE_GAP - width;
    if left >= screen.x {
        candidates.push((left, preferred_y));
    }
    // The whole bar stays on screen. A window manager that clamps a negative
    // position back onto the display would otherwise push the bar into the crop.
    candidates.into_iter().find_map(|(x, y)| outside_candidate(screen, region, size, x, y))
}

/// Thin monochrome strokes just outside the selection. Empty when the
/// selection is flush with the screen and a stroke would fall inside the crop.
#[cfg(any(target_os = "linux", test))]
pub fn outside_capture_strokes(screen: Rect, region: Rect, thickness: f64) -> Vec<Rect> {
    if !finite_positive(screen) || !finite_positive(region) || !thickness.is_finite() || thickness < 1.0 {
        return Vec::new();
    }
    let bands = [
        Rect::new(region.x, region.y - thickness, region.width, thickness),
        Rect::new(region.x, region.y + region.height, region.width, thickness),
        Rect::new(region.x - thickness, region.y, thickness, region.height),
        Rect::new(region.x + region.width, region.y, thickness, region.height),
    ];
    bands
        .into_iter()
        .map(|band| intersection(band, screen))
        .filter(|band| band.width >= 1.0 && band.height >= 1.0 && !intersects(*band, region))
        .collect()
}

/// A mapped outline window is usable only when it is still the requested thin
/// stroke and does not cross into the encoded rectangle.
///
/// GTK 3 gives an empty, non-resizable window a 200×200 natural size
/// (`NO_CONTENT_CHILD_NAT`). `set_default_size` cannot shrink the short side
/// below that, so a 2px band becomes an opaque block. That block overlaps the
/// crop and is encoded. A window manager can also clamp the block back onto
/// the display. Either result must hide that edge.
#[cfg(any(target_os = "linux", test))]
pub fn stroke_window_is_safe(requested: Rect, realized: Rect, region: Rect) -> bool {
    const TOLERANCE: f64 = 1.0;
    let finite = |rect: Rect| [rect.x, rect.y, rect.width, rect.height].iter().all(|value| value.is_finite());
    if !finite(requested) || !finite(realized) || !finite(region) {
        return false;
    }
    if requested.width < 1.0 || requested.height < 1.0 || realized.width < 1.0 || realized.height < 1.0 {
        return false;
    }
    let close = |left: f64, right: f64| (left - right).abs() <= TOLERANCE;
    close(realized.x, requested.x)
        && close(realized.y, requested.y)
        && realized.width <= requested.width + TOLERANCE
        && realized.height <= requested.height + TOLERANCE
        && realized.width + TOLERANCE >= requested.width
        && realized.height + TOLERANCE >= requested.height
        && !intersects(realized, region)
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxRecordingIndicator {
    /// Controls and/or an outline that sit outside the encoded rectangle.
    OnScreen { controls: bool, stroke: bool },
    /// A shell notification whose banner does not cover the selection.
    Notification,
    /// The selection covers every safe on-screen slot. Tray status remains.
    TrayOnly,
}

/// Decide which Linux recording indicator can be shown without encoding it.
/// `can_position` is false when the compositor ignores toplevel placement.
#[cfg(any(target_os = "linux", test))]
pub fn linux_recording_indicator(screen: Rect, region: Rect, can_position: bool) -> LinuxRecordingIndicator {
    if can_position {
        let controls = controls_frame_outside_capture(screen, region, (280.0, 52.0)).is_some();
        let stroke = !outside_capture_strokes(screen, region, 2.0).is_empty();
        if controls || stroke {
            return LinuxRecordingIndicator::OnScreen { controls, stroke };
        }
    }
    let band = Rect::new(screen.x, screen.y, screen.width, NOTIFICATION_BAND_HEIGHT.min(screen.height));
    if finite_positive(screen) && finite_positive(region) && !intersects(band, region) {
        LinuxRecordingIndicator::Notification
    } else {
        LinuxRecordingIndicator::TrayOnly
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCREEN: Rect = Rect {
        x: 0.0,
        y: 24.0,
        width: 1440.0,
        height: 812.0,
    };

    #[cfg(target_os = "macos")]
    #[test]
    fn mixed_dpi_macos_monitor_origins_do_not_overlap_logically() {
        let retina_primary = Rect::new(0.0, 0.0, 3024.0, 1964.0);
        let external = Rect::new(1512.0, 0.0, 1920.0, 1080.0);
        // The external center falls inside both physical rectangles.
        assert!(!monitor_contains_screen(external, 1.0, retina_primary, 2.0));
        assert!(monitor_contains_screen(external, 1.0, external, 1.0));
        let retina_left = Rect::new(-3024.0, -200.0, 3024.0, 1964.0);
        let logical_left = Rect::new(-1512.0, -100.0, 1512.0, 982.0);
        assert!(monitor_contains_screen(logical_left, 2.0, retina_left, 2.0));
        assert!(!monitor_contains_screen(logical_left, 2.0, external, 1.0));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn windows_monitor_matching_uses_the_physical_desktop() {
        let physical = Rect::new(3840.0, 0.0, 1920.0, 1080.0);
        let logical = Rect::new(2560.0, 0.0, 1280.0, 720.0);
        assert!(monitor_contains_screen(logical, 1.5, physical, 1.5));
        assert!(!monitor_contains_screen(
            logical,
            1.5,
            Rect::new(0.0, 0.0, 3840.0, 2160.0),
            2.0
        ));
    }

    #[test]
    fn expanding_tools_preserves_the_dragged_timer_row_and_stop_edge() {
        let top = Rect::new(240.0, 48.0, 320.0, 52.0);
        let bottom = Rect::new(240.0, 740.0, 320.0, 52.0);
        assert_eq!(resize_at_controls(SCREEN, top, (344.0, 144.0), None), ((216.0, 48.0), false));
        assert_eq!(resize_at_controls(SCREEN, bottom, (344.0, 144.0), None), ((216.0, 648.0), true));
        let open = Rect::new(216.0, 648.0, 344.0, 144.0);
        assert_eq!(resize_at_controls(SCREEN, open, (320.0, 52.0), Some(true)), ((240.0, 740.0), true));
    }

    #[test]
    fn dock_leaves_room_above_the_capture_for_the_timer_but_not_the_full_palette() {
        let work = Rect::new(0.0, 24.0, 1280.0, 711.0);
        let region = Rect::new(172.0, 130.0, 936.0, 540.0);
        let mut frame = controls_frame(work, region, (354.0, 52.0), None);
        assert_eq!(frame, Rect::new(754.0, 70.0, 354.0, 52.0));
        let direction = expand_controls_up(work, frame);
        for height in [123.0, 100.0, 52.0] {
            let size = (354.0, height);
            let (origin, up) = resize_at_controls(work, frame, size, Some(direction));
            frame = controls_frame(work, region, size, Some(origin));
            assert!(!up);
            assert_eq!(frame, Rect::new(754.0, 70.0, 354.0, height));
        }
    }

    #[test]
    fn a_palette_crossing_the_work_area_midpoint_keeps_the_timer_edge() {
        let start = Rect::new(240.0, 390.0, 354.0, 52.0);
        let (origin, up) = resize_at_controls(SCREEN, start, (354.0, 123.0), None);
        assert!(!up);
        let expanded = Rect::new(origin.0, origin.1, 354.0, 123.0);
        assert_eq!(resize_at_controls(SCREEN, expanded, (354.0, 100.0), Some(up)), (origin, false));
    }

    #[test]
    fn follows_small_selection_instead_of_display_corner() {
        assert_eq!(
            controls_frame(
                SCREEN,
                Rect::new(240.0, 200.0, 440.0, 220.0),
                (280.0, 52.0),
                None
            ),
            Rect::new(400.0, 428.0, 280.0, 52.0)
        );
    }

    #[test]
    fn moves_above_bottom_edge_and_beside_tall_selection() {
        let bottom = controls_frame(
            SCREEN,
            Rect::new(100.0, 700.0, 500.0, 120.0),
            (280.0, 52.0),
            None,
        );
        assert_eq!(bottom.y, 640.0);
        let tall = controls_frame(
            SCREEN,
            Rect::new(200.0, 0.0, 100.0, 900.0),
            (280.0, 52.0),
            None,
        );
        assert_eq!(tall.x, 308.0);
        assert!(tall.y + tall.height <= SCREEN.y + SCREEN.height - 8.0);
    }

    #[test]
    fn full_display_respects_reserved_desktop_areas() {
        let panel = controls_frame(
            SCREEN,
            Rect::new(0.0, 0.0, 1440.0, 900.0),
            (280.0, 52.0),
            None,
        );
        assert_eq!(panel, Rect::new(1152.0, 776.0, 280.0, 52.0));
    }

    #[test]
    fn every_edge_tiny_regions_and_negative_desktops_remain_reachable() {
        for origin in [(0.0, 0.0), (-1536.0, -864.0), (960.0, 0.0)] {
            let work = Rect::new(origin.0, origin.1, 960.0, 600.0);
            for width in [1.0, 16.0, 300.0, 959.0, 960.0] {
                for height in [1.0, 16.0, 599.0, 600.0] {
                    for x in [0.0, (960.0 - width) / 2.0, 960.0 - width] {
                        for y in [0.0, 600.0 - height] {
                            for panel_width in [220.0, 300.0, 480.0] {
                                let result = controls_frame(
                                    work,
                                    Rect::new(origin.0 + x, origin.1 + y, width, height),
                                    (panel_width, 52.0),
                                    None,
                                );
                                assert!(result.x >= work.x && result.y >= work.y);
                                assert!(result.x + result.width <= work.x + work.width);
                                assert!(result.y + result.height <= work.y + work.height);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn user_drag_is_preserved_but_clamped_after_content_or_monitor_change() {
        let region = Rect::new(0.0, 0.0, 1440.0, 900.0);
        assert_eq!(
            controls_frame(SCREEN, region, (350.0, 52.0), Some((200.0, 100.0))),
            Rect::new(200.0, 100.0, 350.0, 52.0)
        );
        assert_eq!(
            controls_frame(SCREEN, region, (350.0, 52.0), Some((2000.0, -200.0))),
            Rect::new(1082.0, 32.0, 350.0, 52.0)
        );
    }

    fn assert_outside(screen: Rect, region: Rect, panel: Rect) {
        let grown = Rect::new(region.x - 1.0, region.y - 1.0, region.width + 2.0, region.height + 2.0);
        assert!(!intersects(panel, grown), "panel {panel:?} overlaps {region:?}");
        let visible = intersection(panel, screen);
        assert!(visible.width + 0.01 >= MIN_VISIBLE_CONTROLS_WIDTH, "{visible:?}");
        assert!(visible.height + 0.01 >= MIN_VISIBLE_CONTROLS_HEIGHT, "{visible:?}");
    }

    #[test]
    fn linux_controls_follow_a_partial_region_without_entering_it() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let region = Rect::new(400.0, 300.0, 640.0, 400.0);
        let panel = controls_frame_outside_capture(screen, region, (280.0, 52.0)).unwrap();
        assert_eq!(panel, Rect::new(760.0, 708.0, 280.0, 52.0));
        assert_outside(screen, region, panel);
    }

    #[test]
    fn linux_controls_move_above_a_bottom_edge_selection() {
        let screen = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let region = Rect::new(100.0, 820.0, 500.0, 80.0);
        let panel = controls_frame_outside_capture(screen, region, (280.0, 52.0)).unwrap();
        assert_eq!(panel.y, 760.0);
        assert_outside(screen, region, panel);
    }

    #[test]
    fn linux_short_panel_strip_keeps_the_outline_and_omits_the_bar() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let region = Rect::new(0.0, 36.0, 1920.0, 1044.0);
        assert!(controls_frame_outside_capture(screen, region, (280.0, 52.0)).is_none());
        assert_eq!(
            linux_recording_indicator(screen, region, true),
            LinuxRecordingIndicator::OnScreen { controls: false, stroke: true }
        );
    }

    #[test]
    fn linux_full_display_has_no_safe_on_screen_indicator() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let region = screen;
        assert!(controls_frame_outside_capture(screen, region, (280.0, 52.0)).is_none());
        assert!(outside_capture_strokes(screen, region, 2.0).is_empty());
        assert_eq!(
            linux_recording_indicator(screen, region, true),
            LinuxRecordingIndicator::TrayOnly
        );
        assert_eq!(
            linux_recording_indicator(screen, region, false),
            LinuxRecordingIndicator::TrayOnly
        );
    }

    #[test]
    fn outside_strokes_surround_an_inset_region_and_skip_flush_edges() {
        let screen = Rect::new(0.0, 0.0, 800.0, 600.0);
        let region = Rect::new(0.0, 40.0, 500.0, 560.0);
        let strokes = outside_capture_strokes(screen, region, 2.0);
        assert_eq!(strokes.len(), 2, "{strokes:?}");
        for stroke in &strokes {
            assert!(!intersects(*stroke, region));
            assert_eq!(intersection(*stroke, screen), *stroke);
        }
        assert!(strokes.iter().any(|stroke| stroke.y == 38.0 && stroke.height == 2.0));
        assert!(strokes.iter().any(|stroke| stroke.x == 500.0 && stroke.width == 2.0));
    }

    #[test]
    fn wayland_uses_a_notification_only_when_the_top_band_is_not_recorded() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let lower = Rect::new(200.0, 400.0, 640.0, 300.0);
        assert_eq!(
            linux_recording_indicator(screen, lower, false),
            LinuxRecordingIndicator::Notification
        );
        let top = Rect::new(0.0, 0.0, 1920.0, 200.0);
        assert_eq!(
            linux_recording_indicator(screen, top, false),
            LinuxRecordingIndicator::TrayOnly
        );
        assert_eq!(
            linux_recording_indicator(screen, lower, true),
            LinuxRecordingIndicator::OnScreen { controls: true, stroke: true }
        );
    }

    #[test]
    fn outside_placement_never_encodes_the_controls_for_inset_regions() {
        let screen = Rect::new(-100.0, 20.0, 1600.0, 900.0);
        for width in [80.0, 400.0, 1590.0] {
            for height in [40.0, 200.0, 860.0] {
                for x in [0.0, 40.0, 1600.0 - width] {
                    for y in [0.0, 36.0, 900.0 - height] {
                        let region = Rect::new(screen.x + x, screen.y + y, width, height);
                        if let Some(panel) = controls_frame_outside_capture(screen, region, (280.0, 52.0)) {
                            assert_outside(screen, region, panel);
                        }
                        for stroke in outside_capture_strokes(screen, region, 2.0) {
                            assert!(!intersects(stroke, region));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn thin_outline_stays_clear_of_the_outside_timer() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let region = Rect::new(400.0, 300.0, 640.0, 400.0);
        let panel = controls_frame_outside_capture(screen, region, (280.0, 52.0)).unwrap();
        let strokes = outside_capture_strokes(screen, region, 2.0);
        assert_eq!(strokes.len(), 4, "{strokes:?}");
        for stroke in &strokes {
            assert!(!intersects(*stroke, panel), "{stroke:?} covers {panel:?}");
            assert!(stroke_window_is_safe(*stroke, *stroke, region));
            let inflated = if stroke.height <= stroke.width {
                Rect::new(stroke.x, stroke.y, stroke.width, 200.0)
            } else {
                Rect::new(stroke.x, stroke.y, 200.0, stroke.height)
            };
            assert!(!stroke_window_is_safe(*stroke, inflated, region), "{inflated:?}");
        }
    }

    #[test]
    fn gtk_inflated_outline_is_not_a_safe_stroke() {
        let region = Rect::new(400.0, 300.0, 640.0, 400.0);
        let top = Rect::new(400.0, 298.0, 640.0, 2.0);
        assert!(stroke_window_is_safe(top, top, region));
        // The short side of an empty non-resizable GTK window becomes 200px
        // and grows into the selection from the requested origin.
        assert!(!stroke_window_is_safe(top, Rect::new(400.0, 298.0, 640.0, 200.0), region));
        let side = Rect::new(1040.0, 300.0, 2.0, 400.0);
        assert!(stroke_window_is_safe(side, side, region));
        assert!(!stroke_window_is_safe(side, Rect::new(1040.0, 300.0, 200.0, 400.0), region));
        // Growing away from the crop is still not a thin stroke.
        let below = Rect::new(400.0, 700.0, 640.0, 2.0);
        assert!(!stroke_window_is_safe(below, Rect::new(400.0, 700.0, 640.0, 200.0), region));
        assert!(!stroke_window_is_safe(top, Rect::new(400.0, 300.0, 640.0, 2.0), region));
    }

    #[test]
    fn near_full_display_drops_edges_that_cannot_stay_thin() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1200.0);
        let region = Rect::new(0.0, 0.0, 1919.0, 1199.0);
        let strokes = outside_capture_strokes(screen, region, 2.0);
        assert_eq!(strokes.len(), 2, "{strokes:?}");
        for stroke in strokes {
            assert!(!intersects(stroke, region));
            assert!(stroke.width.min(stroke.height) <= 2.0, "{stroke:?}");
            let requested = Rect::new(
                stroke.x.round(),
                stroke.y.round(),
                stroke.width.round().max(1.0),
                stroke.height.round().max(1.0),
            );
            assert!(stroke_window_is_safe(requested, requested, region));
            let inflated = if requested.height <= requested.width {
                Rect::new(requested.x, requested.y, requested.width, 200.0)
            } else {
                Rect::new(requested.x, requested.y, 200.0, requested.height)
            };
            assert!(!stroke_window_is_safe(requested, inflated, region), "{inflated:?}");
        }
        let right = Rect::new(1919.0, 0.0, 1.0, 1199.0);
        let clamped = Rect::new(1720.0, 0.0, 200.0, 1199.0);
        assert!(intersects(clamped, region));
        assert!(!stroke_window_is_safe(right, clamped, region));
    }
}
