//! Linux recording feedback that must not be encoded.
//!
//! Capture is cropped to the selection, and the portal cannot exclude a Kiri
//! window. Positioned controls and the outline are shown only where that crop
//! cannot see them. A shell notification is used when the compositor will not
//! honor placement and the notification band is outside the selection.
//!
//! An empty non-resizable GTK window has a 200px natural size on each axis.
//! Outline edges therefore carry an explicit size request and are withdrawn
//! when the mapped window is thicker than the stroke or overlaps the crop.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;

use gtk::prelude::*;
use zbus::zvariant::Value;

use crate::core::geometry::Rect;
use crate::core::recording_controls::{stroke_window_is_safe, LinuxRecordingIndicator};

static NOTICE_ARMED: AtomicBool = AtomicBool::new(false);
static NOTICE_ID: AtomicU32 = AtomicU32::new(0);
static OUTLINE_GENERATION: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static OUTLINE: RefCell<Vec<gtk::Window>> = RefCell::new(Vec::new());
}

pub fn window_positions_are_applied() -> bool {
    if !gtk::is_initialized() || !gtk::is_initialized_main_thread() {
        return !super::linux::is_wayland_session();
    }
    gtk::gdk::Display::default()
        .map(|display| display.backend() != gtk::gdk::Backend::Wayland)
        .unwrap_or(!super::linux::is_wayland_session())
}

/// Summary and body for the shell notification in every supported UI language.
pub fn recording_notice_text(language: &str, paused: bool) -> (&'static str, &'static str) {
    match (language, paused) {
        ("zh-Hans" | "zh-CN", false) => (
            "正在录屏",
            "可从托盘菜单或录屏快捷键暂停、停止。",
        ),
        ("zh-Hans" | "zh-CN", true) => (
            "录屏已暂停",
            "可从托盘菜单或录屏快捷键继续、停止。",
        ),
        ("zh-Hant", false) => (
            "正在錄影",
            "可從托盤選單或錄影快捷鍵暫停、停止。",
        ),
        ("zh-Hant", true) => (
            "錄影已暫停",
            "可從托盤選單或錄影快捷鍵繼續、停止。",
        ),
        ("ja", false) => (
            "録画中",
            "トレイメニューまたは録画ショートカットで一時停止、停止できます。",
        ),
        ("ja", true) => (
            "録画を一時停止中",
            "トレイメニューまたは録画ショートカットで再開、停止できます。",
        ),
        ("de", false) => (
            "Aufnahme läuft",
            "Im Tray-Menü oder mit den Aufnahme-Kurzbefehlen pausieren oder beenden.",
        ),
        ("de", true) => (
            "Aufnahme pausiert",
            "Im Tray-Menü oder mit den Aufnahme-Kurzbefehlen fortsetzen oder beenden.",
        ),
        ("ko", false) => (
            "녹화 중",
            "트레이 메뉴나 녹화 단축키로 일시 정지하거나 중지하세요.",
        ),
        ("ko", true) => (
            "녹화 일시 정지",
            "트레이 메뉴나 녹화 단축키로 재개하거나 중지하세요.",
        ),
        ("fr", false) => (
            "Enregistrement en cours",
            "Suspendez ou arrêtez depuis le menu de la zone de notification ou les raccourcis.",
        ),
        ("fr", true) => (
            "Enregistrement en pause",
            "Reprenez ou arrêtez depuis le menu de la zone de notification ou les raccourcis.",
        ),
        ("ru", false) => (
            "Идёт запись",
            "Пауза и остановка — в меню трея или сочетаниями клавиш записи.",
        ),
        ("ru", true) => (
            "Запись на паузе",
            "Продолжение и остановка — в меню трея или сочетаниями клавиш записи.",
        ),
        ("es", false) => (
            "Grabando",
            "Pausa o detén la grabación desde el menú de la bandeja o con los atajos de grabación.",
        ),
        ("es", true) => (
            "Grabación en pausa",
            "Reanuda o detén la grabación desde el menú de la bandeja o con los atajos de grabación.",
        ),
        ("pt-BR", false) => (
            "Gravando",
            "Pause ou pare pelo menu da bandeja ou pelos atalhos de gravação.",
        ),
        ("pt-BR", true) => (
            "Gravação pausada",
            "Retome ou pare pelo menu da bandeja ou pelos atalhos de gravação.",
        ),
        ("it", false) => (
            "Registrazione in corso",
            "Metti in pausa o interrompi dal menu della barra di sistema o con le scorciatoie di registrazione.",
        ),
        ("it", true) => (
            "Registrazione in pausa",
            "Riprendi o interrompi dal menu della barra di sistema o con le scorciatoie di registrazione.",
        ),
        ("th", false) => (
            "กำลังบันทึก",
            "หยุดชั่วคราวหรือหยุดได้จากเมนูถาดระบบหรือปุ่มลัดการบันทึก",
        ),
        ("th", true) => (
            "หยุดบันทึกชั่วคราว",
            "บันทึกต่อหรือหยุดได้จากเมนูถาดระบบหรือปุ่มลัดการบันทึก",
        ),
        ("vi", false) => (
            "Đang ghi hình",
            "Tạm dừng hoặc dừng từ menu khay hệ thống hoặc phím tắt ghi hình.",
        ),
        ("vi", true) => (
            "Đã tạm dừng ghi hình",
            "Tiếp tục hoặc dừng từ menu khay hệ thống hoặc phím tắt ghi hình.",
        ),
        ("id", false) => (
            "Sedang merekam",
            "Jeda atau hentikan dari menu baki sistem atau pintasan perekaman.",
        ),
        ("id", true) => (
            "Rekaman dijeda",
            "Lanjutkan atau hentikan dari menu baki sistem atau pintasan perekaman.",
        ),
        ("tr", false) => (
            "Kaydediliyor",
            "Sistem tepsisi menüsünden veya kayıt kısayollarıyla duraklatın ya da durdurun.",
        ),
        ("tr", true) => (
            "Kayıt duraklatıldı",
            "Sistem tepsisi menüsünden veya kayıt kısayollarıyla sürdürün ya da durdurun.",
        ),
        ("pl", false) => (
            "Nagrywanie",
            "Wstrzymaj lub zatrzymaj z menu zasobnika albo skrótami nagrywania.",
        ),
        ("pl", true) => (
            "Nagrywanie wstrzymane",
            "Wznów lub zatrzymaj z menu zasobnika albo skrótami nagrywania.",
        ),
        ("nl", false) => (
            "Opname bezig",
            "Pauzeer of stop via het systeemvakmenu of de opnamesneltoetsen.",
        ),
        ("nl", true) => (
            "Opname gepauzeerd",
            "Hervat of stop via het systeemvakmenu of de opnamesneltoetsen.",
        ),
        ("uk", false) => (
            "Триває запис",
            "Призупиніть або зупиніть запис із меню трею чи комбінаціями клавіш запису.",
        ),
        ("uk", true) => (
            "Запис призупинено",
            "Відновіть або зупиніть запис із меню трею чи комбінаціями клавіш запису.",
        ),
        ("ar", false) => (
            "جارٍ التسجيل",
            "يمكنك إيقاف التسجيل مؤقتًا أو إنهاؤه من قائمة أيقونة Kiri أو باختصارات التسجيل.",
        ),
        ("ar", true) => (
            "أُوقف التسجيل مؤقتًا",
            "يمكنك استئناف التسجيل أو إنهاؤه من قائمة أيقونة Kiri أو باختصارات التسجيل.",
        ),
        (_, false) => (
            "Recording",
            "Pause or stop from the tray menu or the recording shortcuts.",
        ),
        (_, true) => (
            "Recording paused",
            "Resume or stop from the tray menu or the recording shortcuts.",
        ),
    }
}

pub fn arm_recording_feedback(plan: LinuxRecordingIndicator) {
    NOTICE_ARMED.store(
        matches!(plan, LinuxRecordingIndicator::Notification),
        Ordering::Release,
    );
}

pub fn disarm_recording_feedback() {
    NOTICE_ARMED.store(false, Ordering::Release);
    withdraw_recording_notice();
    dismiss_recording_outline();
}

pub fn refresh_armed_notice(language: &str, paused: bool) {
    if !NOTICE_ARMED.load(Ordering::Acquire) {
        withdraw_recording_notice();
        return;
    }
    let (summary, body) = recording_notice_text(language, paused);
    publish_recording_notice(summary.to_owned(), body.to_owned());
}

pub fn show_recording_outline(region: Rect, strokes: &[Rect]) -> anyhow::Result<()> {
    if !gtk::is_initialized_main_thread() {
        anyhow::bail!("The recording outline must be shown on the GTK main thread.");
    }
    clear_outline_windows();
    if strokes.is_empty() {
        return Ok(());
    }
    let generation = OUTLINE_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let mut created: Vec<(gtk::Window, Rect)> = Vec::with_capacity(strokes.len());
    for stroke in strokes {
        let width = stroke.width.round().max(1.0) as i32;
        let height = stroke.height.round().max(1.0) as i32;
        let x = stroke.x.round() as i32;
        let y = stroke.y.round() as i32;
        let window = match outline_window(x, y, width, height) {
            Ok(window) => window,
            Err(error) => {
                for (window, _) in created {
                    window.hide();
                }
                return Err(error);
            }
        };
        let requested = Rect::new(x as f64, y as f64, width as f64, height as f64);
        created.push((window, requested));
    }
    if let Some(display) = gtk::gdk::Display::default() {
        display.sync();
    }
    if OUTLINE_GENERATION.load(Ordering::Acquire) != generation {
        for (window, _) in created {
            window.hide();
        }
        return Ok(());
    }
    let mut kept = Vec::new();
    let mut hidden = 0usize;
    for (window, requested) in created {
        let safe = realized_outline_rect(&window)
            .is_some_and(|realized| stroke_window_is_safe(requested, realized, region));
        if safe {
            kept.push(window);
        } else {
            hidden += 1;
            window.hide();
        }
    }
    if hidden > 0 {
        log::warn!(
            "recording outline hid {hidden} edge(s) that could not stay a thin stroke outside the selection"
        );
    }
    OUTLINE.with(|slot| *slot.borrow_mut() = kept);
    Ok(())
}

fn outline_window(x: i32, y: i32, width: i32, height: i32) -> anyhow::Result<gtk::Window> {
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_decorated(false);
    // Non-resizable empty windows take GTK's 200px natural size. The size
    // request below is what keeps the short side at the stroke thickness.
    window.set_resizable(false);
    window.set_accept_focus(false);
    window.set_can_focus(false);
    window.set_focus_on_map(false);
    window.set_skip_taskbar_hint(true);
    window.set_skip_pager_hint(true);
    window.set_keep_above(true);
    window.set_deletable(false);
    window.set_border_width(0);
    window.set_type_hint(gtk::gdk::WindowTypeHint::Notification);
    let style = gtk::CssProvider::new();
    style
        .load_from_data(
            b"window, window.background, drawingarea {
                background-color: #111111;
                min-width: 1px;
                min-height: 1px;
                border: none;
                box-shadow: none;
                margin: 0;
                padding: 0;
            }",
        )
        .map_err(|error| anyhow::anyhow!("Could not style the recording outline: {error}"))?;
    window
        .style_context()
        .add_provider(&style, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    let mark = gtk::DrawingArea::new();
    mark.set_size_request(width, height);
    mark.style_context()
        .add_provider(&style, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    window.add(&mark);
    window.set_size_request(width, height);
    window.set_default_size(width, height);
    // Realize before map so the window manager never applies a minimum size
    // or clamps a short edge back into the selection.
    window.realize();
    if let Some(native) = window.window() {
        native.set_override_redirect(true);
    }
    window.move_(x, y);
    window.resize(width, height);
    window.show_all();
    window.move_(x, y);
    window.resize(width, height);
    if let Some(native) = window.window() {
        native.set_pass_through(true);
        native.raise();
    }
    Ok(window)
}

fn realized_outline_rect(window: &gtk::Window) -> Option<Rect> {
    let native = window.window()?;
    // gdk_window_get_origin returns FALSE when the window is not viewable.
    let (ok, x, y) = native.origin();
    let width = native.width();
    let height = native.height();
    if ok == 0 || width <= 0 || height <= 0 {
        return None;
    }
    Some(Rect::new(x as f64, y as f64, width as f64, height as f64))
}

pub fn dismiss_recording_outline() {
    let generation = OUTLINE_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    if !gtk::is_initialized() {
        return;
    }
    if gtk::is_initialized_main_thread() {
        clear_outline_windows();
        return;
    }
    gtk::glib::idle_add_once(move || {
        if OUTLINE_GENERATION.load(Ordering::Acquire) == generation {
            clear_outline_windows();
        }
    });
}

fn clear_outline_windows() {
    OUTLINE.with(|slot| {
        for window in slot.borrow_mut().drain(..) {
            window.hide();
        }
    });
    if let Some(display) = gtk::gdk::Display::default() {
        display.sync();
    }
}

fn publish_recording_notice(summary: String, body: String) {
    let _ = tauri::async_runtime::spawn(async move {
        if let Err(error) = send_notice(&summary, &body).await {
            log::warn!("recording notice unavailable: {error}");
        }
    });
}

fn withdraw_recording_notice() {
    let id = NOTICE_ID.swap(0, Ordering::AcqRel);
    if id == 0 {
        return;
    }
    let _ = tauri::async_runtime::spawn(async move {
        if let Err(error) = close_notice(id).await {
            log::warn!("recording notice could not be withdrawn: {error}");
        }
    });
}

fn notice_gate() -> &'static tokio::sync::Mutex<()> {
    static GATE: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    GATE.get_or_init(|| tokio::sync::Mutex::new(()))
}

async fn notification_proxy() -> zbus::Result<zbus::Proxy<'static>> {
    let connection = zbus::Connection::session().await?;
    zbus::proxy::Builder::new(&connection)
        .destination("org.freedesktop.Notifications")?
        .path("/org/freedesktop/Notifications")?
        .interface("org.freedesktop.Notifications")?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

async fn send_notice(summary: &str, body: &str) -> zbus::Result<()> {
    let _guard = notice_gate().lock().await;
    if !NOTICE_ARMED.load(Ordering::Acquire) {
        return Ok(());
    }
    let proxy = notification_proxy().await?;
    let replaces = NOTICE_ID.load(Ordering::Acquire);
    let mut hints = HashMap::new();
    // Critical notifications stay on screen on GNOME. The caller only arms
    // this when that banner sits outside the encoded rectangle.
    hints.insert("urgency", Value::U8(2u8));
    let id: u32 = proxy
        .call(
            "Notify",
            &(
                "Kiri",
                replaces,
                "",
                summary,
                body,
                Vec::<String>::new(),
                hints,
                0i32,
            ),
        )
        .await?;
    if NOTICE_ARMED.load(Ordering::Acquire) {
        NOTICE_ID.store(id, Ordering::Release);
    } else if id != 0 {
        let _: () = proxy.call("CloseNotification", &(id,)).await?;
    }
    Ok(())
}

async fn close_notice(id: u32) -> zbus::Result<()> {
    let _guard = notice_gate().lock().await;
    let proxy = notification_proxy().await?;
    proxy.call("CloseNotification", &(id,)).await
}

#[cfg(test)]
mod tests {
    use super::recording_notice_text;

    #[test]
    fn recording_notice_names_the_state_in_every_supported_language() {
        let english_recording = recording_notice_text("en", false);
        let english_paused = recording_notice_text("en", true);
        for language in crate::core::locale::LANGUAGES.into_iter().chain(["zh-CN"]) {
            let (recording, rec_body) = recording_notice_text(language, false);
            let (paused, paused_body) = recording_notice_text(language, true);
            assert!(!recording.is_empty() && !paused.is_empty(), "{language}");
            assert!(!rec_body.is_empty() && !paused_body.is_empty(), "{language}");
            assert_ne!(recording, paused, "{language}");
            if language != "en" {
                assert_ne!(recording, english_recording.0, "{language}");
                assert_ne!(paused, english_paused.0, "{language}");
            }
        }
        assert_eq!(english_recording.0, "Recording");
        assert_eq!(recording_notice_text("unknown", true).0, "Recording paused");
        assert_eq!(recording_notice_text("zh-Hans", false).0, "正在录屏");
    }
}
