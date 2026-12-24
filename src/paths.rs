//! Where the app keeps its own files. The user's boards never live here.

use std::path::PathBuf;

pub fn data() -> PathBuf {
    let base = std::env::var_os("REFERENCE_DATA").map(PathBuf::from).unwrap_or_else(|| {
        dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join(if option_env!("REFERENCE_CHANNEL") == Some("main") { "Reference" } else { "Reference Experimental" })
    });
    let _ = std::fs::create_dir_all(&base);
    base
}

pub fn sub(name: &str) -> PathBuf {
    let dir = data().join(name);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// ffmpeg next to the app, else the one on PATH.
pub fn ffmpeg() -> PathBuf {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name))).filter(|p| p.exists()).unwrap_or_else(|| name.into())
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
    fn names_from_the_web_cannot_leave_the_folder() {
        assert_eq!(super::safe_name("../../a:b?.png"), ".._.._a_b_.png");
        assert_eq!(super::safe_name("CON.png"), "file CON.png");
        assert_eq!(super::safe_name("  "), "file");
        assert_eq!(super::safe_name(".."), "file");
    }
}
