/// Naming the commands here means a window can only use the ones its file in `capabilities` allows.
const COMMANDS: &[&str] = &["view", "showing", "question", "close_it", "cancel", "fit", "drag", "hover", "menu", "settings", "change", "reset", "clear_slow", "ready"];

fn main() {
    // Only load Windows' own DLLs from System32, so a file planted beside the program isn't picked up.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    let app = tauri_build::AppManifest::new().commands(COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app)).expect("the build settings are wrong");
}
