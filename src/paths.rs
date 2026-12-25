//! Where the app keeps its own files. The user's boards never live here.

use crate::update::engine::{Channel, State};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folder that `tools/setup.ps1` made, when this is the app installed there: `<home>/app/current/reference.exe`.
pub fn home() -> Option<&'static Path> {
    static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();
    HOME.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let current = exe.parent()?;
        let home = current.parent()?.parent()?;
        (current.ends_with("app/current") && home.join("state.json").exists()).then(|| home.to_path_buf())
    })
    .as_deref()
}

/// Settings and working copies. Each channel has its own, so a new version can never spoil what Stable uses.
pub fn data() -> PathBuf {
    let given = std::env::var_os("REFERENCE_DATA").map(PathBuf::from);
    let base = match (home(), given) {
        (Some(home), given) => {
            static DATA: OnceLock<PathBuf> = OnceLock::new();
            DATA.get_or_init(|| of_channel(&given.unwrap_or_else(local), State::load(home).unwrap_or_default().installed.channel)).clone()
        }
        (None, Some(given)) => given,
        (None, None) => local().join(Channel::Experimental.folder()),
    };
    let _ = std::fs::create_dir_all(&base);
    base
}
fn local() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir)
}
/// The folder of a channel. The first time, it begins as a copy of the other's.
fn of_channel(all: &Path, channel: Channel) -> PathBuf {
    let to = all.join(channel.folder());
    let from = Channel::ALL.into_iter().find(|c| *c != channel).map(|c| all.join(c.folder()));
    if let Some(from) = from.filter(|f| f.exists() && !to.exists()) {
        let _ = std::fs::create_dir_all(&to);
        for name in ["settings.json", "window.ron"] {
            let _ = std::fs::copy(from.join(name), to.join(name));
        }
    }
    to
}

pub fn sub(name: &str) -> PathBuf {
    let dir = data().join(name);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// ffmpeg next to the app or in the update home, else the one on PATH.
pub fn ffmpeg() -> PathBuf {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name)));
    let tools = home().map(|h| h.join("tools").join(name));
    beside.into_iter().chain(tools).find(|p| p.exists()).unwrap_or_else(|| name.into())
}

/// A name that is safe as a file name on Windows.
pub fn safe_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).take(120).collect();
    let s = s.trim().trim_end_matches('.').to_string();
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && stem.ends_with(|c: char| c.is_ascii_digit()));
    if s.is_empty() || reserved { format!("file {s}").trim().to_string() } else { s }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_channel_begins_with_the_settings_of_the_other_and_keeps_its_own() {
        use super::{Channel::*, of_channel};
        let all = std::env::temp_dir().join(format!("reference-channels-{}", std::process::id()));
        let stable = of_channel(&all, Stable);
        std::fs::create_dir_all(&stable).unwrap();
        std::fs::write(stable.join("settings.json"), "1").unwrap();
        let own = of_channel(&all, Experimental).join("settings.json");
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "1");
        std::fs::write(&own, "2").unwrap();
        of_channel(&all, Stable);
        of_channel(&all, Experimental);
        assert_eq!((std::fs::read_to_string(stable.join("settings.json")).unwrap().as_str(), std::fs::read_to_string(own).unwrap().as_str()), ("1", "2"));
        let _ = std::fs::remove_dir_all(&all);
    }

    #[test]
    fn names_from_the_web_cannot_leave_the_folder() {
        assert_eq!(super::safe_name("../../a:b?.png"), ".._.._a_b_.png");
        assert_eq!(super::safe_name("CON.png"), "file CON.png");
        assert_eq!(super::safe_name("  "), "file");
        assert_eq!(super::safe_name(".."), "file");
    }
}
