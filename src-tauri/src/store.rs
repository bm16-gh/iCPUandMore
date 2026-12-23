//! Files on disk: settings and slow moments. They stay on this PC.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{fs, io, path::PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    /// "system", "dark" or "light".
    pub mode: String,
    pub on_top: bool,
    /// Percent.
    pub size: u32,
    pub opacity: u32,
    /// The percentages where a figure turns yellow and red.
    pub yellow: u32,
    pub red: u32,
    pub start_with_windows: bool,
    /// Top-left corner of the closed widget, in screen pixels.
    pub position: Option<(i32, i32)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { theme: "Clean Slate".into(), mode: "system".into(), on_top: true, size: 100, opacity: 100, yellow: 75, red: 90, start_with_windows: false, position: None }
    }
}

impl Settings {
    /// Bring figures from a page or an edited file into range.
    pub fn tidy(mut self) -> Self {
        self.size = self.size.clamp(75, 150);
        // Fainter than this, a question about closing something would be hard to read.
        self.opacity = self.opacity.clamp(40, 100);
        self.yellow = self.yellow.clamp(30, 98);
        self.red = self.red.clamp(self.yellow + 1, 99);
        self
    }
}

/// Test runs use their own folder. The release version can't be redirected.
pub fn test_folder() -> Option<PathBuf> {
    if cfg!(debug_assertions) { std::env::var_os("ICPU_TEST_DATA").map(PathBuf::from) } else { None }
}

fn dir() -> PathBuf {
    test_folder().unwrap_or_else(|| dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("icpu-and-more"))
}

pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    let path = dir().join(name);
    // A backup or antivirus can hold the file for a moment. Starting without it would then save over it.
    let mut tries = 0;
    let bytes = loop {
        match fs::read(&path) {
            Ok(b) => break b,
            Err(e) if e.kind() != io::ErrorKind::NotFound && tries < 20 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(_) => return T::default(),
        }
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        // Keep a file that can't be read, then start fresh.
        let _ = fs::rename(&path, path.with_extension("broken.json"));
        T::default()
    })
}

/// Writes to a second file first, so a crash never leaves half a file.
pub fn save<T: Serialize>(name: &str, value: &T) -> io::Result<()> {
    let path = dir().join(name);
    fs::create_dir_all(dir())?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&tmp, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_out_of_range_are_brought_in_and_old_files_still_load() {
        let s = serde_json::from_str::<Settings>(r#"{"theme":"Abyss","size":900,"opacity":0,"yellow":95,"red":20}"#).unwrap().tidy();
        assert_eq!((s.theme.as_str(), s.size, s.opacity, s.yellow, s.red, s.on_top), ("Abyss", 150, 40, 95, 96, true));
        assert_eq!(Settings::default().tidy(), Settings::default());
    }
}
