//! The drives of this computer.

use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Debug)]
pub struct Drive {
    /// `Work (D:)`.
    pub name: String,
    pub free: Option<u64>,
    /// It is known, but does not answer.
    pub offline: bool,
}

/// Where the drives are. Quick: it asks none of them.
#[cfg(windows)]
pub fn drives() -> Vec<PathBuf> {
    use windows::Win32::Storage::FileSystem::GetLogicalDrives;
    // SAFETY: it takes nothing.
    let there = unsafe { GetLogicalDrives() };
    let mut letters: Vec<char> = (0..26u8).filter(|n| there & (1 << n) != 0).map(|n| (b'A' + n) as char).collect();
    letters.extend(remembered());
    letters.sort_unstable();
    letters.dedup();
    letters.into_iter().map(|l| PathBuf::from(format!("{l}:\\"))).collect()
}

/// Letters of network drives, also those that are not connected now.
#[cfg(windows)]
fn remembered() -> Vec<char> {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegEnumKeyW, RegOpenKeyExW};
    let mut key = HKEY::default();
    // SAFETY: the key is only used when it was opened, and closed after.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, windows::core::w!("Network"), None, KEY_READ, &mut key) }.is_err() {
        return vec![];
    }
    let mut out = vec![];
    for n in 0.. {
        let mut name = [0u16; 256];
        // SAFETY: the buffer is as long as it says.
        if unsafe { RegEnumKeyW(key, n, Some(&mut name)) }.is_err() {
            break;
        }
        if let (Some(c), 0) = (char::from_u32(name[0].into()), name[1])
            && c.is_ascii_alphabetic()
        {
            out.push(c.to_ascii_uppercase());
        }
    }
    // SAFETY: opened above.
    let _ = unsafe { RegCloseKey(key) };
    out
}

/// Ask a drive what it is. It can take long when it is on the network. None = there is nothing in it.
#[cfg(windows)]
pub fn look_at_drive(path: &Path) -> Option<Drive> {
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW};
    use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
    const NO_ROOT: u32 = 1;
    const REMOVABLE: u32 = 2;
    const NETWORK: u32 = 4;
    const DISC: u32 = 5;
    let root = windows::core::HSTRING::from(path.as_os_str());
    let letter = path.display().to_string().trim_end_matches('\\').to_string();
    let mut label = [0u16; 261];
    let mut free = 0u64;
    // SAFETY: the strings end in zero and the buffer is as long as it says.
    let (kind, answers, space) = unsafe {
        // an empty card reader must not ask for a card in a window of its own
        let _ = SetThreadErrorMode(SEM_FAILCRITICALERRORS, None);
        let answers = GetVolumeInformationW(&root, Some(&mut label), None, None, None, None).is_ok();
        (GetDriveTypeW(&root), answers, answers && GetDiskFreeSpaceExW(&root, Some(&mut free), None, None).is_ok())
    };
    if !answers && matches!(kind, REMOVABLE | DISC) {
        return None;
    }
    let end = label.iter().position(|c| *c == 0).unwrap_or(0);
    let label = String::from_utf16_lossy(&label[..end]);
    let name = match (label.as_str(), kind) {
        ("", NETWORK | NO_ROOT) => "Network",
        ("", REMOVABLE) => "Removable",
        ("", _) => "Local Disk",
        (l, _) => l,
    };
    Some(Drive { name: format!("{name} ({letter})"), free: space.then_some(free), offline: !answers })
}

#[cfg(not(windows))]
pub fn drives() -> Vec<PathBuf> {
    [dirs::home_dir(), Some("/".into())].into_iter().flatten().collect()
}
#[cfg(not(windows))]
#[allow(clippy::unnecessary_wraps)]
pub fn look_at_drive(path: &Path) -> Option<Drive> {
    let name = if path == Path::new("/") { "Computer" } else { "Home" };
    Some(Drive { name: name.into(), free: None, offline: false })
}
