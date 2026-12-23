//! Files on disk: settings and slow moments. They stay on this PC.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{fs, io, path::PathBuf};

macro_rules! choice {
    ($name:ident { $first:ident $(, $rest:ident)* }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { #[default] $first $(, $rest)* }
    };
}
choice!(Look { Standard, Glance });
choice!(Place { Front, Normal, Behind });
// Corners are named by their edges: "tl" is top left.
choice!(Corner { Free, Tl, Tr, Bl, Br });
choice!(Figure { Cpu, Memory, Gpu });

const FIGURES: [Figure; 3] = [Figure::Cpu, Figure::Memory, Figure::Gpu];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    /// "system", "dark" or "light".
    pub mode: String,
    pub view: Look,
    pub emblem: bool,
    /// The busiest program, under each figure.
    pub busiest: bool,
    /// The figures, top to bottom, and the ones left out.
    pub order: Vec<Figure>,
    pub off: Vec<Figure>,
    pub lock_layout: bool,
    pub place: Place,
    /// While it's kept behind other windows, the mouse brings it forward.
    pub peek: bool,
    pub corner: Corner,
    pub lock_position: bool,
    /// Clicks go to whatever is behind the widget unless Ctrl is held.
    pub click_through: bool,
    /// The most solid it is then.
    pub click_opacity: u32,
    /// Percent.
    pub size: u32,
    pub opacity: u32,
    /// Fainter once the mouse has been away for `fade_after` seconds.
    pub fade: bool,
    pub fade_opacity: u32,
    pub fade_after: u32,
    /// The percentages where a figure turns yellow and red.
    pub yellow: u32,
    pub red: u32,
    pub start_with_windows: bool,
    /// Top-left corner of the closed widget, in screen pixels.
    pub position: Option<(i32, i32)>,
    /// Version 0.1.0 had this in place of `place`.
    #[serde(skip_serializing)]
    pub on_top: Option<bool>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "Clean Slate".into(),
            mode: "system".into(),
            view: Look::Standard,
            emblem: true,
            busiest: true,
            order: FIGURES.into(),
            off: vec![],
            lock_layout: true,
            place: Place::Front,
            peek: true,
            corner: Corner::Free,
            lock_position: false,
            click_through: false,
            click_opacity: 50,
            size: 100,
            opacity: 100,
            fade: true,
            fade_opacity: 40,
            fade_after: 5,
            yellow: 75,
            red: 90,
            start_with_windows: false,
            position: None,
            on_top: None,
        }
    }
}

impl Settings {
    /// Bring figures from a page or an edited file into range.
    pub fn tidy(mut self) -> Self {
        if self.on_top.take() == Some(false) {
            self.place = Place::Normal;
        }
        let mut order = vec![];
        for f in self.order.into_iter().chain(FIGURES) {
            if !order.contains(&f) {
                order.push(f);
            }
        }
        self.order = order;
        if FIGURES.iter().all(|f| self.off.contains(f)) {
            self.off.clear();
        }
        self.size = self.size.clamp(75, 200);
        self.opacity = self.opacity.clamp(30, 100);
        // Never so faint that it can't be found again.
        self.click_opacity = self.click_opacity.clamp(15, 100);
        self.fade_opacity = self.fade_opacity.clamp(15, 100);
        self.fade_after = self.fade_after.clamp(1, 60);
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
        assert_eq!((s.theme.as_str(), s.size, s.opacity, s.yellow, s.red, s.place), ("Abyss", 200, 30, 95, 96, Place::Front));
        assert_eq!(Settings::default().tidy(), Settings::default());
        // From 0.1.0. Once read, the old name isn't written again.
        let s = serde_json::from_str::<Settings>(r#"{"on_top":false}"#).unwrap().tidy();
        assert_eq!(s.place, Place::Normal);
        assert!(!serde_json::to_string(&s).unwrap().contains("on_top"));
    }

    #[test]
    fn every_figure_has_a_place_and_one_always_shows() {
        let s = serde_json::from_str::<Settings>(r#"{"order":["gpu","gpu"],"off":["cpu","memory","gpu"]}"#).unwrap().tidy();
        assert_eq!(s.order, [Figure::Gpu, Figure::Cpu, Figure::Memory]);
        assert!(s.off.is_empty());
    }
}
