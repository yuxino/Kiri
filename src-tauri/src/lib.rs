// objc2-generated delegates mirror Objective-C selector names.
#![allow(non_snake_case)]
#![allow(non_camel_case_types)]
#![allow(non_upper_case_globals)]

mod capture;
mod commands;
mod batch_export;
mod core;
mod diagnostics;
mod support_info;
mod dock_settings;
mod startup_settings;
mod gif;
mod video_export;
mod video_export_failure;
mod video_project_commands;
#[cfg(target_os="macos")]
mod frame_core;
#[cfg(target_os="macos")]
mod preview_commands;
mod media_import;
mod microphone;
#[cfg(target_os = "macos")]
mod macos_media;
#[cfg(target_os = "linux")]
mod linux_media;
#[cfg(target_os = "linux")]
mod linux_audio;
#[cfg(target_os = "linux")]
mod linux_session;
mod qr;
mod qr_commands;
mod qr_controller;
mod ocr;
mod ocr_commands;
mod ocr_controller;
mod ocr_source;
mod screenshot_ocr;
mod platform;
mod protocol;
mod media_playback;
#[cfg(windows)]
mod media_source_windows;
mod record;
mod recording_annotations;
mod scroll_capture;
mod remote_ocr;
mod shortcut_settings;
mod capture_keys;
mod portal_shortcuts;
mod state;
mod thumbnail;
mod updates;
mod window_tasks;
mod windows_elevation;

use tauri::{Emitter, Manager};

use crate::state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // A relaunch helper never becomes a Kiri instance, so it must not reach
    // the single-instance plugin below.
    #[cfg(windows)]
    if windows_elevation::run_relaunch_helper() {
        return;
    }
    diagnostics::init();
    #[cfg(target_os = "linux")]
    linux_session::normalize_session_bus();
    log::info!(
        "[app] process starting version={} pid={} platform={}",
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        std::env::consts::OS
    );
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            log::info!(
                "[single-instance] reopen requested args={} cwd_present={}",
                args.len(),
                !cwd.is_empty()
            );
            if handle_desktop_action(app, &args) || startup_settings::has_autostart_arg(&args) { return; }
            if let Err(error) = show_library_window(app, "single-instance") {
                log::error!("[single-instance] library reopen failed: {error}");
            }
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    use tauri_plugin_global_shortcut::ShortcutState;
                    if scroll_capture::handle_escape(app, shortcut, event.state()) { return; }
                    let Some(bindings) = app.try_state::<shortcut_settings::ShortcutBindings>() else { return; };
                    if event.state() == ShortcutState::Released {
                        bindings.release(shortcut);
                        return;
                    }
                    let Some(action) = bindings.press(shortcut) else {
                        if bindings.press_editing_print_screen(shortcut) {
                            let _ = app.emit_to("library", "shortcut-recorded", serde_json::json!({
                                "shortcut": shortcut.to_string(),
                            }));
                        }
                        return;
                    };
                    if bindings.is_editing() {
                        // Keep all native registrations owned during editing. A
                        // registered action reports its key instead of running.
                        let _ = app.emit_to("library", "shortcut-recorded", serde_json::json!({
                            "shortcut": shortcut.to_string(), "action": action,
                        }));
                        return;
                    }
                    log::info!("[shortcut] pressed action={action:?}");
                    dispatch_shortcut_action(app, action, "shortcut");
                })
                .build(),
        )
        .manage(protocol::ProtocolStore::new())
        .register_asynchronous_uri_scheme_protocol("kiri", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let viewer = ctx.webview_label().to_owned();
            // WebKit starts custom-scheme tasks on the application thread on
            // macOS. Thumbnail decoding and media I/O must not block that
            // thread, especially while a native save panel is closing.
            std::mem::drop(tauri::async_runtime::spawn_blocking(move || {
                responder.respond(protocol::handle(&app, &viewer, &request));
            }));
        })
        .setup(|app| {
            log::info!("[app] setup beginning");
            let dock_visible = dock_settings::load(app.handle());
            app.manage(dock_settings::DockSettings::new(dock_visible));
            // Keep the regular-app default, or restore an explicit tray-only
            // preference before opening windows. Showing capture/auxiliary
            // windows never overrides this choice.
            #[cfg(target_os = "macos")]
            {
                app.set_activation_policy(if dock_visible {
                    tauri::ActivationPolicy::Regular
                } else {
                    tauri::ActivationPolicy::Accessory
                });
                // Tauri installs this icon itself in dev. Release builds also
                // set it at runtime so the Dock and bare --no-bundle binaries
                // cannot fall back to a stale or generic icon.
                #[cfg(not(debug_assertions))]
                install_macos_app_icon()?;
                log::info!("[app] Dock visibility = {dock_visible}");
            }
            let state = AppState::new(app.handle())?;
            let appearance = state::load_annotation_appearance(app.handle());
            *state.saved_annotation_appearance.lock().unwrap() = appearance;
            let options = state::load_recording_options(app.handle());
            *state.saved_recording_options.lock().unwrap() = options;
            app.manage(state);
            #[cfg(target_os = "linux")]
            app.manage(media_playback::MediaPlaybackServer::start(app.handle())?);
            app.manage(shortcut_settings::ShortcutBindings::new(
                shortcut_settings::load(app.handle()),
            ));
            let launch_args = std::env::args().collect::<Vec<_>>();
            if desktop_launch_opens_library(&launch_args)
                && !startup_settings::is_autostart_launch(&launch_args)
            {
                show_library_window(app.handle(), "startup").map_err(anyhow::Error::msg)?;
            }

            // A conflicting system-wide shortcut must not prevent Kiri from
            // opening. Settings surfaces the unavailable binding and lets the
            // user retry after releasing the conflict.
            shortcut_settings::register_all(app.handle());
            #[cfg(windows)]
            windows_elevation::start_foreground_watch(app.handle());
            portal_shortcuts::init(app.handle());
            // Linux tray registration depends on the session bus and desktop
            // watcher. A missing AppIndicator host must not prevent capture.
            #[cfg(target_os = "linux")]
            if let Err(error) = install_tray(app.handle()) {
                log::error!("[tray] install failed: {error}");
            }
            #[cfg(not(target_os = "linux"))]
            install_tray(app.handle())?;
            handle_desktop_action(app.handle(), &launch_args);
            log::info!("[app] setup complete");
            Ok(())
        })
        .on_window_event(|window, event| {
            // The library window hides instead of closing (single-instance
            // Dock/taskbar app); capture sessions close it programmatically.
            match event {
                tauri::WindowEvent::CloseRequested { .. } => {}
                tauri::WindowEvent::Moved(position) if window.label() == "scroll-capture" => {
                    log::debug!("[scroll] panel moved native_x={} native_y={}", position.x, position.y);
                }
                tauri::WindowEvent::Destroyed => {
                    #[cfg(target_os="macos")]
                    preview_commands::retire(window.label(), None);
                    log::info!("[window] destroyed label={}", window.label());
                    if let Some(state) = window.app_handle().try_state::<AppState>() {
                        let label = window.label();
                        state.qr_requests.clear(label);
                        state.editor_annotations.lock().unwrap().remove(label);
                        state.editor_save_destinations.lock().unwrap().remove(label);
                        state.editor_open_requests.lock().unwrap().remove(label);
                        let destroyed_overlay = {
                            let mut capture = state.capture.lock().unwrap();
                            capture.destroy_overlay(label)
                        };
                        if let Some((capture_id, ended_session)) = destroyed_overlay {
                            state.ocr_requests.clear_owner(
                                &crate::ocr_controller::OcrRequestOwner {
                                    label: label.to_string(),
                                    capture_id,
                                },
                            );
                            if let Some(session) = ended_session {
                                commands::teardown_cancelled_capture(
                                    window.app_handle(),
                                    session,
                                    false,
                                );
                            }
                        }
                    }
                    commands::finalize_confirmed_capture_after_overlay_destroyed(
                        window.app_handle(),
                        window.label(),
                    );
                }
                _ => {}
            }
            if window.label() == "library" {
                if let tauri::WindowEvent::Focused(focused) = event {
                    if let Some(bindings) = window.try_state::<shortcut_settings::ShortcutBindings>() {
                        bindings.set_library_focused(*focused);
                    }
                }
                // Closing hides the resident window, so React does not unmount.
                // Cancel approval on dismissal, but never on focus loss to the
                // desktop's own permission/configuration dialog.
                if matches!(event, tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed) {
                    portal_shortcuts::cancel_setup(window.app_handle());
                    if let Some(state) = window.try_state::<AppState>() {
                        state.ocr_requests.clear_owner(&ocr_controller::OcrRequestOwner::history());
                    }
                }
                if matches!(
                    event,
                    tauri::WindowEvent::Focused(false)
                        | tauri::WindowEvent::CloseRequested { .. }
                        | tauri::WindowEvent::Destroyed
                ) {
                    if let Some(bindings) = window.try_state::<shortcut_settings::ShortcutBindings>() {
                        bindings.set_library_focused(false);
                        shortcut_settings::sync_editing_capture(window.app_handle());
                    }
                }
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    log::info!("[window] library close requested; hiding resident window");
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            scroll_capture::start_scroll_capture,
            scroll_capture::scroll_capture_status,
            scroll_capture::move_scroll_capture_panel,
            scroll_capture::finish_scroll_capture,
            scroll_capture::cancel_scroll_capture,
            media_playback::get_media_playback_origin,
            commands::list_assets,
            commands::get_asset,
            commands::get_library_status,
            startup_settings::get_startup_settings,
            startup_settings::set_startup_enabled,
            startup_settings::open_system_startup_settings,
            windows_elevation::get_elevation_status,
            windows_elevation::relaunch_as_administrator,
            dock_settings::get_dock_visibility,
            dock_settings::set_dock_visibility,
            commands::get_asset_availability,
            commands::choose_library_location,
            commands::locate_library,
            commands::restore_default_library,
            commands::retry_library,
            commands::reveal_library,
            commands::restore_missing_asset,
            commands::remove_missing_asset,
            commands::list_pending_recordings,
            commands::get_recording_save_jobs,
            commands::retry_pending_recordings,
            commands::set_favorite,
            commands::move_to_trash,
            commands::restore_asset,
            commands::permanently_delete,
            commands::empty_trash,
            commands::batch_move_to_trash,
            commands::batch_restore,
            commands::batch_permanently_delete,
            commands::batch_set_favorite,
            batch_export::export_selected_assets,
            commands::copy_asset,
            commands::copy_asset_file,
            commands::open_asset,
            commands::pin_asset,
            commands::close_all_pins,
            commands::save_pinned_asset_as,
            commands::open_editor,
            commands::take_editor_open_request,
            commands::reveal_asset,
            commands::convert_to_gif,
            commands::cancel_gif_conversion,
            commands::get_gif_conversion_states,
            commands::get_gif_quality,
            commands::set_gif_quality,
            commands::get_capture_keys,
            commands::set_capture_keys,
            commands::export_video_copy,
            commands::cancel_video_export,
            #[cfg(target_os="macos")]
            preview_commands::open_video_preview,
            #[cfg(target_os="macos")]
            preview_commands::read_preview_frame,
            #[cfg(target_os="macos")]
            preview_commands::cancel_preview_frame,
            #[cfg(target_os="macos")]
            preview_commands::close_video_preview,
            video_project_commands::load_video_project,
            video_project_commands::save_video_project,
            commands::import_media,
            commands::paste_clipboard_image,
            commands::start_capture,
            commands::sync_capture_mode,
            commands::authorize_screenshot,
            commands::cancel_capture,
            commands::prepare_capture_annotation,
            commands::confirm_capture,
            commands::save_file_dialog,
            commands::get_asset_annotation_project,
            commands::prepare_asset_annotation,
            commands::update_asset,
            commands::retry_editor_copy,
            commands::rename_asset,
            commands::edit_asset_tag,
            commands::edit_asset_tags,
            qr_commands::scan_qr,
            qr_commands::cancel_qr,
            qr_commands::qr_action,
            qr_commands::list_qr_favorites,
            qr_commands::qr_favorite_action,
            screenshot_ocr::get_screenshot_ocr_enabled,
            screenshot_ocr::set_screenshot_ocr_enabled,
            ocr_commands::list_ocr_records,
            ocr_commands::update_ocr_history_text,
            ocr_commands::prepare_ocr_history_request,
            ocr_commands::recognize_ocr_history_request,
            ocr_commands::cancel_ocr_history_request,
            ocr_commands::recognize_asset_local,
            ocr_commands::copy_history_text,
            ocr_commands::get_ocr_provider_settings,
            ocr_commands::save_ocr_provider_profile,
            ocr_commands::delete_ocr_provider_profile,
            ocr_commands::set_active_ocr_engine,
            ocr_commands::prepare_ocr_request,
            ocr_commands::recognize_prepared_ocr_local,
            ocr_commands::recognize_prepared_ocr_remote,
            ocr_commands::cancel_prepared_ocr,
            commands::open_library,
            commands::copy_support_info,
            commands::open_support_folder,
            updates::open_project_page,
            commands::copy_text,
            commands::copy_capture_color,
            commands::start_recording_flow,
            commands::recording_countdown_ready,
            commands::get_recording_state,
            recording_annotations::get_recording_ink,
            recording_annotations::recording_ink_ready,
            recording_annotations::set_recording_ink,
            recording_annotations::report_recording_ink,
            commands::position_recording_controls,
            commands::cancel_recording_flow,
            commands::begin_recording,
            commands::pause_recording,
            commands::resume_recording,
            commands::stop_recording,
            commands::show_confirm_dialog,
            commands::mic_supported,
            microphone::devices::list_microphone_devices,
            microphone::microphone_check,
            microphone::stop_microphone_check,
            commands::platform_capabilities,
            commands::log_frontend_error,
            commands::get_locale,
            commands::get_language,
            commands::set_language,
            portal_shortcuts::get_portal_shortcuts,
            portal_shortcuts::update_portal_shortcuts,
            portal_shortcuts::cancel_portal_shortcut_setup,
            commands::get_shortcut_status,
            commands::retry_shortcut,
            commands::set_capture_shortcut,
            commands::set_capture_shortcut_editing,
            commands::get_shortcut_settings,
            commands::set_action_shortcut,
            commands::reset_action_shortcut,
            commands::retry_action_shortcut,
            commands::set_shortcut_editing,
            commands::open_settings,
            commands::quit_app,
            commands::get_recording_options,
            commands::set_recording_options,
            commands::get_annotation_appearance,
            commands::set_annotation_appearance,
            updates::open_release_page,
            updates::download_app_update,
            updates::install_app_update,
            updates::is_portable_build,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if matches!(&event, tauri::RunEvent::Exit) {
                #[cfg(target_os = "linux")]
                if let Some(server) = app.try_state::<media_playback::MediaPlaybackServer>() {
                    server.stop();
                }
                #[cfg(target_os = "macos")]
                preview_commands::retire_all();
                log::info!("[app] process exiting");
            }
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                // A system login event can target an already-running app.
                // Only its explicit login-item marker suppresses presentation;
                // ordinary Dock clicks still bring the library back.
                if startup_settings::is_autostart_launch(&[]) { return; }
                if let Err(error) = show_library_window(app, "dock-reopen") {
                    log::error!("[app] Dock reopen failed: {error}");
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}

fn show_library_window(app: &tauri::AppHandle, reason: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        // Tray/single-instance callbacks must return before WebView2 creation.
        let app = app.clone();
        let reason = reason.to_string();
        crate::window_tasks::dispatch(move || {
            if let Err(error) = show_library_window_inner(&app, &reason) {
                log::error!("[window] library open failed: {error}");
            }
        })
    }
    #[cfg(not(windows))]
    show_library_window_inner(app, reason)
}

fn show_library_window_inner(app: &tauri::AppHandle, reason: &str) -> Result<(), String> {
    let window = match app.get_webview_window("library") {
        Some(window) => window,
        None => {
            log::warn!("[window] library missing; recreating reason={reason}");
            tauri::WebviewWindowBuilder::new(
                app,
                "library",
                tauri::WebviewUrl::App("index.html?window=library".into()),
            )
            .title("kiri")
            .inner_size(960.0, 640.0)
            .min_inner_size(820.0, 540.0)
            .center()
            .resizable(true)
            .build()
            .map_err(|error| format!("library window could not be recreated: {error}"))?
        }
    };
    #[cfg(debug_assertions)]
    window
        .set_title("Kiri (dev)")
        .map_err(|error| format!("library window title could not be set: {error}"))?;
    window
        .show()
        .map_err(|error| format!("library window could not be shown: {error}"))?;
    window
        .unminimize()
        .map_err(|error| format!("library window could not be restored: {error}"))?;
    window
        .set_focus()
        .map_err(|error| format!("library window could not be focused: {error}"))?;
    log::info!("[window] library visible reason={reason}");
    Ok(())
}

#[cfg(all(target_os = "macos", not(debug_assertions)))]
fn install_macos_app_icon() -> std::io::Result<()> {
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    // The app bundle still carries the full multi-resolution ICNS. The bare
    // release binary only needs a crisp 256 px Dock image at runtime, so avoid
    // embedding the much larger ICNS a second time here.
    const APP_ICON: &[u8] = include_bytes!("../icons/128x128@2x.png");
    let main_thread = MainThreadMarker::new()
        .ok_or_else(|| std::io::Error::other("app icon must be installed on the main thread"))?;
    let data = NSData::with_bytes(APP_ICON);
    let icon = NSImage::initWithData(NSImage::alloc(), &data)
        .ok_or_else(|| std::io::Error::other("embedded app icon is invalid"))?;
    let application = NSApplication::sharedApplication(main_thread);
    unsafe { application.setApplicationIconImage(Some(&icon)) };
    Ok(())
}

/// Installs the global click monitor for the click ripple. The monitor uses
/// NSEvent.addGlobalMonitorForEventsMatchingMask, which requires the Input
/// Monitoring permission — so it is installed ON DEMAND (only while
/// recording with "highlight clicks" enabled) instead of at every launch,
/// which would make macOS prompt for the permission on each start.
pub fn ensure_click_monitor(app: &tauri::AppHandle) -> tauri::Result<()> {
    {
        let state = app.state::<AppState>();
        if state.click_monitor.lock().unwrap().is_some() {
            return Ok(());
        }
    }
    #[cfg(target_os = "macos")]
    let main_height = {
        use objc2_core_graphics::{CGDisplayBounds, CGMainDisplayID};
        // Use the fixed Core Graphics main display, not NSScreen.mainScreen:
        // the latter follows the key window and changes when a fullscreen app
        // owns a secondary display.
        let bounds = CGDisplayBounds(CGMainDisplayID());
        bounds.origin.y + bounds.size.height
    };
    let handle = app.clone();
    let callback: std::sync::Arc<dyn Fn(f64, f64) + Send + Sync> =
        std::sync::Arc::new(move |x, y| {
            #[cfg(target_os = "macos")]
            let y = main_height - y;
            // Read the active recording configuration.
            let (active, region, frame, scale) = {
                let state = handle.state::<AppState>();
                let recording = state.recording.lock().unwrap();
                let config = recording.configuration.as_ref();
                (
                    recording.is_recording
                        && !recording.ink.suppress_click(x, y)
                        && config.map(|c| c.options.highlights_clicks).unwrap_or(false),
                    config.map(|c| c.region),
                    config.map(|c| c.screen_frame),
                    config.map(|c| c.backing_scale),
                )
            };
            if !active {
                return;
            }
            let (region, frame, scale) = match (region, frame, scale) {
                (Some(r), Some(f), Some(s)) => (r, f, s),
                _ => return,
            };
            // Platform callbacks deliver platform-native global coordinates:
            // macOS Quartz bottom-left points; Windows/Linux physical pixels.
            #[cfg(target_os = "macos")]
            let (gx, gy) = (x, y);
            #[cfg(any(windows, target_os = "linux"))]
            let (gx, gy) = (x / scale, y / scale);
            #[cfg(target_os = "macos")]
            let _ = scale;
            let payload = serde_json::json!({
                "x": gx - frame.x - region.x,
                "y": gy - frame.y - region.y,
            });
            let _ = handle.emit("ripple-click", payload);
        });
    let monitor = platform::start_click_monitor(callback).map_err(tauri::Error::Anyhow)?;
    let state = app.state::<AppState>();
    *state.click_monitor.lock().unwrap() = Some(monitor);
    Ok(())
}

/// Installs the global key monitor for the keystroke overlay. Like the click
/// monitor it is installed ON DEMAND (only while recording with keystrokes
/// enabled) and needs the same macOS Input Monitoring permission.
///
/// Event contract with the overlay window (`index.html?window=keys`): event
/// `keys-press`, payload `{ "combo": "<keycap label>" }`. It is emitted only
/// while a recording is actively capturing, for the first key-down of a
/// non-modifier key, and never for Kiri's own recording shortcuts. The label
/// is formatted here and exists only for the overlay: it is never logged or
/// written anywhere.
pub fn ensure_key_monitor(app: &tauri::AppHandle) -> tauri::Result<()> {
    use crate::core::key_combo::{format_key_combo, KeyPlatform, KeyStroke};
    {
        let state = app.state::<AppState>();
        if state.key_monitor.lock().unwrap().is_some() {
            return Ok(());
        }
    }
    let handle = app.clone();
    let callback: std::sync::Arc<dyn Fn(KeyStroke) + Send + Sync> =
        std::sync::Arc::new(move |stroke| {
            let active = {
                let state = handle.state::<AppState>();
                let recording = state.recording.lock().unwrap();
                recording.is_recording
                    && recording
                        .configuration
                        .as_ref()
                        .map(|configuration| configuration.options.shows_keystrokes)
                        .unwrap_or(false)
            };
            if !active || is_recording_control_shortcut(&handle, &stroke) {
                return;
            }
            let combo = format_key_combo(&stroke, KeyPlatform::current());
            let _ = handle.emit_to("keys", "keys-press", serde_json::json!({ "combo": combo }));
        });
    let monitor = platform::start_key_monitor(callback).map_err(tauri::Error::Anyhow)?;
    let state = app.state::<AppState>();
    *state.key_monitor.lock().unwrap() = Some(monitor);
    Ok(())
}

/// Kiri's own recording controls must stay out of the exported video, so the
/// keys that control recording or annotations stay out of the overlay.
fn is_recording_control_shortcut(app: &tauri::AppHandle, stroke: &crate::core::key_combo::KeyStroke) -> bool {
    app.state::<shortcut_settings::ShortcutBindings>()
        .matches_recording_control(|key| stroke.matches_shortcut(key))
}

/// Explicit local commands use the same guarded action dispatch as native
/// shortcuts. This also permits desktop automation without synthesizing keys.
fn handle_desktop_action(app: &tauri::AppHandle, args: &[String]) -> bool {
    if let Some(action) = desktop_scroll_action(args) {
        match action {
            DesktopScrollAction::Cancel => {
                if let Err(error) = scroll_capture::cancel_active(app) {
                    log::warn!("[desktop-command] scrolling cancel failed: {error}");
                }
            }
            DesktopScrollAction::Finish => {
                // Capture session ownership now, before scheduling the future.
                // A delayed command must never finish a replacement session.
                let finish = scroll_capture::finish_active(app.clone());
                std::mem::drop(tauri::async_runtime::spawn(async move {
                    match finish.await {
                        Ok(()) => log::info!("[desktop-command] scrolling capture saved"),
                        Err(error) => log::warn!("[desktop-command] scrolling finish failed: {error}"),
                    }
                }));
            }
        }
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        if args.iter().any(|value| value == "--stop-recording") {
            linux_recording_action(app, true);
            return true;
        }
        if args.iter().any(|value| value == "--toggle-recording-pause") {
            linux_recording_action(app, false);
            return true;
        }
    }
    if let Some(action) = desktop_shortcut_action(args) {
        dispatch_shortcut_action(app, action, "desktop-command");
        true
    } else {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DesktopScrollAction {
    Finish,
    Cancel,
}

fn desktop_scroll_action(args: &[String]) -> Option<DesktopScrollAction> {
    // Cancellation wins when conflicting control flags are supplied together.
    [
        ("--cancel-scroll-capture", DesktopScrollAction::Cancel),
        ("--finish-scroll-capture", DesktopScrollAction::Finish),
    ]
    .into_iter()
    .find_map(|(flag, action)| args.iter().any(|argument| argument == flag).then_some(action))
}

fn desktop_launch_opens_library(args: &[String]) -> bool {
    !startup_settings::has_autostart_arg(args)
        && desktop_scroll_action(args).is_none()
        && !matches!(
            desktop_shortcut_action(args),
            Some(
                shortcut_settings::ShortcutAction::Capture
                    | shortcut_settings::ShortcutAction::Record
                    | shortcut_settings::ShortcutAction::Ocr
            )
        )
}

fn desktop_shortcut_action(args: &[String]) -> Option<shortcut_settings::ShortcutAction> {
    use shortcut_settings::ShortcutAction;
    [("--capture", ShortcutAction::Capture), ("--record", ShortcutAction::Record),
        ("--ocr", ShortcutAction::Ocr), ("--library", ShortcutAction::Library)]
        .into_iter().find_map(|(flag, action)| args.iter().any(|argument| argument == flag).then_some(action))
}

#[cfg(target_os = "linux")]
fn linux_recording_action(app: &tauri::AppHandle, stop: bool) {
    let epoch = app.state::<shortcut_settings::ShortcutBindings>().recording_epoch();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (session_id, paused) = {
            let state = app.state::<AppState>();
            let recording = state.recording.lock().unwrap();
            if app.state::<shortcut_settings::ShortcutBindings>().recording_epoch() != epoch
                || !recording.shortcuts_active() || recording.is_transitioning { return; }
            (recording.session_id, recording.is_paused)
        };
        let action = if stop {
            shortcut_settings::ShortcutAction::RecordingStop
        } else {
            shortcut_settings::ShortcutAction::RecordingPauseResume
        };
        let result = commands::perform_recording_shortcut(app.clone(), session_id, action, paused).await;
        if let Err(error) = result {
            state::emit_error(&app, error, None);
        }
    });
}

/// Menu-bar (macOS) / tray (Windows) icon with Capture, Open Library, and Quit.
/// The library window and global shortcut remain the primary entry points.
const MAIN_TRAY_ID: &str = "main-tray";

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum TrayRecordingPhase {
    Idle,
    Recording,
    Paused,
}

fn tray_menu_entries(language: &str) -> [(&'static str, &'static str); 3] {
    let (open_label, capture_label, quit_label) = tray_labels(language);
    [
        ("open-library", open_label),
        ("capture", capture_label),
        ("quit", quit_label),
    ]
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_tray_recording_labels(language: &str) -> (&'static str, &'static str, &'static str) {
    match language {
        "zh-Hans" | "zh-CN" => ("正在录屏", "暂停 / 继续录屏", "停止录屏"),
        "ja" => ("録画中", "録画を一時停止 / 再開", "録画を停止"),
        "zh-Hant" => ("正在錄影", "暫停 / 繼續錄影", "停止錄影"),
        "de" => ("Aufnahme läuft", "Aufnahme pausieren / fortsetzen", "Aufnahme beenden"),
        "ko" => ("녹화 중", "녹화 일시 정지 / 재개", "녹화 중지"),
        "fr" => (
            "Enregistrement en cours",
            "Suspendre / reprendre l’enregistrement",
            "Arrêter l’enregistrement",
        ),
        "ru" => ("Идёт запись", "Пауза / продолжить запись", "Остановить запись"),
        "es" => ("Grabando", "Pausar / reanudar grabación", "Detener grabación"),
        "pt-BR" => ("Gravando", "Pausar / retomar gravação", "Parar gravação"),
        "it" => ("Registrazione in corso", "Pausa / Riprendi registrazione", "Interrompi registrazione"),
        "th" => ("กำลังบันทึก", "หยุดชั่วคราว / บันทึกต่อ", "หยุดบันทึก"),
        "vi" => ("Đang ghi hình", "Tạm dừng / Tiếp tục ghi hình", "Dừng ghi hình"),
        "id" => ("Sedang merekam", "Jeda / Lanjutkan Rekaman", "Hentikan Rekaman"),
        "tr" => ("Kaydediliyor", "Kaydı Duraklat / Sürdür", "Kaydı Durdur"),
        "pl" => ("Nagrywanie", "Wstrzymaj / Wznów nagrywanie", "Zatrzymaj nagrywanie"),
        "nl" => ("Opname bezig", "Opname pauzeren / hervatten", "Opname stoppen"),
        "uk" => ("Триває запис", "Призупинити / Відновити запис", "Зупинити запис"),
        "ar" => ("جارٍ التسجيل", "إيقاف التسجيل مؤقتًا أو استئنافه", "إيقاف التسجيل"),
        _ => ("Recording", "Pause / Resume Recording", "Stop Recording"),
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_tray_paused_label(language: &str) -> &'static str {
    match language {
        "zh-Hans" | "zh-CN" => "录屏已暂停",
        "ja" => "録画を一時停止中",
        "zh-Hant" => "錄影已暫停",
        "de" => "Aufnahme pausiert",
        "ko" => "녹화 일시 정지",
        "fr" => "Enregistrement en pause",
        "ru" => "Запись на паузе",
        "es" => "Grabación en pausa",
        "pt-BR" => "Gravação pausada",
        "it" => "Registrazione in pausa",
        "th" => "หยุดบันทึกชั่วคราว",
        "vi" => "Đã tạm dừng ghi hình",
        "id" => "Rekaman dijeda",
        "tr" => "Kayıt duraklatıldı",
        "pl" => "Nagrywanie wstrzymane",
        "nl" => "Opname gepauzeerd",
        "uk" => "Запис призупинено",
        "ar" => "أُوقف التسجيل مؤقتًا",
        _ => "Recording paused",
    }
}

/// Hover text for an active recording.
///
/// Linux AppIndicator does not display this. tray-icon 0.24 implements
/// `set_tooltip` as a no-op, and the desktop hover text stays the desktop
/// entry name (`Name=kiri`). The icon badge and menu are the tray status.
/// Do not copy this string onto the indicator label: that is not a tooltip,
/// and common GNOME trays hide it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn tray_tooltip(language: &str, phase: TrayRecordingPhase, elapsed: &str) -> String {
    let (recording, _, _) = linux_tray_recording_labels(language);
    match phase {
        TrayRecordingPhase::Idle => "Kiri".to_owned(),
        TrayRecordingPhase::Recording => format!("{recording} · {elapsed}"),
        TrayRecordingPhase::Paused => format!("{} · {elapsed}", linux_tray_paused_label(language)),
    }
}

fn build_tray_menu(
    app: &tauri::AppHandle,
    language: &str,
    phase: TrayRecordingPhase,
) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem};

    let [(open_id, open_label), (capture_id, capture_label), (quit_id, quit_label)] =
        tray_menu_entries(language);
    let open_library = MenuItem::with_id(app, open_id, open_label, true, None::<&str>)?;
    let capture = MenuItem::with_id(app, capture_id, capture_label, true, None::<&str>)?;
    let pin_clipboard = MenuItem::with_id(
        app,
        "pin-clipboard",
        pin_clipboard_tray_label(language),
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, quit_id, quit_label, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open_library, &capture, &pin_clipboard, &quit])?;
    #[cfg(target_os = "linux")]
    if phase != TrayRecordingPhase::Idle {
        let (recording_label, pause_label, stop_label) = linux_tray_recording_labels(language);
        let status = if phase == TrayRecordingPhase::Paused {
            linux_tray_paused_label(language)
        } else {
            recording_label
        };
        menu.insert(&MenuItem::with_id(app, "recording-status", status, false, None::<&str>)?, 0)?;
        menu.insert(&MenuItem::with_id(app, "pause-recording", pause_label, true, None::<&str>)?, 4)?;
        menu.insert(&MenuItem::with_id(app, "stop-recording", stop_label, true, None::<&str>)?, 5)?;
    }
    #[cfg(not(target_os = "linux"))]
    let _ = phase;
    #[cfg(windows)]
    if !crate::windows_elevation::is_elevated() {
        // Windows only: the explicit, UAC-gated way to make shortcuts work
        // over elevated windows. Hidden once Kiri already runs elevated.
        menu.insert(
            &MenuItem::with_id(
                app,
                "relaunch-elevated",
                windows_tray_relaunch_label(language),
                true,
                None::<&str>,
            )?,
            3,
        )?;
    }
    Ok(menu)
}

pub(crate) fn refresh_tray_menu(app: &tauri::AppHandle, language: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let (phase, elapsed) = {
            let view = tray_recording_view();
            let mut view = view.lock().unwrap();
            view.language = language.to_owned();
            (view.phase, view.elapsed.clone())
        };
        return apply_linux_tray(app, language, phase, &elapsed, true);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let tray = app
            .tray_by_id(MAIN_TRAY_ID)
            .ok_or_else(|| "The Kiri tray icon is unavailable.".to_string())?;
        let menu = build_tray_menu(app, language, TrayRecordingPhase::Idle)
            .map_err(|error| error.to_string())?;
        tray.set_menu(Some(menu)).map_err(|error| error.to_string())
    }
}

#[cfg(target_os = "linux")]
struct TrayRecordingView {
    phase: TrayRecordingPhase,
    elapsed: String,
    language: String,
    tooltip: String,
}

#[cfg(target_os = "linux")]
fn tray_recording_view() -> &'static std::sync::Mutex<TrayRecordingView> {
    static VIEW: std::sync::OnceLock<std::sync::Mutex<TrayRecordingView>> = std::sync::OnceLock::new();
    VIEW.get_or_init(|| {
        std::sync::Mutex::new(TrayRecordingView {
            phase: TrayRecordingPhase::Idle,
            elapsed: "00:00".to_owned(),
            language: String::new(),
            tooltip: "Kiri".to_owned(),
        })
    })
}

#[cfg(target_os = "linux")]
pub(crate) fn sync_linux_recording_tray(app: &tauri::AppHandle, flow: &state::RecordingFlow) {
    let phase = if flow.is_finalizing {
        TrayRecordingPhase::Idle
    } else if flow.is_paused {
        TrayRecordingPhase::Paused
    } else if flow.is_recording {
        TrayRecordingPhase::Recording
    } else {
        TrayRecordingPhase::Idle
    };
    let elapsed = state::recording_state(flow).elapsed_label;
    let selected = state::load_language(app);
    let language = if selected.is_empty() {
        commands::get_locale()
    } else {
        selected
    };
    let _ = apply_linux_tray(app, &language, phase, &elapsed, false);
}

#[cfg(target_os = "linux")]
fn apply_linux_tray(
    app: &tauri::AppHandle,
    language: &str,
    phase: TrayRecordingPhase,
    elapsed: &str,
    force_menu: bool,
) -> Result<(), String> {
    let tooltip = tray_tooltip(language, phase, elapsed);
    let (phase_changed, tooltip_changed) = {
        let mut view = tray_recording_view().lock().unwrap();
        let phase_changed = force_menu || view.phase != phase || view.language != language;
        let tooltip_changed = view.tooltip != tooltip;
        view.phase = phase;
        view.elapsed = elapsed.to_owned();
        view.language = language.to_owned();
        view.tooltip = tooltip.clone();
        (phase_changed, tooltip_changed)
    };
    if !phase_changed && !tooltip_changed {
        return Ok(());
    }
    let Some(tray) = app.tray_by_id(MAIN_TRAY_ID) else {
        return Ok(());
    };
    if tooltip_changed {
        // Ignored on Linux. See `tray_tooltip`.
        let _ = tray.set_tooltip(Some(tooltip));
    }
    if phase_changed {
        let menu = build_tray_menu(app, language, phase).map_err(|error| error.to_string())?;
        tray.set_menu(Some(menu)).map_err(|error| error.to_string())?;
        if let Some(icon) = tray_icon(phase != TrayRecordingPhase::Idle) {
            let _ = tray.set_icon(Some(icon));
        }
    }
    Ok(())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn paint_recording_badge(rgba: &mut [u8], width: u32, height: u32) {
    if width == 0 || height == 0 {
        return;
    }
    let radius = (width.min(height) / 5).max(4);
    let cx = width.saturating_sub(radius + 2);
    let cy = height.saturating_sub(radius + 2);
    let radius = radius as i32;
    for y in cy.saturating_sub(radius as u32)..=cy.saturating_add(radius as u32).min(height - 1) {
        for x in cx.saturating_sub(radius as u32)..=cx.saturating_add(radius as u32).min(width - 1) {
            let dx = x as i32 - cx as i32;
            let dy = y as i32 - cy as i32;
            if dx * dx + dy * dy <= radius * radius {
                let index = ((y * width + x) * 4) as usize;
                if let Some(pixel) = rgba.get_mut(index..index + 4) {
                    pixel.copy_from_slice(&[200, 62, 54, 255]);
                }
            }
        }
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn tray_icon(active: bool) -> Option<tauri::image::Image<'static>> {
    fn pixels(active: bool) -> Option<(Vec<u8>, u32, u32)> {
        let bytes = if cfg!(target_os = "macos") {
            include_bytes!("../icons/tray-viewfinder.png").as_slice()
        } else {
            include_bytes!("../icons/128x128.png").as_slice()
        };
        let image = image::load_from_memory(bytes).ok()?.into_rgba8();
        let (width, height) = image.dimensions();
        let mut rgba = image.into_raw();
        if active {
            paint_recording_badge(&mut rgba, width, height);
        }
        Some((rgba, width, height))
    }
    let (rgba, width, height) = pixels(active)?;
    Some(tauri::image::Image::new_owned(rgba, width, height))
}

fn install_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::tray::TrayIconBuilder;

    // Follow the same persisted preference and OS-locale fallback as the
    // frontend. Explorer-launched Windows apps normally have no LANG/LC_ALL,
    // so environment variables cannot represent the user's display language.
    let selected_language = state::load_language(app);
    let language = if selected_language.is_empty() {
        commands::get_locale()
    } else {
        selected_language
    };
    let menu = build_tray_menu(app, &language, TrayRecordingPhase::Idle)?;

    // macOS tints the monochrome template for either menu-bar appearance.
    // Windows uses the same character artwork as the application icon.
    // Keep a high-resolution source for Explorer's DPI-scaled tray rendering.
    let icon = {
        #[cfg(target_os = "macos")]
        let bytes = include_bytes!("../icons/tray-viewfinder.png");
        #[cfg(not(target_os = "macos"))]
        let bytes = include_bytes!("../icons/128x128.png");
        tauri::image::Image::from_bytes(bytes).ok()
    };
    let mut builder = TrayIconBuilder::with_id(MAIN_TRAY_ID)
        .menu(&menu)
        .tooltip("Kiri")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open-library" => {
                if let Err(error) = show_library_window(app, "tray") {
                    log::error!("[tray] library open failed: {error}");
                }
            }
            "capture" => {
                schedule_capture_start(app, "tray");
            }
            "pin-clipboard" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = commands::pin_clipboard_image(handle.clone()).await {
                        crate::state::emit_notice(
                            &handle,
                            error.into(),
                            "exclamationmark.triangle".into(),
                        );
                    }
                });
            }
            #[cfg(target_os = "linux")]
            "pause-recording" => linux_recording_action(app, false),
            #[cfg(target_os = "linux")]
            "stop-recording" => linux_recording_action(app, true),
            #[cfg(windows)]
            "relaunch-elevated" => {
                if let Err(error) = crate::windows_elevation::relaunch(app) {
                    log::warn!("[tray] elevated relaunch failed: {error}");
                    crate::state::emit_error(app, error.clone(), None);
                    crate::state::emit_notice(app, error, "exclamationmark.triangle".into());
                }
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        });
    #[cfg(windows)]
    {
        // Keep right-click menus, but a completed left click opens the panel.
        // Use the existing serial presenter so tray callbacks never wait on WebView2.
        builder = builder.show_menu_on_left_click(false).on_tray_icon_event(|tray, event| {
            if tray_click_opens_library(&event) {
                if let Err(error) = show_library_window(tray.app_handle(), "tray-left-click") {
                    log::error!("[tray] library open failed: {error}");
                }
            }
        });
    }
    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(true);
    }
    if let Some(icon) = icon {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
}

#[cfg(any(windows, test))]
fn tray_click_opens_library(event: &tauri::tray::TrayIconEvent) -> bool {
    matches!(event, tauri::tray::TrayIconEvent::Click {
        button: tauri::tray::MouseButton::Left,
        button_state: tauri::tray::MouseButtonState::Up, ..
    })
}

fn schedule_capture_start(app: &tauri::AppHandle, source: &'static str) {
    schedule_capture_mode(app, source, state::CaptureMode::Screenshot);
}

fn dispatch_shortcut_action(app: &tauri::AppHandle, action: shortcut_settings::ShortcutAction, source: &'static str) {
    use shortcut_settings::ShortcutAction;
    match action {
        ShortcutAction::Capture => schedule_capture_start(app, source),
        ShortcutAction::Record => schedule_capture_mode(app, source, state::CaptureMode::Record),
        ShortcutAction::Ocr => schedule_capture_mode(app, source, state::CaptureMode::Ocr),
        ShortcutAction::RecordingPauseResume | ShortcutAction::RecordingStop
        | ShortcutAction::RecordingDraw | ShortcutAction::RecordingClear => {
            let epoch = app.state::<shortcut_settings::ShortcutBindings>().recording_epoch();
            let app = app.clone();
            std::mem::drop(tauri::async_runtime::spawn(async move {
                let (session_id, paused) = {
                    let state = app.state::<AppState>();
                    let recording = state.recording.lock().unwrap();
                    let bindings = app.state::<shortcut_settings::ShortcutBindings>();
                    if bindings.recording_epoch() != epoch || !recording.shortcuts_active()
                        || recording.is_transitioning {
                        return;
                    }
                    (recording.session_id, recording.is_paused)
                };
                let result = commands::perform_recording_shortcut(app, session_id, action, paused).await;
                if let Err(error) = result {
                    log::warn!("[{source}] recording shortcut failed: {error}");
                }
            }));
        }
        ShortcutAction::Library => {
            // Leave the native shortcut registration callback before presenting
            // a window, which may run frontend code that queries registration.
            let target = app.clone();
            if let Err(error) = app.run_on_main_thread(move || {
                if let Err(error) = show_library_window(&target, source) {
                    log::warn!("[{source}] library open failed: {error}");
                }
            }) { log::warn!("[{source}] could not schedule library open: {error}"); }
        }
    }
}

fn schedule_capture_mode(app: &tauri::AppHandle, source: &'static str, mode: state::CaptureMode) {
    if scroll_capture::show_if_active(app) { return; }
    let Some(state) = app.try_state::<AppState>() else {
        log::warn!("[{source}] capture start ignored before app state was ready");
        return;
    };
    let Some(permit) = state.capture_schedule.try_begin() else {
        log::debug!("[{source}] capture start coalesced with pending request");
        return;
    };

    let handle = app.clone();

    #[cfg(windows)]
    {
        // Desktop capture and WebView2 controller creation must not occupy the
        // Tauri event-loop thread. A slow frame otherwise looks like an app
        // hang, and a second controller can wait for a COM callback that needs
        // the main STA to keep pumping messages.
        if let Err(error) = spawn_capture_start(move || {
            // Keep the owned permit for the entire invocation. Drop
            // reopens scheduling on every success and failure path.
            let _permit = permit;
            if let Err(error) = commands::start_capture_with_mode(handle, mode) {
                log::warn!("[{source}] capture start returned: {error}");
            }
        }) {
            log::warn!("[{source}] could not spawn capture start: {error}");
        }
    }

    #[cfg(target_os = "linux")]
    {
        // Portal screenshot waits off the GTK thread so the app stays responsive.
        // Overlay creation must return to the main thread: tao panics if a GTK
        // window request runs against an unrealized GdkWindow.
        if let Err(error) = spawn_capture_start(move || {
            let _permit = permit;
            if let Err(error) = commands::start_linux_capture_from_shortcut(handle.clone(), mode) {
                log::warn!("[{source}] capture start returned: {error}");
                let target = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    // CLI capture failures need a visible destination even on
                    // desktops without a tray extension. Do not expose a Kiri
                    // window in an unrelated recording already in progress.
                    let active = target.state::<AppState>().recording.lock().unwrap().configuration.is_some();
                    if !active {
                        let _ = show_library_window(&target, "capture-error");
                        state::emit_error(&target, error.clone(), None);
                        state::emit_notice(&target, error, "exclamationmark.triangle".into());
                    }
                });
            }
        }) {
            log::warn!("[{source}] could not spawn capture start: {error}");
        }
    }

    #[cfg(target_os = "macos")]
    {
        let trigger = handle.clone();
        if let Err(error) = trigger.run_on_main_thread(move || {
            // Keep the owned permit for the entire queued invocation. Drop
            // reopens scheduling on every exit path.
            let _permit = permit;
            if let Err(error) = commands::start_capture_with_mode(handle, mode) {
                log::warn!("[{source}] capture start returned: {error}");
            }
        }) {
            // If scheduling fails, Tauri drops the closure and its permit
            // before returning, so a future request remains eligible.
            log::warn!("[{source}] could not schedule capture start: {error}");
        }
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn spawn_capture_start<F>(task: F) -> std::io::Result<std::thread::JoinHandle<()>>
where
    F: FnOnce() + Send + 'static,
{
    std::thread::Builder::new()
        .name("kiri-capture-start".into())
        .spawn(task)
}

fn pin_clipboard_tray_label(language: &str) -> &'static str {
    match language {
        "zh-Hans" => "贴剪贴板图片",
        "zh-Hant" => "貼上剪貼簿圖片",
        "ja" => "クリップボード画像をピン留め",
        "de" => "Bild aus Zwischenablage anheften",
        "ko" => "클립보드 이미지 고정",
        "fr" => "Épingler l’image du presse-papiers",
        "ru" => "Закрепить изображение из буфера",
        "es" => "Fijar imagen del portapapeles",
        "pt-BR" => "Fixar imagem da área de transferência",
        "it" => "Fissa immagine dagli appunti",
        "th" => "ปักหมุดภาพจากคลิปบอร์ด",
        "vi" => "Ghim ảnh từ bảng nhớ tạm",
        "id" => "Sematkan gambar papan klip",
        "tr" => "Panodaki Görseli Sabitle",
        "pl" => "Przypnij obraz ze schowka",
        "nl" => "Klembordafbeelding vastzetten",
        "uk" => "Закріпити зображення з буфера",
        "ar" => "تثبيت الصورة من الحافظة",
        _ => "Pin Clipboard Image",
    }
}

fn tray_labels(language: &str) -> (&'static str, &'static str, &'static str) {
    match language {
        "zh-Hans" => ("打开素材库", "截图 / 录屏", "退出 Kiri"),
        "ja" => ("ライブラリを開く", "キャプチャ", "Kiri を終了"),
        "zh-Hant" => ("開啟素材庫", "截圖 / 錄影", "結束 Kiri"),
        "de" => ("Bibliothek öffnen", "Aufnehmen", "Kiri beenden"),
        "ko" => ("라이브러리 열기", "캡처", "Kiri 종료"),
        "fr" => ("Ouvrir la bibliothèque", "Capturer", "Quitter Kiri"),
        "ru" => ("Открыть библиотеку", "Захват", "Выйти из Kiri"),
        "es" => ("Abrir biblioteca", "Capturar", "Salir de Kiri"),
        "pt-BR" => ("Abrir biblioteca", "Capturar", "Sair do Kiri"),
        "it" => ("Apri libreria", "Acquisisci", "Esci da Kiri"),
        "th" => ("เปิดคลัง", "จับภาพ", "ออกจาก Kiri"),
        "vi" => ("Mở thư viện", "Chụp màn hình", "Thoát Kiri"),
        "id" => ("Buka Pustaka", "Tangkap", "Keluar dari Kiri"),
        "tr" => ("Kitaplığı Aç", "Yakala", "Kiri'den Çık"),
        "pl" => ("Otwórz bibliotekę", "Przechwyć", "Zakończ Kiri"),
        "nl" => ("Bibliotheek openen", "Vastleggen", "Kiri afsluiten"),
        "uk" => ("Відкрити бібліотеку", "Захопити", "Вийти з Kiri"),
        "ar" => ("فتح المكتبة", "التقاط", "إنهاء Kiri"),
        _ => ("Open Library", "Capture", "Quit Kiri"),
    }
}

/// Tray label for the Windows-only relaunch action. The frontend parity test
/// checks it against the complete application dictionaries.
#[cfg(windows)]
fn windows_tray_relaunch_label(language: &str) -> &'static str {
    match language {
        "zh-Hans" => "以管理员身份重新启动",
        "zh-Hant" => "以系統管理員身分重新啟動",
        "ja" => "管理者として再起動",
        "de" => "Als Administrator neu starten",
        "ko" => "관리자 권한으로 다시 시작",
        "fr" => "Relancer en tant qu’administrateur",
        "ru" => "Перезапустить от имени администратора",
        "es" => "Reiniciar como administrador",
        "pt-BR" => "Reiniciar como administrador",
        "it" => "Riavvia come amministratore",
        "th" => "เปิดใหม่ในฐานะผู้ดูแลระบบ",
        "vi" => "Khởi chạy lại với quyền quản trị",
        "id" => "Jalankan Ulang sebagai Administrator",
        "tr" => "Yönetici Olarak Yeniden Başlat",
        "pl" => "Uruchom ponownie jako administrator",
        "nl" => "Opnieuw starten als beheerder",
        "uk" => "Перезапустити від імені адміністратора",
        "ar" => "إعادة التشغيل كمسؤول",
        _ => "Relaunch as Administrator",
    }
}

#[cfg(test)]
mod tests {
    use super::{tray_labels, tray_menu_entries};

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn capture_start_uses_its_named_background_thread() {
        let caller = std::thread::current().id();
        let (sender, receiver) = std::sync::mpsc::channel();
        let worker = super::spawn_capture_start(move || {
            sender
                .send((
                    std::thread::current().id(),
                    std::thread::current().name().map(str::to_owned),
                ))
                .unwrap();
        })
        .unwrap();

        let (worker_id, worker_name) = receiver.recv().unwrap();
        worker.join().unwrap();
        assert_ne!(worker_id, caller);
        assert_eq!(worker_name.as_deref(), Some("kiri-capture-start"));
    }

    #[test]
    fn only_a_completed_left_tray_click_opens_the_panel() {
        use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            for button_state in [MouseButtonState::Up, MouseButtonState::Down] {
                let event = TrayIconEvent::Click {
                    id: "main".into(), position: tauri::PhysicalPosition::new(0.0, 0.0),
                    rect: tauri::Rect {
                        position: tauri::PhysicalPosition::new(0, 0).into(),
                        size: tauri::PhysicalSize::new(24, 24).into(),
                    }, button, button_state,
                };
                assert_eq!(super::tray_click_opens_library(&event),
                    button == MouseButton::Left && button_state == MouseButtonState::Up);
            }
        }
        assert!(!super::tray_click_opens_library(&TrayIconEvent::Enter {
            id: "main".into(), position: tauri::PhysicalPosition::new(0.0, 0.0),
            rect: tauri::Rect { position: tauri::PhysicalPosition::new(0, 0).into(),
                size: tauri::PhysicalSize::new(24, 24).into() },
        }));
    }

    #[test]
    fn tray_labels_cover_supported_languages_and_default_to_english() {
        let english = tray_labels("en");
        let english_rec = super::linux_tray_recording_labels("en");
        let english_paused = super::linux_tray_paused_label("en");
        assert_eq!(english, ("Open Library", "Capture", "Quit Kiri"));
        assert_eq!(
            tray_labels("zh-Hans"),
            ("打开素材库", "截图 / 录屏", "退出 Kiri")
        );
        assert_eq!(
            tray_labels("ja"),
            ("ライブラリを開く", "キャプチャ", "Kiri を終了")
        );
        assert_eq!(tray_labels("unknown"), english);
        for language in crate::core::locale::LANGUAGES {
            let labels = tray_labels(language);
            let rec = super::linux_tray_recording_labels(language);
            let paused = super::linux_tray_paused_label(language);
            assert!(!labels.0.is_empty() && !labels.1.is_empty() && !labels.2.is_empty(), "{language}");
            assert!(!rec.0.is_empty() && !rec.1.is_empty() && !rec.2.is_empty(), "{language}");
            assert!(!paused.is_empty(), "{language}");
            assert_ne!(rec.0, paused, "{language}");
            if language != "en" {
                assert_ne!(labels.0, english.0, "{language}");
                assert_ne!(labels.1, english.1, "{language}");
                assert_ne!(labels.2, english.2, "{language}");
                assert_ne!(rec.0, english_rec.0, "{language}");
                assert_ne!(rec.1, english_rec.1, "{language}");
                assert_ne!(rec.2, english_rec.2, "{language}");
                assert_ne!(paused, english_paused, "{language}");
            }
        }
    }

    #[test]
    fn desktop_commands_dispatch_only_explicit_supported_actions() {
        use crate::shortcut_settings::ShortcutAction;
        for (flag, action) in [("--capture", ShortcutAction::Capture), ("--record", ShortcutAction::Record),
            ("--ocr", ShortcutAction::Ocr), ("--library", ShortcutAction::Library)] {
            assert_eq!(super::desktop_shortcut_action(&["kiri".into(), flag.into()]), Some(action));
        }
        assert_eq!(super::desktop_shortcut_action(&["kiri".into(), "--unknown".into()]), None);
        assert_eq!(super::desktop_shortcut_action(&["kiri".into(), "notes--record".into()]), None);
    }

    #[test]
    fn scrolling_desktop_commands_are_exact_and_cancel_wins_conflicting_flags() {
        use super::DesktopScrollAction::{Cancel, Finish};
        for (flag, action) in [
            ("--finish-scroll-capture", Finish),
            ("--cancel-scroll-capture", Cancel),
        ] {
            assert_eq!(super::desktop_scroll_action(&["kiri".into(), flag.into()]), Some(action));
            for argument in [format!("notes{flag}"), format!("{flag}=true"), format!("{flag}.txt")] {
                assert_eq!(super::desktop_scroll_action(&["kiri".into(), argument]), None);
            }
        }
        for flags in [
            ["--finish-scroll-capture", "--cancel-scroll-capture"],
            ["--cancel-scroll-capture", "--finish-scroll-capture"],
        ] {
            assert_eq!(super::desktop_scroll_action(&flags.map(String::from)), Some(Cancel));
        }
        assert_eq!(super::desktop_scroll_action(&["kiri".into(), "--capture".into()]), None);
    }

    #[test]
    fn desktop_controls_and_capture_launch_without_opening_library() {
        for flag in ["--autostart", "--finish-scroll-capture", "--cancel-scroll-capture", "--capture", "--record", "--ocr"] {
            assert!(!super::desktop_launch_opens_library(&["kiri".into(), flag.into()]));
        }
        assert!(!super::desktop_launch_opens_library(&[
            "kiri".into(), "--library".into(), "--finish-scroll-capture".into(),
        ]));
        assert!(super::desktop_launch_opens_library(&["kiri".into()]));
        assert!(super::desktop_launch_opens_library(&["kiri".into(), "--library".into()]));
        assert!(super::desktop_launch_opens_library(&["kiri".into(), "--unknown".into()]));
    }

    #[test]
    fn tray_tooltip_names_an_active_recording_and_idle_stays_neutral() {
        assert_eq!(super::tray_tooltip("en", super::TrayRecordingPhase::Idle, "00:01"), "Kiri");
        assert_eq!(
            super::tray_tooltip("en", super::TrayRecordingPhase::Recording, "00:01"),
            "Recording · 00:01"
        );
        assert_eq!(
            super::tray_tooltip("zh-Hans", super::TrayRecordingPhase::Paused, "01:02"),
            "录屏已暂停 · 01:02"
        );
        assert_ne!(
            super::linux_tray_recording_labels("en").0,
            super::linux_tray_paused_label("en")
        );
    }

    #[test]
    fn recording_badge_paints_a_visible_mark_without_changing_the_icon_size() {
        let mut rgba = vec![0u8; 16 * 16 * 4];
        super::paint_recording_badge(&mut rgba, 16, 16);
        assert_eq!(rgba.len(), 16 * 16 * 4);
        assert!(rgba.chunks(4).any(|pixel| pixel == [200, 62, 54, 255]));
        let untouched = (0usize * 16 + 0) * 4;
        assert_eq!(&rgba[untouched..untouched + 4], &[0, 0, 0, 0]);
    }

    #[test]
    fn tray_language_switch_keeps_action_ids_and_replaces_every_label() {
        let english = tray_menu_entries("en");
        let chinese = tray_menu_entries("zh-Hans");
        let japanese = tray_menu_entries("ja");
        assert_eq!(english.map(|(id, _)| id), chinese.map(|(id, _)| id));
        assert_eq!(english.map(|(id, _)| id), japanese.map(|(id, _)| id));
        for index in 0..english.len() {
            assert_ne!(english[index].1, chinese[index].1);
            assert_ne!(english[index].1, japanese[index].1);
        }
        assert_ne!(
            super::pin_clipboard_tray_label("en"),
            super::pin_clipboard_tray_label("zh-Hans")
        );
        assert_ne!(
            super::pin_clipboard_tray_label("en"),
            super::pin_clipboard_tray_label("ja")
        );
    }
}

#[cfg(test)]
mod invariants_tests;
