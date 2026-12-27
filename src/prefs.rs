//! What the app remembers between runs, apart from the boards.

use crate::explorer::Settings as Explorer;
use crate::ink::pen::Settings as Pen;
use crate::keymap::Overrides;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const RECENT: usize = 12;
const FOLDERS: usize = 6;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Values {
    pub dark: bool,
    pub on_top: bool,
    pub opacity: f32,
    /// The pictures stay solid when the window is see-through.
    pub background_only: bool,
    pub keys: Overrides,
    pub recent: Vec<PathBuf>,
    pub folders: Vec<PathBuf>,
    pub panel: bool,
    /// Its width when it is open.
    pub panel_width: f32,
    pub explorer: Explorer,
    pub pen: Pen,
}
impl Default for Values {
    fn default() -> Self {
        Self {
            dark: true,
            on_top: true,
            opacity: 1.0,
            background_only: false,
            keys: Overrides::default(),
            recent: vec![],
            folders: vec![],
            panel: false,
            panel_width: crate::theme::PANEL,
            explorer: Explorer::default(),
            pen: Pen::default(),
        }
    }
}

/// The settings of this window, and how they were when they were last read or written. Several
/// windows share the file, so only what this one changed is written.
#[derive(Clone, Default)]
pub struct Prefs {
    now: Values,
    known: Values,
}
impl std::ops::Deref for Prefs {
    type Target = Values;
    fn deref(&self) -> &Values {
        &self.now
    }
}
impl std::ops::DerefMut for Prefs {
    fn deref_mut(&mut self) -> &mut Values {
        &mut self.now
    }
}

impl Prefs {
    fn file() -> PathBuf {
        crate::paths::data().join("settings.json")
    }
    fn read() -> Values {
        std::fs::read(Self::file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn load() -> Self {
        let now = Self::read();
        Self { known: now.clone(), now }
    }
    pub fn save(&mut self) {
        if self.now == self.known {
            return;
        }
        let out = merge(&self.now, &self.known, Self::read());
        let part = Self::file().with_extension(format!("{}.part", std::process::id()));
        if let Ok(b) = serde_json::to_vec_pretty(&out)
            && std::fs::write(&part, b).is_ok()
            && std::fs::rename(part, Self::file()).is_ok()
        {
            self.now.recent = out.recent;
            self.now.folders = out.folders;
            self.known = self.now.clone();
        }
    }
    pub fn used(&mut self, path: &std::path::Path) {
        self.now.recent.retain(|p| p != path);
        self.now.recent.insert(0, path.into());
        self.now.recent.truncate(RECENT);
        if let Some(d) = path.parent() {
            self.now.folders.retain(|p| p != d);
            self.now.folders.insert(0, d.into());
            self.now.folders.truncate(FOLDERS);
        }
        self.save();
    }
}

/// `disk` with what changed from `known` to `now`.
fn merge(now: &Values, known: &Values, disk: Values) -> Values {
    fn pick<T: Clone + PartialEq>(now: &T, known: &T, disk: T) -> T {
        if now == known { disk } else { now.clone() }
    }
    fn list(now: &[PathBuf], known: &[PathBuf], disk: Vec<PathBuf>, most: usize) -> Vec<PathBuf> {
        if now == known {
            return disk;
        }
        // what another window added stays, what this one removed goes
        let others: Vec<PathBuf> = disk.into_iter().filter(|p| !now.contains(p) && !known.contains(p)).collect();
        let mut out = now.to_vec();
        let at = out.len().min(1);
        out.splice(at..at, others);
        out.truncate(most);
        out
    }
    Values {
        dark: pick(&now.dark, &known.dark, disk.dark),
        on_top: pick(&now.on_top, &known.on_top, disk.on_top),
        opacity: pick(&now.opacity, &known.opacity, disk.opacity),
        background_only: pick(&now.background_only, &known.background_only, disk.background_only),
        keys: pick(&now.keys, &known.keys, disk.keys),
        recent: list(&now.recent, &known.recent, disk.recent, RECENT),
        folders: list(&now.folders, &known.folders, disk.folders, FOLDERS),
        panel: pick(&now.panel, &known.panel, disk.panel),
        panel_width: pick(&now.panel_width, &known.panel_width, disk.panel_width),
        explorer: Explorer {
            // in the order of the window that changed them last
            pins: pick(&now.explorer.pins, &known.explorer.pins, disk.explorer.pins),
            side: pick(&now.explorer.side, &known.explorer.side, disk.explorer.side),
            tile: pick(&now.explorer.tile, &known.explorer.tile, disk.explorer.tile),
            views: pick(&now.explorer.views, &known.explorer.views, disk.explorer.views),
        },
        pen: pick(&now.pen, &known.pen, disk.pen),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_windows_keep_each_others_settings() {
        let known = Values::default();
        let mine = Values { panel: true, recent: vec!["a".into()], ..known.clone() };
        let disk = Values { dark: false, recent: vec!["b".into()], ..known.clone() };
        let out = merge(&mine, &known, disk);
        assert!(out.panel && !out.dark);
        assert_eq!(out.recent, [PathBuf::from("a"), PathBuf::from("b")]);
    }
}
