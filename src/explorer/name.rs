//! The name a file is saved under.

/// What is wrong with it, said so that it can be put right. None = it can be used.
pub fn trouble(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if name.contains(|c: char| "\\/:*?\"<>|".contains(c) || c.is_control()) {
        Some("Remove \\ / : * ? \" < > |")
    } else if name.ends_with('.') {
        Some("Remove the dot at the end")
    } else if name.chars().count() > 120 {
        Some("Make it shorter")
    } else if !name.is_empty() && crate::paths::safe_name(name) != name {
        Some("Windows keeps this name for itself")
    } else {
        None
    }
}

/// The name without the ending, also when that was typed.
pub fn stem<'a>(name: &'a str, ext: &str) -> &'a str {
    let name = name.trim();
    match name.rsplit_once('.') {
        Some((stem, e)) if e.eq_ignore_ascii_case(ext) && !stem.trim().is_empty() => stem.trim_end(),
        _ => name,
    }
}

/// The next or the previous version: `Board v02` after `Board` or `Board v01`. None = there is none before it.
pub fn version(name: &str, up: bool) -> Option<String> {
    let name = name.trim();
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &name[base.len()..];
    // a year or a date at the end is part of the name; only a short number is a version
    let numbered = !digits.is_empty() && digits.len() <= 3;
    if !numbered {
        return up.then(|| format!("{} v02", if name.is_empty() { "Untitled" } else { name }));
    }
    let n: u32 = digits.parse().ok()?;
    let n = if up { n + 1 } else { n.checked_sub(1).filter(|n| *n > 0)? };
    Some(format!("{base}{n:0width$}", width = digits.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_go_up_and_down() {
        assert_eq!(version("Nike", true).as_deref(), Some("Nike v02"));
        assert_eq!(version("Nike v02", true).as_deref(), Some("Nike v03"));
        assert_eq!(version("Nike v09", true).as_deref(), Some("Nike v10"));
        assert_eq!(version("Nike 99", true).as_deref(), Some("Nike 100"));
        assert_eq!(version("Nike v02", false).as_deref(), Some("Nike v01"));
        assert_eq!(version("Nike v01", false), None);
        assert_eq!(version("Nike", false), None);
        assert_eq!(version("Summer 2026", true).as_deref(), Some("Summer 2026 v02"));
        assert_eq!(version("", true).as_deref(), Some("Untitled v02"));
    }

    #[test]
    fn names_windows_refuses_are_stopped() {
        assert_eq!(trouble("Nike v02"), None);
        assert_eq!(trouble("Blåbær ø 1.2"), None);
        for bad in ["a/b", "a:b", "what?", "con", "LPT1", "ends."] {
            assert!(trouble(bad).is_some(), "{bad}");
        }
        assert_eq!(stem("Nike.RefBoard", "refboard"), "Nike");
        assert_eq!(stem(" Nike 1.2 ", "refboard"), "Nike 1.2");
        assert_eq!(stem(".refboard", "refboard"), ".refboard");
    }
}
