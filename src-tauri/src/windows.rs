//! The widget's window, the tray icon and the menu.

use crate::app::{self, core};
use crate::store::{Corner, Look, Place};
use serde_json::json;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Theme, WindowEvent, Wry};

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
fn make(app: &AppHandle, name: &'static str, create: impl Fn(&AppHandle) -> tauri::Result<()> + Send + 'static, gave_up: fn(&AppHandle)) {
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

/// Closing this one really closes it, so it costs nothing while it isn't in use. `tab` is the page to open, if it matters.
pub fn open_settings(app: &AppHandle, tab: &'static str) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = app.emit_to("settings", "go", tab);
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    make(
        app,
        "settings",
        move |app| {
            let mode = core(app).settings.mode.clone();
            page(app, "settings", "settings.html").initialization_script(format!("window.TAB = {}", json!(tab))).title("iCPU and More settings").inner_size(820.0, 640.0).min_inner_size(660.0, 440.0).prevent_overflow().center().theme(frame(&mode)).build()?;
            Ok(())
        },
        |_| {},
    );
}

/// Make the windows match the settings.
pub fn apply(app: &AppHandle) {
    let (s, fitted, peeking) = {
        let c = core(app);
        (c.settings.clone(), c.fitted, c.peeking)
    };
    if let Some(w) = app.get_webview_window("widget") {
        put(&w, if peeking { Place::Front } else { s.place });
        if let Some((width, height)) = fitted {
            fit(app, &w, width, height);
        }
    }
    if s.click_through && !std::mem::replace(&mut core(app).watching, true) {
        let app = app.clone();
        std::thread::spawn(move || click_through(&app));
    }
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.set_theme(frame(&s.mode));
    }
    // The tray's copy of the menu shows the new ticks.
    if let (Some(t), Ok(m)) = (app.tray_by_id("tray"), menu(app)) {
        let _ = t.set_menu(Some(m));
    }
}

fn put(w: &WebviewWindow, p: Place) {
    let _ = w.set_always_on_bottom(p == Place::Behind);
    let _ = w.set_always_on_top(p == Place::Front);
}

/// The mouse went over the widget or left it. When it's kept behind other windows, this brings it forward for a moment.
pub fn hover(app: &AppHandle, over: bool) {
    let place = {
        let mut c = core(app);
        let over = over && c.settings.place == Place::Behind && c.settings.peek;
        if std::mem::replace(&mut c.peeking, over) == over {
            return;
        }
        if over { Place::Front } else { c.settings.place }
    };
    if let Some(w) = app.get_webview_window("widget") {
        put(&w, place);
    }
}

/// While click thru is on, the widget lets the mouse through to what's behind it, except while Ctrl is held over it. (Alt
/// can't be the key: Windows closes the right-click menu when it's pressed.) A window that ignores the mouse isn't told
/// about it, so this has to look. It ends when the setting is switched off.
fn click_through(app: &AppHandle) {
    loop {
        let (on, through) = {
            let c = core(app);
            (c.settings.click_through, c.through)
        };
        if let Some(w) = app.get_webview_window("widget") {
            let (key, button) = holding();
            // A drag that started on the widget keeps it until the button is let go, and one that started elsewhere never
            // takes it.
            let wanted = on && if button { through } else { !(key && under_mouse(&w)) };
            if wanted != through && w.set_ignore_cursor_events(wanted).is_ok() {
                core(app).through = wanted;
                let _ = app.emit_to("widget", "through", wanted);
            }
        }
        if !on {
            core(app).watching = false;
            return apply(app); // in case it was switched on again just now
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

/// Whether Ctrl is held right now, and whether a mouse button is, whichever program is in use.
fn holding() -> (bool, bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    // SAFETY: takes a plain number and returns one. The top bit, so a negative number, means it's down.
    let down = |key: u16| unsafe { GetAsyncKeyState(key as i32) } < 0;
    (down(VK_CONTROL), down(VK_LBUTTON) || down(VK_RBUTTON))
}

fn under_mouse(w: &WebviewWindow) -> bool {
    let (Ok(m), Ok(p), Ok(s)) = (w.cursor_position(), w.outer_position(), w.outer_size()) else { return false };
    let (x, y) = (m.x - p.x as f64, m.y - p.y as f64);
    w.is_visible().unwrap_or(false) && x >= 0.0 && y >= 0.0 && x < s.width as f64 && y < s.height as f64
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
        // It shouldn't take the keyboard from whatever the user is typing in.
        .focused(false)
        .focusable(false)
        .inner_size(450.0, 200.0)
        .build()?;
    put(&w, s.place);
    let at = s.position.filter(|p| on_a_screen(&w, *p)).or_else(|| default_spot(&w));
    if let Some((x, y)) = at {
        core(app).home = Some((x, y));
        core(app).placed = Some((x, y));
        w.set_position(PhysicalPosition::new(x, y))?;
    }
    if s.click_through {
        apply(app);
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
    if c.settings.corner != Corner::Free {
        // Windows moved it, because dragging it unpins it first. `follow` puts it back.
        c.placed = Some(at);
        return;
    }
    (c.placed, c.home) = (Some(at), Some(at));
    c.settings.position = Some(at);
    c.unsaved = true;
}

/// Dragging it out of its corner means the user wants it somewhere else.
pub fn drag(app: &AppHandle, w: &WebviewWindow) {
    let (locked, corner) = {
        let c = core(app);
        (c.settings.lock_position, c.settings.corner)
    };
    if locked {
        return;
    }
    if corner != Corner::Free {
        let _ = app::change(app, json!({"corner": "free"}));
    }
    let _ = w.start_dragging();
}

/// Left, top, width and height, in screen pixels.
type Area = (i32, i32, i32, i32);
pub type Settled = (Area, (i32, i32));

/// Where a widget this big goes when it's pinned to a corner.
fn pinned(corner: Corner, size: (i32, i32), a: Area, gap: i32) -> Option<(i32, i32)> {
    let (left, top, right, bottom) = (a.0 + gap, a.1 + gap, a.0 + a.2 - size.0 - gap, a.1 + a.3 - size.1 - gap);
    match corner {
        Corner::Free => None,
        Corner::Tl => Some((left, top)),
        Corner::Tr => Some((right, top)),
        Corner::Bl => Some((left, bottom)),
        Corner::Br => Some((right, bottom)),
    }
}

fn area(m: &tauri::Monitor) -> Area {
    let a = m.work_area();
    (a.position.x, a.position.y, a.size.width as i32, a.size.height as i32)
}

/// The screen the widget belongs on.
fn screen(w: &WebviewWindow, home: Option<(i32, i32)>) -> Option<tauri::Monitor> {
    home.and_then(|h| w.monitor_from_point(h.0 as f64 + 60.0, h.1 as f64 + 20.0).ok().flatten()).or_else(|| w.current_monitor().ok().flatten())
}

/// Keep a pinned widget in its corner when the screen or the taskbar changes. Nothing reports that.
pub fn follow(app: &AppHandle) {
    let (corner, home, placed, settled, fitted) = {
        let c = core(app);
        (c.settings.corner, c.home, c.placed, c.settled, c.fitted)
    };
    if corner == Corner::Free {
        return;
    }
    let (Some(w), Some((width, height))) = (app.get_webview_window("widget"), fitted) else { return };
    if screen(&w, home).map(|m| area(&m)).zip(placed) != settled {
        fit(app, &w, width, height);
    }
}

/// Where a widget this big goes so all of it stays on screen. It returns to `home` once there's room again.
fn inside(home: (i32, i32), size: (i32, i32), area: Area) -> (i32, i32) {
    let fit = |at: i32, long: i32, from: i32, room: i32| at.min(from + room - long).max(from);
    (fit(home.0, size.0, area.0, area.2), fit(home.1, size.1, area.1, area.3))
}

/// The size setting, or less if the widget would be taller than the screen. It can't scroll as a whole.
fn scale(wanted: f64, height: f64, room: f64) -> f64 {
    wanted.min(room / height)
}

/// The page has drawn itself and says how big it is.
pub fn fit(app: &AppHandle, w: &WebviewWindow, width: f64, height: f64) {
    let (home, corner, mut by) = {
        let mut c = core(app);
        c.fitted = Some((width, height));
        (c.home, c.settings.corner, c.settings.size as f64 / 100.0)
    };
    let monitor = screen(w, home);
    if let Some(m) = &monitor {
        by = scale(by, height, m.work_area().size.height as f64 / m.scale_factor());
    }
    let (width, height) = (width * by, height * by);
    let _ = w.set_zoom(by);
    let _ = w.set_size(LogicalSize::new(width, height));
    if let (Some(home), Some(m)) = (home, monitor) {
        let (a, k) = (area(&m), m.scale_factor());
        let size = ((width * k).ceil() as i32, (height * k).ceil() as i32);
        let to = inside(pinned(corner, size, a, (16.0 * k).round() as i32).unwrap_or(home), size, a);
        {
            let mut c = core(app);
            (c.placed, c.settled) = (Some(to), Some((a, to)));
        }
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

// ---------- the menu, shared by the widget and the tray icon

pub fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let (s, hidden) = {
        let c = core(app);
        (c.settings.clone(), c.hidden)
    };
    type Item = Box<dyn IsMenuItem<Wry>>;
    let item = |id: &str, text: &str, works: bool| MenuItem::with_id(app, id, text, works, None::<&str>);
    // The id of a choice is the settings change it makes.
    let tick = |text: &str, on: bool, change: serde_json::Value| CheckMenuItem::with_id(app, format!("set:{change}"), text, true, on, None::<&str>);
    let line = || PredefinedMenuItem::separator(app);
    let sub = |text: &str, items: &[Item]| Submenu::with_items(app, text, true, &items.iter().map(|b| b.as_ref()).collect::<Vec<_>>());
    let percents = |now: Option<u32>, all: &[u32], change: fn(u32) -> serde_json::Value| -> tauri::Result<Vec<Item>> {
        all.iter().map(|n| Ok(Box::new(tick(&format!("{n}%"), now == Some(*n), change(*n))?) as Item)).collect()
    };

    let show = sub(
        "Show",
        &[
            Box::new(tick("Standard view", s.view == Look::Standard, json!({"view": "standard"}))?),
            Box::new(tick("Glance view", s.view == Look::Glance, json!({"view": "glance"}))?),
            Box::new(line()?),
            Box::new(tick("Emblem", s.emblem, json!({"emblem": !s.emblem}))?),
            Box::new(tick("Busiest program", s.busiest, json!({"busiest": !s.busiest}))?),
        ],
    )?;
    let mut themes: Vec<Item> = vec![
        Box::new(tick("Dark", s.mode == "dark", json!({"mode": "dark"}))?),
        Box::new(tick("Light", s.mode == "light", json!({"mode": "light"}))?),
        Box::new(tick("Match system", s.mode == "system", json!({"mode": "system"}))?),
        Box::new(line()?),
    ];
    for t in THEMES {
        themes.push(Box::new(tick(t, s.theme == t, json!({"theme": t}))?));
    }
    let position = sub(
        "Position",
        &[
            Box::new(tick("Always in front", s.place == Place::Front, json!({"place": "front"}))?),
            Box::new(tick("Normal window", s.place == Place::Normal, json!({"place": "normal"}))?),
            Box::new(tick("Behind other windows", s.place == Place::Behind, json!({"place": "behind"}))?),
            Box::new(line()?),
            Box::new(tick("Where I drag it", s.corner == Corner::Free, json!({"corner": "free"}))?),
            Box::new(tick("Pin to top left", s.corner == Corner::Tl, json!({"corner": "tl"}))?),
            Box::new(tick("Pin to top right", s.corner == Corner::Tr, json!({"corner": "tr"}))?),
            Box::new(tick("Pin to bottom left", s.corner == Corner::Bl, json!({"corner": "bl"}))?),
            Box::new(tick("Pin to bottom right", s.corner == Corner::Br, json!({"corner": "br"}))?),
        ],
    )?;
    let mut fades: Vec<Item> = vec![Box::new(tick("Off", !s.fade, json!({"fade": false}))?), Box::new(line()?)];
    fades.extend(percents(s.fade.then_some(s.fade_opacity), &[70, 50, 40, 30, 20], |n| json!({"fade": true, "fade_opacity": n}))?);

    let m = Menu::with_items(
        app,
        &[
            &item("settings", "Settings…", true)?,
            &item("refresh", "Refresh now", true)?,
            &item("open", "Open list", !hidden)?,
            &item("close", "Close list", !hidden)?,
            &line()?,
            &show,
            &sub("Theme", &themes)?,
            &position,
            &sub("Size", &percents(Some(s.size), &[75, 100, 125, 150, 200], |n| json!({"size": n}))?)?,
            &sub("Opacity", &percents(Some(s.opacity), &[100, 90, 75, 50, 30], |n| json!({"opacity": n}))?)?,
            &sub("Inactive fade", &fades)?,
            &item("layout", "Edit layout…", true)?,
            &line()?,
            &tick("Lock position", s.lock_position, json!({"lock_position": !s.lock_position}))?,
            &tick("Lock layout", s.lock_layout, json!({"lock_layout": !s.lock_layout}))?,
            &tick("Click thru", s.click_through, json!({"click_through": !s.click_through}))?,
            &line()?,
            &item("hide", if hidden { "Show widget" } else { "Hide widget" }, true)?,
            &item("quit", "Quit iCPU and More", true)?,
        ],
    )?;
    roomy(&m, app.primary_monitor().ok().flatten().map_or(1.0, |m| m.scale_factor()));
    Ok(m)
}

/// Windows packs menu rows tightly. A clear picture in each row makes them taller, as in the design.
pub fn roomy(m: &Menu<Wry>, scale: f64) {
    use tauri::menu::ContextMenu;
    use windows_sys::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    static PICTURES: std::sync::Mutex<std::collections::BTreeMap<(i32, bool), isize>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
    let (wide, tall) = ((16.0 * scale).round() as i32, (22.0 * scale).round() as i32);
    let picture = |tick: bool| *PICTURES.lock().unwrap_or_else(|e| e.into_inner()).entry((tall, tick)).or_insert_with(|| {
        // SAFETY: a zeroed BITMAPINFO is valid and its size is filled in. Windows owns the pixels, which start clear, and
        // there are `wide * tall` of them.
        unsafe {
            let mut b: BITMAPINFO = std::mem::zeroed();
            b.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            (b.bmiHeader.biWidth, b.bmiHeader.biHeight, b.bmiHeader.biPlanes, b.bmiHeader.biBitCount) = (wide, -tall, 1, 32);
            let mut pixels = std::ptr::null_mut();
            let made = CreateDIBSection(std::ptr::null_mut(), &b, DIB_RGB_COLORS, &mut pixels, std::ptr::null_mut(), 0);
            if tick && !made.is_null() && !pixels.is_null() {
                draw_tick(std::slice::from_raw_parts_mut(pixels as *mut u32, (wide * tall) as usize), wide as usize, scale);
            }
            made as isize
        }
    });
    fn each(menu: HMENU, plain: HBITMAP, tick: HBITMAP) {
        // SAFETY: `menu` is alive for as long as `m` is borrowed, and `item` is zeroed with its size filled in.
        unsafe {
            for i in 0..GetMenuItemCount(menu).max(0) as u32 {
                let mut item: MENUITEMINFOW = std::mem::zeroed();
                (item.cbSize, item.fMask) = (std::mem::size_of::<MENUITEMINFOW>() as u32, MIIM_FTYPE | MIIM_SUBMENU | MIIM_STATE);
                if GetMenuItemInfoW(menu, i, 1, &mut item) == 0 || item.fType & MFT_SEPARATOR != 0 {
                    continue;
                }
                let inside = item.hSubMenu;
                (item.fMask, item.hbmpItem) = (MIIM_BITMAP, if item.fState & MFS_CHECKED != 0 { tick } else { plain });
                SetMenuItemInfoW(menu, i, 1, &item);
                if !inside.is_null() {
                    each(inside, plain, tick);
                }
            }
        }
    }
    if let Ok(h) = m.hpopupmenu() {
        each(h as HMENU, picture(false) as HBITMAP, picture(true) as HBITMAP);
    }
}

/// A tick in a blue that shows on both light and dark menus. Windows' own tick makes its row a different height.
fn draw_tick(pixels: &mut [u32], wide: usize, scale: f64) {
    let bend = [(3.2, 11.4), (6.6, 14.8), (12.8, 7.6)];
    let from_line = |x: f64, y: f64, (ax, ay): (f64, f64), (bx, by): (f64, f64)| {
        let (dx, dy) = (bx - ax, by - ay);
        let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (x - ax - along * dx).hypot(y - ay - along * dy)
    };
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let (x, y) = (((i % wide) as f64 + 0.5) / scale, ((i / wide) as f64 + 0.5) / scale);
        let away = from_line(x, y, bend[0], bend[1]).min(from_line(x, y, bend[1], bend[2]));
        // Solid inside the line, fading over the pixel at its edge.
        let cover = ((0.9 - away) * scale + 0.5).clamp(0.0, 1.0);
        let part = |c: f64| (c * cover).round() as u32;
        *pixel = part(255.0) << 24 | part(68.0) << 16 | part(147.0) << 8 | part(248.0);
    }
}

pub fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "hide" => {
            let hidden = core(app).hidden;
            set_hidden(app, !hidden);
        }
        "quit" => app.exit(0),
        "settings" => open_settings(app, ""),
        "layout" => open_settings(app, "Layout"),
        "refresh" => app::refresh(app),
        "open" | "close" => {
            let _ = app.emit_to("widget", "list", id == "open");
        }
        _ => {
            if let Some(change) = id.strip_prefix("set:").and_then(|c| serde_json::from_str(c).ok()) {
                let _ = app::change(app, change);
            }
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
    fn a_pinned_widget_grows_away_from_its_corner() {
        use super::{pinned, Corner::*};
        let screen = (1920, 0, 1920, 1040);
        let at = |c, size| pinned(c, size, screen, 16);
        assert_eq!((at(Free, (450, 180)), at(Tl, (450, 180)), at(Tr, (450, 180))), (None, Some((1936, 16)), Some((3374, 16))));
        assert_eq!((at(Bl, (450, 180)), at(Br, (450, 180)), at(Br, (450, 600))), (Some((1936, 844)), Some((3374, 844)), Some((3374, 424))));
    }

    #[test]
    fn a_widget_taller_than_the_screen_is_drawn_smaller() {
        assert_eq!(super::scale(1.25, 600.0, 1040.0), 1.25);
        assert_eq!(super::scale(1.0, 840.0, 672.0), 0.8);
    }
}
