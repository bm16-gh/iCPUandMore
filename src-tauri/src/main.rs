#![windows_subsystem = "windows"]

mod app;
mod close;
mod list;
mod model;
mod priority;
mod safety;
mod sample;
mod slow;
mod startup;
mod store;
mod view;
mod windows;

use std::collections::HashSet;
use tauri::{AppHandle, WebviewWindow};

#[tauri::command]
fn view(app: AppHandle) -> view::View {
    stage("page asked for figures");
    app::current_view(&app)
}

#[tauri::command]
fn showing(app: AppHandle, list: bool, open: HashSet<String>) {
    app::showing(&app, list, open);
}

#[tauri::command]
fn question(app: AppHandle, name: String, folder: Option<String>, id: Option<String>, force: bool) -> Result<app::Asked, String> {
    app::question(&app, name, folder, id, force)
}

/// This can take several seconds, so it gets a thread that nothing else is waiting for.
#[tauri::command]
async fn close_it(app: AppHandle, token: u64) -> Result<app::Answer, String> {
    tauri::async_runtime::spawn_blocking(move || app::answer(&app, token)).await.unwrap_or_else(|e| Err(e.to_string()))
}

#[tauri::command]
fn cancel(app: AppHandle) {
    app::core(&app).question = None;
}

#[tauri::command]
fn fit(app: AppHandle, window: WebviewWindow, width: f64, height: f64) {
    windows::fit(&app, &window, width.clamp(100.0, 600.0), height.clamp(40.0, 1200.0));
}

#[tauri::command]
fn drag(app: AppHandle, window: WebviewWindow) {
    windows::drag(&app, &window);
}

#[tauri::command]
fn hover(app: AppHandle, over: bool) {
    windows::hover(&app, over);
}

#[tauri::command]
fn menu(app: AppHandle, window: WebviewWindow) {
    if let Ok(m) = windows::menu(&app) {
        let _ = window.popup_menu(&m);
    }
}

#[tauri::command]
fn settings(app: AppHandle) -> app::Shown {
    app::shown(&app)
}

#[tauri::command]
fn change(app: AppHandle, change: serde_json::Value) -> Result<(), String> {
    app::change(&app, change)
}

#[tauri::command]
fn reset(app: AppHandle) -> Result<(), String> {
    app::reset(&app)
}

#[tauri::command]
fn clear_slow(app: AppHandle) {
    app::clear_slow(&app);
}

/// The settings page has drawn itself, so showing it won't flash white.
#[tauri::command]
fn ready(window: WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
}

/// Test builds say when each stage of starting was reached.
pub fn stage(what: &str) {
    static BEGAN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let began = BEGAN.get_or_init(std::time::Instant::now);
    if cfg!(debug_assertions) {
        eprintln!("{:.2}s {what}", began.elapsed().as_secs_f64());
    }
}

/// A test can't click a system menu, so test builds also take the ids of menu items from a file.
#[cfg(debug_assertions)]
fn obey(app: &AppHandle) {
    let Some(file) = store::test_folder().map(|d| d.join("menu.txt")) else { return };
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let Ok(ids) = std::fs::read_to_string(&file) else { continue };
        let _ = std::fs::remove_file(&file);
        let a = app.clone();
        let _ = app.run_on_main_thread(move || ids.lines().for_each(|id| windows::on_menu(&a, id)));
    });
}

fn main() {
    stage("main");
    priority::raise();
    let mut b = tauri::Builder::default();
    // A test run can sit beside the real one.
    if store::test_folder().is_none() {
        b = b.plugin(tauri_plugin_single_instance::init(|app, _, _| windows::set_hidden(app, false)));
    }
    b.invoke_handler(tauri::generate_handler![view, showing, question, close_it, cancel, fit, drag, hover, menu, settings, change, reset, clear_slow, ready])
        .on_menu_event(|app, e| windows::on_menu(app, e.id().as_ref()))
        .setup(|app| {
            let app = app.handle();
            stage("setup");
            app::start(app);
            windows::create_tray(app)?;
            stage("tray");
            windows::make_widget(app);
            // The menu that opens it isn't a page, so a test can't click it.
            if store::test_folder().is_some() && std::env::var_os("ICPU_TEST_SETTINGS").is_some() {
                windows::open_settings(app, "");
            }
            #[cfg(debug_assertions)]
            obey(app);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("iCPU and More could not start")
        .run(|app, e| match e {
            // Closing the last window leaves the tray icon running.
            tauri::RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
            tauri::RunEvent::Exit => app::save(app),
            _ => {}
        });
}
