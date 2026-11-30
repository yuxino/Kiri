use super::*;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
use x11rb::wrapper::ConnectionExt as _;

#[test]
fn x11_overlay_uses_gtk_device_scale_without_changing_native_identity() {
    let mut display = CapturedDisplay {
        png_data: Arc::from([]),
        pixel_width: 1920,
        pixel_height: 1080,
        screen_frame: Rect::new(-1280.0, 80.0, 1280.0, 720.0),
        backing_scale: 1.5,
        display_id: 42,
        window_rects: vec![Rect::new(200.0, 100.0, 400.0, 300.0)],
        display_identity: Some(DisplayIdentity {
            device_name: "DP-2".into(),
            physical_x: -1920,
            physical_y: 120,
            physical_width: 1920,
            physical_height: 1080,
            scale_factor: 1.5,
        }),
    };
    let identity = display.display_identity.clone();
    let hint = LinuxMonitorHint {
        pixel_x: -1920.0,
        pixel_y: 120.0,
        pixel_width: 1920.0,
        pixel_height: 1080.0,
        scale: 2.0,
    };
    apply_x11_overlay_geometry(&mut display, &[hint]).unwrap();
    assert_eq!(display.screen_frame, Rect::new(-960.0, 60.0, 960.0, 540.0));
    assert_eq!(display.window_rects, [Rect::new(150.0, 75.0, 300.0, 225.0)]);
    assert_eq!(display.backing_scale, 2.0);
    assert_eq!(display.display_identity, identity);
    let frame = display.screen_frame;
    assert!(apply_x11_overlay_geometry(&mut display, &[]).is_err());
    assert!(apply_x11_overlay_geometry(&mut display, &[hint, hint]).is_err());
    assert_eq!(display.screen_frame, frame);
}

#[test]
#[ignore = "Requires a private Xvfb server and KIRI_X11_TEST_DPI; changes its root properties/pointer"]
fn x11_native_capture_uses_physical_pointer() {
    let dpi: u32 = std::env::var("KIRI_X11_TEST_DPI")
        .expect("Run only on a private Xvfb server with KIRI_X11_TEST_DPI=96,144,192")
        .parse()
        .unwrap();
    assert!([96, 144, 192].contains(&dpi));
    let (connection, screen_index) = x11rb::connect(None).unwrap();
    let root = connection.setup().roots[screen_index].root;
    connection
        .change_property8(
            PropMode::REPLACE,
            root,
            AtomEnum::RESOURCE_MANAGER,
            AtomEnum::STRING,
            format!("Xft.dpi:\t{dpi}\n").as_bytes(),
        )
        .unwrap()
        .check()
        .unwrap();
    let bounds = randr_monitor_bounds(&connection, root).unwrap();
    assert_eq!(
        bounds.len(),
        1,
        "This test requires one isolated Xvfb output"
    );
    let bounds = &bounds[0];
    let x = bounds.x + (bounds.width * 3 / 4) as i32;
    let y = bounds.y + (bounds.height * 3 / 4) as i32;
    connection
        .warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, x as i16, y as i16)
        .unwrap()
        .check()
        .unwrap();
    let pointer = connection.query_pointer(root).unwrap().reply().unwrap();
    assert_eq!(
        (i32::from(pointer.root_x), i32::from(pointer.root_y)),
        (x, y)
    );

    // Diagnostic evidence for the exact old production expression. Do not
    // require a dependency bug to persist after a future xcap upgrade.
    eprintln!(
        "Xft.dpi={dpi}, raw pointer=({x},{y}), original from_point result={:?}",
        xcap::Monitor::from_point(x, y).map(|monitor| monitor.id())
    );
    let mut display = capture_x11_display().expect("capture at the raw physical pointer");
    assert_eq!(display.display_id, bounds.outputs[0]);
    assert_eq!(display.pixel_width, i64::from(bounds.width));
    assert_eq!(display.pixel_height, i64::from(bounds.height));
    let image = image::load_from_memory(&display.png_data).unwrap();
    assert_eq!(image.width(), bounds.width);
    assert_eq!(image.height(), bounds.height);
    let identity = display.display_identity.clone().unwrap();
    assert_eq!(identity.physical_x, bounds.x);
    assert_eq!(identity.physical_y, bounds.y);
    assert_eq!(identity.physical_width, bounds.width);
    assert_eq!(identity.physical_height, bounds.height);
    assert_eq!(identity.scale_factor, f64::from(dpi) / 96.0);

    let gtk_scale = if dpi == 192 { 2.0 } else { 1.0 };
    let hint = LinuxMonitorHint {
        pixel_x: f64::from(bounds.x),
        pixel_y: f64::from(bounds.y),
        pixel_width: f64::from(bounds.width),
        pixel_height: f64::from(bounds.height),
        scale: gtk_scale,
    };
    apply_x11_overlay_geometry(&mut display, &[hint]).unwrap();
    assert_eq!(display.backing_scale, gtk_scale);
    assert_eq!(
        display.screen_frame.width,
        f64::from(bounds.width) / gtk_scale
    );
    assert_eq!(
        display.screen_frame.height,
        f64::from(bounds.height) / gtk_scale
    );
    assert_eq!(display.display_identity.as_ref(), Some(&identity));
    assert!(apply_x11_overlay_geometry(&mut display, &[]).is_err());
    assert!(apply_x11_overlay_geometry(&mut display, &[hint, hint]).is_err());
    eprintln!("physical PNG and identity verified; GTK canvas scale={gtk_scale}");
}
