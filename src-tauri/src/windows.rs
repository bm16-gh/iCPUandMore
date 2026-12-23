//! The widget's window, the tray icon and the menu.

use crate::app::{self, core};
use serde_json::json;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Theme, WindowEvent, Wry};

const THEMES: [&str; 10] = ["Voltage", "Molten", "Night Shift", "Frostline Glacier", "Monolith", "Clean Slate", "Deep Navy", "Violet Hour", "Signal Green", "Abyss"];

/// How long the page stays loaded after the widget is hidden. It's most of the memory this app uses.
pub const KEEP_HIDDEN: std::time::Duration = std::time::Duration::from_secs(20);

/// Unload the page while nobody can see it. Showing the widget makes it again.
pub fn drop_page(app: &AppHandle) {
    let mut c = core(app);
    if !c.hidden || !c.page {
        return;
    }
    if let Some(w) = app.get_webview_window("widget") {
        c.page = false;
        drop(c);
        let _ = w.destroy();
    }
}

/// Make a window on a thread of its own, because making one inside an event handler can hang on Windows. It shows once
/// it has drawn itself. For a few seconds after the widget is quit or unloaded, its old browser processes still hold the
/// profile and Windows says it's in use, so this keeps trying.
fn make(app: &AppHandle, name: &'static str, create: fn(&AppHandle) -> tauri::Result<()>, gave_up: fn(&AppHandle)) {
    let app = app.clone();
    std::thread::spawn(move || {
        for _ in 0..100 {
            if create(&app).is_ok() {
                return;
            }
            // Whatever was made before it failed would keep the name.
            if let Some(w) = app.get_webview_window(name) {
                let _ = w.destroy();
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        gave_up(&app);
    });
}

pub fn make_widget(app: &AppHandle) {
    make(app, "widget", create_widget, |app| core(app).page = false);
}

/// What both windows share. Pages that share a browser profile must also share its options.
fn page<'a>(app: &'a AppHandle, name: &str, file: &str) -> WebviewWindowBuilder<'a, Wry, AppHandle> {
    // The first part is what Tauri sets by default. Pages this small don't need the graphics card, and using it would
    // show up in the widget's own GPU figures.
    let mut args = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-gpu".to_owned();
    let mut b = WebviewWindowBuilder::new(app, name, WebviewUrl::App(file.into()))
        .visible(false)
        // Only the app's own pages, whatever a page asks for.
        .on_navigation(|u| u.scheme() == "tauri" || u.host_str() == Some("tauri.localhost"));
    if let Some(d) = crate::store::test_folder() {
        b = b.data_directory(d.join("page"));
        if let Ok(port) = std::env::var("ICPU_TEST_PORT") {
            args += &format!(" --remote-debugging-port={port}");
        }
    }
    b.additional_browser_args(&args)
}

fn frame(mode: &str) -> Option<Theme> {
    match mode {
        "dark" => Some(Theme::Dark),
        "light" => Some(Theme::Light),
        _ => None,
    }
}

/// Closing this one really closes it, so it costs nothing while it isn't in use.
pub fn open_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    make(
        app,
        "settings",
        |app| {
            let mode = core(app).settings.mode.clone();
            page(app, "settings", "settings.html").title("iCPU and More settings").inner_size(820.0, 640.0).min_inner_size(660.0, 440.0).prevent_overflow().center().theme(frame(&mode)).build()?;
            Ok(())
        },
        |_| {},
    );
}

/// Make the windows match the settings.
pub fn apply(app: &AppHandle) {
    let (s, fitted) = {
        let c = core(app);
        (c.settings.clone(), c.fitted)
    };
    if let Some(w) = app.get_webview_window("widget") {
        let _ = w.set_always_on_top(s.on_top);
        if let Some((width, height)) = fitted {
            fit(app, &w, width, height);
        }
    }
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.set_theme(frame(&s.mode));
    }
    // The tray's copy of the menu shows the new ticks.
    if let (Some(t), Ok(m)) = (app.tray_by_id("tray"), menu(app)) {
        let _ = t.set_menu(Some(m));
    }
}

fn create_widget(app: &AppHandle) -> tauri::Result<()> {
    let s = app::new_page(app);
    let w = page(app, "widget", "index.html")
        .title("iCPU and More")
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(s.on_top)
        // It shouldn't take the keyboard from whatever the user is typing in.
        .focused(false)
        .focusable(false)
        .inner_size(450.0, 200.0)
        .build()?;
    let at = s.position.filter(|p| on_a_screen(&w, *p)).or_else(|| default_spot(&w));
    if let Some((x, y)) = at {
        core(app).home = Some((x, y));
        core(app).placed = Some((x, y));
        w.set_position(PhysicalPosition::new(x, y))?;
    }
    let app = app.clone();
    w.on_window_event(move |e| match e {
        // Windows parks a minimised window at -32000.
        WindowEvent::Moved(p) if p.x > -32000 => moved(&app, (p.x, p.y)),
        // Closing hides it. Only Quit ends the app.
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            set_hidden(&app, true);
        }
        _ => {}
    });
    Ok(())
}

fn on_a_screen(w: &WebviewWindow, (x, y): (i32, i32)) -> bool {
    w.available_monitors().unwrap_or_default().iter().any(|m| {
        let (p, s) = (m.position(), m.size());
        x >= p.x - 200 && x < p.x + s.width as i32 - 60 && y >= p.y && y < p.y + s.height as i32 - 60
    })
}

fn default_spot(w: &WebviewWindow) -> Option<(i32, i32)> {
    let m = w.primary_monitor().ok()??;
    let (a, k) = (m.work_area(), m.scale_factor());
    Some((a.position.x + a.size.width as i32 - (474.0 * k) as i32, a.position.y + (48.0 * k) as i32))
}

/// The user dragged it, unless this is the spot the app itself just chose.
fn moved(app: &AppHandle, at: (i32, i32)) {
    let mut c = core(app);
    if c.placed == Some(at) {
        return;
    }
    (c.placed, c.home) = (Some(at), Some(at));
    c.settings.position = Some(at);
    c.unsaved = true;
}

/// Where a widget this big goes so all of it stays on screen. It returns to `home` once there's room again.
fn inside(home: (i32, i32), size: (i32, i32), area: (i32, i32, i32, i32)) -> (i32, i32) {
    let fit = |at: i32, long: i32, from: i32, room: i32| at.min(from + room - long).max(from);
    (fit(home.0, size.0, area.0, area.2), fit(home.1, size.1, area.1, area.3))
}

/// The size setting, or less if the widget would be taller than the screen. It can't scroll as a whole.
fn scale(wanted: f64, height: f64, room: f64) -> f64 {
    wanted.min(room / height)
}

/// The page has drawn itself and says how big it is.
pub fn fit(app: &AppHandle, w: &WebviewWindow, width: f64, height: f64) {
    let (home, mut by) = {
        let mut c = core(app);
        c.fitted = Some((width, height));
        (c.home, c.settings.size as f64 / 100.0)
    };
    let monitor = home
        .and_then(|h| w.monitor_from_point(h.0 as f64 + 60.0, h.1 as f64 + 20.0).ok().flatten())
        .or_else(|| w.current_monitor().ok().flatten());
    if let Some(m) = &monitor {
        by = scale(by, height, m.work_area().size.height as f64 / m.scale_factor());
    }
    let (width, height) = (width * by, height * by);
    let _ = w.set_zoom(by);
    let _ = w.set_size(LogicalSize::new(width, height));
    if let (Some(home), Some(m)) = (home, monitor) {
        let (a, k) = (m.work_area(), m.scale_factor());
        let size = ((width * k).ceil() as i32, (height * k).ceil() as i32);
        let to = inside(home, size, (a.position.x, a.position.y, a.size.width as i32, a.size.height as i32));
        core(app).placed = Some(to);
        let _ = w.set_position(PhysicalPosition::new(to.0, to.1));
    }
    let hidden = core(app).hidden;
    if !hidden && !w.is_visible().unwrap_or(false) {
        let _ = w.show();
        crate::stage("shown");
    }
}

pub fn set_hidden(app: &AppHandle, hidden: bool) {
    let make = {
        let mut c = core(app);
        c.hidden = hidden;
        c.question = None;
        let make = !hidden && !c.page;
        c.page |= make;
        make
    };
    if make {
        make_widget(app);
    } else if let Some(w) = app.get_webview_window("widget") {
        let _ = if hidden { w.hide() } else { w.show() };
    }
    app::wake(app);
    // Hide and Show swap names in the tray's menu.
    apply(app);
}

pub fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let (s, hidden) = {
        let c = core(app);
        (c.settings.clone(), c.hidden)
    };
    let check = |id: &str, text: &str, on: bool| CheckMenuItem::with_id(app, id, text, true, on, None::<&str>);
    let themes = THEMES.iter().map(|t| check(&format!("theme:{t}"), t, s.theme == *t)).collect::<tauri::Result<Vec<_>>>()?;
    let mut in_theme: Vec<&dyn IsMenuItem<Wry>> = themes.iter().map(|t| t as _).collect();
    let line = PredefinedMenuItem::separator(app)?;
    let modes = [("system", "Same as Windows"), ("dark", "Dark"), ("light", "Light")].iter().map(|(m, t)| check(&format!("mode:{m}"), t, s.mode == *m)).collect::<tauri::Result<Vec<_>>>()?;
    in_theme.push(&line);
    in_theme.extend(modes.iter().map(|m| m as &dyn IsMenuItem<Wry>));
    Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "hide", if hidden { "Show widget" } else { "Hide widget" }, true, None::<&str>)?,
            &check("on_top", "Keep in front", s.on_top)?,
            &Submenu::with_items(app, "Theme", true, &in_theme)?,
            &MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
        ],
    )
}

pub fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "hide" => {
            let hidden = core(app).hidden;
            set_hidden(app, !hidden);
        }
        "quit" => return app.exit(0),
        "settings" => open_settings(app),
        _ => {
            let on = !core(app).settings.on_top;
            let change = match id.split_once(':') {
                Some((key @ ("theme" | "mode"), v)) => json!({key: v}),
                _ => json!({"on_top": on}),
            };
            let _ = app::change(app, change);
        }
    }
}

pub fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    // The size Windows will draw it at, so it isn't blurred by being resized.
    let picture: &[u8] = match app.primary_monitor().ok().flatten().map_or(1.0, |m| m.scale_factor()) {
        s if s <= 1.0 => include_bytes!("../icons/tray-16.png"),
        s if s <= 1.25 => include_bytes!("../icons/tray-20.png"),
        s if s <= 1.5 => include_bytes!("../icons/tray-24.png"),
        _ => include_bytes!("../icons/tray-32.png"),
    };
    TrayIconBuilder::with_id("tray")
        .icon(tauri::image::Image::from_bytes(picture)?)
        .tooltip("iCPU and More")
        .menu(&menu(app)?)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                on_menu(tray.app_handle(), "hide");
            }
        })
        .build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn opening_near_an_edge_stays_on_screen() {
        let screen = (0, 0, 1920, 1040);
        assert_eq!(super::inside((1536, 48), (360, 160), screen), (1536, 48));
        assert_eq!(super::inside((1536, 48), (450, 600), screen), (1470, 48));
        assert_eq!(super::inside((10, 900), (450, 600), screen), (10, 440));
        assert_eq!(super::inside((10, 10), (450, 2000), screen), (10, 0));
    }

    #[test]
    fn a_widget_taller_than_the_screen_is_drawn_smaller() {
        assert_eq!(super::scale(1.25, 600.0, 1040.0), 1.25);
        assert_eq!(super::scale(1.0, 840.0, 672.0), 0.8);
    }
}
