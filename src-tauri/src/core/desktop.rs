use crate::core::{
    monitor,
    preferences::{self, DesktopState, QuickBounds},
};
use std::{sync::atomic::Ordering, time::Duration};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::PageLoadEvent,
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
use tauri_plugin_global_shortcut::GlobalShortcutExt;

const TRAY_ID: &str = "tempo-ai";
/// A closed Quick Monitor stays warm this long so reopening is instant; then its WebView memory is released.
const QUICK_RELEASE_DELAY: Duration = Duration::from_secs(60);
/// Tauri's own defaults plus software drawing, which saves about 20 MB. Both windows share one browser, so the arguments must match.
/// shortcut: Microsoft advises against `--disable-gpu` in production; drop it if a WebView2 update breaks drawing or scrolling gets heavy.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-gpu";

fn should_hide_quick_on_dashboard(pin_panel: bool) -> bool {
    !pin_panel
}

fn is_pinned(app: &AppHandle) -> bool {
    app.state::<DesktopState>().config.lock().unwrap_or_else(|error| error.into_inner()).pin_panel
}

/// Lets WebView2 drop caches while the user is working elsewhere. Runtimes without this API just ignore it.
#[cfg(windows)]
fn save_memory(window: &WebviewWindow, save: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;
    let level = if save { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
    let _ = window.with_webview(move |webview| unsafe {
        let _ = webview.controller().CoreWebView2()
            .and_then(|core| core.cast::<ICoreWebView2_19>())
            .and_then(|core| core.SetMemoryUsageTargetLevel(level));
    });
}

#[cfg(not(windows))]
fn save_memory(_: &WebviewWindow, _: bool) {}

/// Windows may open the window without focus, and then no focus event ever arrives.
fn save_memory_if_unfocused(window: &WebviewWindow) {
    if !window.is_focused().unwrap_or(true) { save_memory(window, true); }
}

fn reveal_main(main: &WebviewWindow) {
    let _ = main.unminimize();
    let _ = main.show();
    let _ = main.set_focus();
}

pub fn show_main(app: &AppHandle, settings: bool) {
    if should_hide_quick_on_dashboard(is_pinned(app)) { hide_quick(app); }
    if let Some(main) = app.get_webview_window("main") {
        reveal_main(&main);
        if settings { let _ = main.emit("open-settings", ()); }
    } else {
        create_main(app, settings);
    }
    monitor::queue(app, true);
}

/// Windows exist only while in use: each WebView costs far more memory than the whole Rust core.
/// They are built on their own thread because WebView2 deadlocks inside event handlers and sync commands.
fn create_main(app: &AppHandle, settings: bool) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(mut config) = app.config().app.windows.iter().find(|window| window.label == "main").cloned() else { return; };
        // The page is not listening for "open-settings" yet, so the route goes in the URL.
        if settings { config.url = WebviewUrl::App("index.html#/settings".into()); }
        let _ = WebviewWindowBuilder::from_config(&app, &config).and_then(|builder| builder
            .additional_browser_args(BROWSER_ARGS)
            .on_page_load(|main, page| if page.event() == PageLoadEvent::Finished { reveal_main(&main); save_memory_if_unfocused(&main); })
            .build());
    });
}

fn place_panel(window: &WebviewWindow, anchor: Option<PhysicalPosition<f64>>) {
    let monitor = anchor.and_then(|point| window.monitor_from_point(point.x, point.y).ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else { return; };
    let Ok(size) = window.outer_size() else { return; };
    let area = monitor.work_area();
    let inset = (10.0 * monitor.scale_factor()) as i32;
    let min_x = area.position.x + inset;
    let min_y = area.position.y + inset;
    let max_x = (area.position.x + area.size.width as i32 - size.width as i32 - inset).max(min_x);
    let max_y = (area.position.y + area.size.height as i32 - size.height as i32 - inset).max(min_y);
    let x = anchor.map(|point| (point.x as i32 - size.width as i32 / 2).clamp(min_x, max_x)).unwrap_or(max_x);
    let _ = window.set_position(PhysicalPosition::new(x, max_y));
}

/// Where Quick Monitor goes: next to the tray by default, or where the user last dragged/resized it.
#[derive(Default)]
pub struct PanelPosition {
    placed: Option<PhysicalPosition<i32>>,
    saved: Option<QuickBounds>,
}

impl PanelPosition {
    pub fn seed(&mut self, bounds: QuickBounds) {
        self.saved = Some(bounds);
    }
}

fn open_position(window: &WebviewWindow, anchor: Option<PhysicalPosition<f64>>) {
    let state = window.state::<DesktopState>();
    let mut position = state.quick_position.lock().unwrap_or_else(|error| error.into_inner());
    // Restore saved position and size when still on a connected monitor.
    if let Some(bounds) = position.saved.filter(|b| {
        b.width >= 260
            && b.height >= 220
            && window.monitor_from_point(f64::from(b.x) + 16.0, f64::from(b.y) + 16.0).ok().flatten().is_some()
    }) {
        let _ = window.set_size(PhysicalSize::new(bounds.width, bounds.height));
        let point = PhysicalPosition::new(bounds.x, bounds.y);
        let _ = window.set_position(point);
        position.placed = Some(point);
        return;
    }
    position.saved = None;
    place_panel(window, anchor);
    position.placed = window.outer_position().ok();
}

fn reveal_quick(quick: &WebviewWindow, anchor: Option<PhysicalPosition<f64>>) {
    open_position(quick, anchor);
    let _ = quick.show();
    bring_forward(quick);
}

/// Windows may refuse focus to a background app, so the panel always opens on top.
/// Unpinned, it becomes a regular window once it loses focus (see `window_event`).
fn bring_forward(quick: &WebviewWindow) {
    let _ = quick.set_always_on_top(true);
    let _ = quick.set_focus();
}

/// Unpinned, the panel can sit behind other windows: checks whose window is really at its center.
#[cfg(windows)]
fn is_covered(quick: &WebviewWindow) -> bool {
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT}};
    let (Ok(handle), Ok(position), Ok(size)) = (quick.hwnd(), quick.outer_position(), quick.outer_size()) else { return false; };
    let center = POINT { x: position.x + size.width as i32 / 2, y: position.y + size.height as i32 / 2 };
    unsafe { GetAncestor(WindowFromPoint(center), GA_ROOT) != handle.0 }
}

#[cfg(not(windows))]
fn is_covered(_: &WebviewWindow) -> bool { false }

/// Leaving topmost alone keeps the panel above the window the user just clicked.
#[cfg(windows)]
fn place_behind_active(quick: &tauri::Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongW, SetWindowPos, GWL_EXSTYLE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_TOPMOST,
    };
    let Ok(handle) = quick.hwnd() else { return; };
    unsafe {
        let active = GetForegroundWindow();
        // Going behind a topmost window, such as the taskbar, would make the panel topmost again.
        if active.is_null() || active == handle.0 || GetWindowLongW(active, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 { return; }
        SetWindowPos(handle.0, active, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

#[cfg(not(windows))]
fn place_behind_active(_: &tauri::Window) {}

pub fn toggle_quick(app: &AppHandle, anchor: Option<PhysicalPosition<f64>>) {
    if let Some(window) = app.get_webview_window("quick") {
        if window.is_visible().unwrap_or(false) {
            if is_covered(&window) { bring_forward(&window); } else { hide_quick(app); }
            return;
        }
        reveal_quick(&window, anchor);
        let _ = window.emit("panel-opened", ());
    } else {
        create_quick(app, anchor);
    }
    monitor::queue(app, true);
}

fn create_quick(app: &AppHandle, anchor: Option<PhysicalPosition<f64>>) {
    let app = app.clone();
    std::thread::spawn(move || {
        let portuguese = app.state::<DesktopState>().portuguese.lock().unwrap_or_else(|error| error.into_inner()).unwrap_or(false);
        let _ = WebviewWindowBuilder::new(&app, "quick", WebviewUrl::App("index.html".into()))
            .title(if portuguese { "Monitor rápido do TempoAI" } else { "TempoAI Quick Monitor" })
            .inner_size(348., 420.).min_inner_size(300., 260.).resizable(true).maximizable(false)
            .skip_taskbar(true).always_on_top(is_pinned(&app)).decorations(false).visible(false)
            .additional_browser_args(BROWSER_ARGS)
            .on_page_load(move |quick, page| if page.event() == PageLoadEvent::Finished { reveal_quick(&quick, anchor); save_memory_if_unfocused(&quick); })
            .build();
    });
}

fn hide_quick(app: &AppHandle) {
    let Some(quick) = app.get_webview_window("quick").filter(|quick| quick.is_visible().unwrap_or(false)) else { return; };
    let _ = quick.hide();
    let seq = app.state::<DesktopState>().quick_hide_seq.fetch_add(1, Ordering::AcqRel) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(QUICK_RELEASE_DELAY);
        let handle = app.clone();
        // Checked on the main thread, where the panel is shown, so it can never be destroyed while reopening.
        let _ = app.run_on_main_thread(move || {
            let latest = handle.state::<DesktopState>().quick_hide_seq.load(Ordering::Acquire) == seq;
            if let Some(quick) = handle.get_webview_window("quick").filter(|quick| latest && !quick.is_visible().unwrap_or(true)) {
                let _ = quick.destroy();
            }
        });
    });
}

/// Pinned stays above other windows; unpinned stays open as a regular window.
pub fn apply_pin(app: &AppHandle, pinned: bool) {
    if let Some(quick) = app.get_webview_window("quick") { let _ = quick.set_always_on_top(pinned); }
}

pub fn initialize(app: &AppHandle) -> tauri::Result<()> {
    let portuguese = app.state::<DesktopState>().portuguese.lock().unwrap_or_else(|error| error.into_inner()).unwrap_or(false);
    let menu = tray_menu(app, portuguese)?;
    let mut tray = TrayIconBuilder::with_id(TRAY_ID).tooltip("TempoAI").menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() { tray = tray.icon(icon.clone()); }
    tray.on_menu_event(|app, event| match event.id.as_ref() {
        "dashboard" => show_main(app, false),
        "settings" => show_main(app, true),
        "quit" => { let _ = app.global_shortcut().unregister_all(); app.exit(0); },
        _ => {}
    }).on_tray_icon_event(|tray, event| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, position, .. } = event {
            toggle_quick(tray.app_handle(), Some(position));
        }
    }).build(app)?;
    Ok(())
}

fn tray_menu(app: &AppHandle, portuguese: bool) -> tauri::Result<Menu<tauri::Wry>> {
    let open = MenuItem::with_id(app, "dashboard", if portuguese { "Abrir painel" } else { "Open Dashboard" }, true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", if portuguese { "Configurações" } else { "Settings" }, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", if portuguese { "Sair do TempoAI" } else { "Quit TempoAI" }, true, None::<&str>)?;
    Menu::with_items(app, &[&open, &settings, &quit])
}

pub fn apply_desktop_language(app: &AppHandle, portuguese: bool) -> Result<(), &'static str> {
    *app.state::<DesktopState>().portuguese.lock().unwrap_or_else(|error| error.into_inner()) = Some(portuguese);
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let menu = tray_menu(app, portuguese).map_err(|_| "Could not update tray language.")?;
        tray.set_menu(Some(menu)).map_err(|_| "Could not update tray language.")?;
    }
    if let Some(quick) = app.get_webview_window("quick") {
        let _ = quick.set_title(if portuguese { "Monitor rápido do TempoAI" } else { "TempoAI Quick Monitor" });
    }
    Ok(())
}

#[tauri::command]
pub fn set_desktop_language(app: AppHandle, window: WebviewWindow, portuguese: bool) -> Result<(), String> {
    preferences::require_window(window.label(), &["main", "quick"], "Open TempoAI to change the language.")?;
    apply_desktop_language(&app, portuguese).map_err(str::to_owned)
}

#[tauri::command]
pub fn open_dashboard(app: AppHandle, settings: bool) { show_main(&app, settings); }

#[tauri::command]
pub fn hide_panel(app: AppHandle) { hide_quick(&app); }

#[tauri::command]
pub fn set_unsaved_changes(window: WebviewWindow, state: State<'_, DesktopState>, unsaved: bool) -> Result<(), String> {
    preferences::require_window(window.label(), &["main"], "Use the dashboard to change these preferences.")?;
    state.unsaved_changes.store(unsaved, Ordering::Release);
    Ok(())
}

fn schedule_quick_bounds_save(app: &AppHandle, bounds: QuickBounds) {
    let seq = app.state::<DesktopState>().quick_save_seq.fetch_add(1, Ordering::AcqRel) + 1;
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        if handle.state::<DesktopState>().quick_save_seq.load(Ordering::Acquire) == seq {
            preferences::persist_quick_bounds(&handle, bounds);
        }
    });
}

fn record_quick_geometry(window: &tauri::Window) {
    let (Ok(pos), Ok(size)) = (window.outer_position(), window.inner_size()) else { return; };
    if size.width < 260 || size.height < 220 {
        return;
    }
    let state = window.state::<DesktopState>();
    let mut position = state.quick_position.lock().unwrap_or_else(|error| error.into_inner());
    let bounds = QuickBounds { x: pos.x, y: pos.y, width: size.width, height: size.height };
    position.saved = Some(bounds);
    position.placed = None;
    drop(position);
    schedule_quick_bounds_save(window.app_handle(), bounds);
}

pub fn window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    let config = window.state::<DesktopState>();
    let minimize_to_tray = config.config.lock().unwrap_or_else(|error| error.into_inner()).minimize_to_tray;
    if let tauri::WindowEvent::Focused(focused) = event {
        if let Some(webview) = window.get_webview_window(window.label()) { save_memory(&webview, !focused); }
    }
    match event {
        tauri::WindowEvent::CloseRequested { api, .. } if window.label() == "quick" => {
            api.prevent_close();
            hide_quick(window.app_handle());
        }
        tauri::WindowEvent::CloseRequested { api, .. } if minimize_to_tray => {
            // Otherwise the dashboard really closes; main.rs keeps the app running in the tray without windows.
            if config.unsaved_changes.load(Ordering::Acquire) {
                api.prevent_close();
                let _ = window.hide();
            }
        }
        tauri::WindowEvent::CloseRequested { api, .. } if window.label() == "main" => {
            api.prevent_close();
            let app = window.app_handle();
            let _ = app.global_shortcut().unregister_all();
            app.exit(0);
        }
        tauri::WindowEvent::Focused(false) if window.label() == "quick" && !is_pinned(window.app_handle()) => {
            let _ = window.set_always_on_top(false);
            place_behind_active(window);
        }
        tauri::WindowEvent::Moved(point) if window.label() == "quick" && window.is_visible().unwrap_or(false) => {
            let placed = config.quick_position.lock().unwrap_or_else(|error| error.into_inner()).placed;
            if placed != Some(*point) {
                record_quick_geometry(window);
            }
        }
        tauri::WindowEvent::Resized(_) if window.label() == "quick" && window.is_visible().unwrap_or(false) => {
            record_quick_geometry(window);
        }
        tauri::WindowEvent::Focused(true) if window.label() == "main" => monitor::queue(window.app_handle(), true),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_dashboard_keeps_quick_monitor_open_when_pinned() {
        assert!(!should_hide_quick_on_dashboard(true));
        assert!(should_hide_quick_on_dashboard(false));
    }
}
