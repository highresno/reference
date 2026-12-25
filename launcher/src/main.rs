//! Starts the installed app, and puts a new version in place while the app is closed.
//!
//! It lies in the update home beside `state.json`:
//!
//! - `reference-launcher [files]` starts `app/current`. The shortcuts point here.
//! - `reference-launcher --swap` is started by the app when a new build lies in `app/staged`. It waits
//!   until every window is closed, swaps the builds, opens the boards that were open, and waits for the
//!   new build to say that it is well. If it does not, the build before comes back and the commit is
//!   flagged.
#![windows_subsystem = "windows"]

use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const WAIT_FOR_EXIT: Duration = Duration::from_secs(15 * 60);
const WAIT_FOR_HEALTH: Duration = Duration::from_secs(30);

type Result<T> = std::result::Result<T, String>;

fn main() {
    let Some(home) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else { return };
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = if args.first().is_some_and(|a| a == "--swap") { swap(&home) } else { launch(&home, &args) };
    if let Err(e) = result {
        log(&home, &format!("error: {e}"));
        std::process::exit(1);
    }
}

fn log(home: &Path, line: &str) {
    let dir = home.join("logs");
    let _ = fs::create_dir_all(&dir);
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(dir.join("launcher.log")) {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(f, "[{secs}] {line}");
    }
}

fn exe() -> String {
    format!("reference{}", std::env::consts::EXE_SUFFIX)
}

/// `state.json`. A missing or damaged one never keeps the app from starting: it is written again from
/// what is installed.
fn read_state(home: &Path) -> Value {
    let path = home.join("state.json");
    if let Some(s) = fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        && s["installed"]["channel"].is_string()
    {
        return s;
    }
    log(home, "state.json cannot be read; writing a new one");
    let _ = fs::rename(&path, home.join("state.damaged.json"));
    let stage = read_stage(&home.join("app").join("current")).unwrap_or_default();
    let installed = json!({ "channel": stage["channel"].as_str().unwrap_or("experimental"), "commit": stage["commit"].as_str().unwrap_or_default() });
    let state = json!({ "installed": installed, "selected": installed["channel"] });
    if let Err(e) = write_state(home, &state) {
        log(home, &e);
    }
    state
}

fn write_state(home: &Path, state: &Value) -> Result<()> {
    let part = home.join("state.json.launcher");
    fs::write(&part, format!("{state:#}")).and_then(|()| fs::rename(&part, home.join("state.json"))).map_err(|e| format!("state.json: {e}"))
}

/// What a build says about itself.
fn read_stage(build: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(build.join("stage.json")).ok()?).ok()
}

/// Windows holds on to the files of a program for a moment after it has ended.
fn retry<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        match f() {
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(200)),
            r => return r,
        }
    }
}

fn remove(dir: &Path) -> std::io::Result<()> {
    if dir.exists() { retry(|| fs::remove_dir_all(dir)) } else { Ok(()) }
}

fn lock_file(home: &Path, name: &str) -> Result<File> {
    fs::OpenOptions::new().create(true).truncate(false).write(true).open(home.join(name)).map_err(|e| format!("{name}: {e}"))
}

/// A swap that was cut off halfway, by a power cut for one, left no `current`.
fn heal(home: &Path) {
    let apps = home.join("app");
    let current = apps.join("current");
    if current.join(exe()).exists() {
        return;
    }
    for from in ["previous", "failed"] {
        let from = apps.join(from);
        if from.join(exe()).exists() {
            log(home, &format!("no app was in place; taking {}", from.display()));
            let _ = remove(&current);
            if fs::rename(&from, &current).is_ok() {
                // what is said to be installed is what is there now
                if let Some(stage) = read_stage(&current) {
                    let mut state = read_state(home);
                    state["installed"] = json!({ "channel": stage["channel"], "commit": stage["commit"] });
                    let _ = write_state(home, &state);
                }
                return;
            }
        }
    }
}

fn start(home: &Path, args: &[std::ffi::OsString]) -> Result<Child> {
    let app = home.join("app").join("current").join(exe());
    Command::new(&app).args(args).stdin(Stdio::null()).spawn().map_err(|e| format!("could not start {}: {e}", app.display()))
}

fn launch(home: &Path, args: &[std::ffi::OsString]) -> Result<()> {
    let swapping = lock_file(home, "swap.lock")?;
    if swapping.try_lock().is_err() {
        // a new version is on its way in, and it opens the app by itself
        if args.is_empty() {
            return Ok(());
        }
        swapping.lock().map_err(|e| e.to_string())?;
    }
    heal(home);
    let _ = swapping.unlock();
    start(home, args).map(|_| ())
}

/// The boards that were open when the windows closed, as arguments for one window each.
fn take_reopen(home: &Path) -> Vec<Vec<std::ffi::OsString>> {
    let dir = home.join("reopen");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    let mut out: Vec<Vec<std::ffi::OsString>> =
        files.iter().filter_map(|f| serde_json::from_slice::<Vec<String>>(&fs::read(f).ok()?).ok()).map(|a| a.into_iter().map(Into::into).collect()).collect();
    let _ = fs::remove_dir_all(&dir);
    // an empty window is only worth opening when it is the only one
    if out.iter().any(|a| !a.is_empty()) {
        out.retain(|a| !a.is_empty());
    } else {
        out = vec![vec![]];
    }
    out
}

fn swap(home: &Path) -> Result<()> {
    let one = lock_file(home, "swap.lock")?;
    if one.try_lock().is_err() {
        log(home, "a swap is under way already");
        return Ok(());
    }
    log(home, "waiting for the app to close");
    // every window holds a share of this lock until it ends
    let running = lock_file(home, "running.lock")?;
    let until = Instant::now() + WAIT_FOR_EXIT;
    while running.try_lock().is_err() {
        if Instant::now() > until {
            let _ = fs::remove_file(home.join("restart"));
            log(home, "the app did not close; nothing was changed");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = running.unlock();
    drop(running);
    let _ = fs::remove_file(home.join("restart"));

    let windows = take_reopen(home);
    let result = install(home, &windows[0]);
    if let Err(e) = &result {
        log(home, &format!("error: {e}"));
        heal(home);
        start(home, &windows[0])?;
    }
    for w in &windows[1..] {
        start(home, w)?;
    }
    result
}

/// Swaps the builds and starts the new one. When it is not well, everything is as before.
fn install(home: &Path, args: &[std::ffi::OsString]) -> Result<()> {
    let apps = home.join("app");
    let (current, previous, staged, failed) = (apps.join("current"), apps.join("previous"), apps.join("staged"), apps.join("failed"));
    let stage = read_stage(&staged).ok_or("there is no new build")?;
    let commit = stage["commit"].as_str().unwrap_or_default().to_string();
    if !staged.join(exe()).exists() || commit.is_empty() {
        return Err("the new build is not whole".into());
    }
    log(home, &format!("putting {commit} in place"));
    let before = read_state(home);

    remove(&previous).map_err(|e| format!("the build before could not be removed: {e}"))?;
    retry(|| fs::rename(&current, &previous)).map_err(|e| format!("the current build could not be moved: {e}"))?;
    if let Err(e) = retry(|| fs::rename(&staged, &current)) {
        let _ = retry(|| fs::rename(&previous, &current));
        return Err(format!("the new build could not be moved in: {e}"));
    }
    let mut state = before.clone();
    state["previous"] = before["installed"].clone();
    state["installed"] = json!({ "channel": stage["channel"], "commit": commit });
    write_state(home, &state)?;

    let health = home.join("health").join(&commit);
    let _ = fs::remove_file(&health);
    let well = match start(home, args) {
        Ok(mut child) => {
            let until = Instant::now() + WAIT_FOR_HEALTH;
            loop {
                if health.exists() {
                    break true;
                }
                // closed by hand at once is not a crash
                if let Ok(Some(status)) = child.try_wait() {
                    break status.success();
                }
                if Instant::now() > until {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        Err(e) => {
            log(home, &e);
            false
        }
    };
    // the app may have written its own settings into it meanwhile
    let mut state = read_state(home);
    if well {
        state["event"] = json!({ "kind": "updated", "commit": commit, "message": stage["message"] });
        write_state(home, &state)?;
        log(home, &format!("updated to {commit}"));
        return Ok(());
    }

    log(home, &format!("{commit} crashed on launch; going back"));
    remove(&failed).map_err(|e| e.to_string())?;
    retry(|| fs::rename(&current, &failed)).map_err(|e| format!("the crashed build could not be moved: {e}"))?;
    if let Err(e) = retry(|| fs::rename(&previous, &current)) {
        let _ = retry(|| fs::rename(&failed, &current));
        return Err(format!("the build before could not be put back: {e}"));
    }
    state["installed"] = before["installed"].clone();
    state["previous"] = Value::Null;
    let mut flagged = state["flagged"].as_array().cloned().unwrap_or_default();
    flagged.push(json!(commit));
    state["flagged"] = json!(flagged);
    state["event"] = json!({ "kind": "crashed", "commit": commit, "back_to": before["installed"]["commit"] });
    write_state(home, &state)?;
    start(home, args)?;
    let _ = remove(&failed);
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// A home with an installed build `old` and a new one that does `script`.
    fn home(name: &str, script: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("reference-launcher-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        for (dir, commit, script) in [("current", "old", "true"), ("staged", "new", script)] {
            let dir = home.join("app").join(dir);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("stage.json"), json!({ "channel": "experimental", "commit": commit, "message": "m" }).to_string()).unwrap();
            let app = dir.join(exe());
            fs::write(&app, format!("#!/bin/sh\nH={}\nmkdir -p $H/health\necho \"{commit} $@\" >> $H/started\n{script}\n", home.display())).unwrap();
            fs::set_permissions(&app, fs::Permissions::from_mode(0o755)).unwrap();
        }
        write_state(&home, &json!({ "installed": { "channel": "stable", "commit": "old" }, "selected": "experimental", "auto_update": true })).unwrap();
        home
    }
    fn started(home: &Path) -> String {
        std::thread::sleep(Duration::from_millis(300));
        fs::read_to_string(home.join("started")).unwrap_or_default()
    }

    #[test]
    fn a_build_that_is_well_takes_over_and_opens_the_same_boards() {
        let home = home("well", "touch $H/health/new; sleep 1");
        fs::create_dir_all(home.join("reopen")).unwrap();
        fs::write(home.join("reopen/1"), r#"["/a b.refboard"]"#).unwrap();
        fs::write(home.join("reopen/2"), "[]").unwrap();
        fs::write(home.join("reopen/3"), r#"["/c.refboard"]"#).unwrap();
        swap(&home).unwrap();
        let s = read_state(&home);
        assert_eq!((s["installed"]["commit"].as_str(), s["previous"]["commit"].as_str(), s["event"]["kind"].as_str()), (Some("new"), Some("old"), Some("updated")));
        assert_eq!(s["auto_update"], true);
        assert_eq!(started(&home), "new /a b.refboard\nnew /c.refboard\n");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_build_that_crashes_is_taken_out_and_flagged() {
        let home = home("crash", "exit 101");
        swap(&home).unwrap();
        let s = read_state(&home);
        assert_eq!((s["installed"]["commit"].as_str(), s["installed"]["channel"].as_str(), s["event"]["kind"].as_str()), (Some("old"), Some("stable"), Some("crashed")));
        assert_eq!(s["flagged"], json!(["new"]));
        assert_eq!(started(&home), "new \nold \n");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn without_a_new_build_the_app_opens_again() {
        let home = home("none", "");
        fs::remove_dir_all(home.join("app/staged")).unwrap();
        assert!(swap(&home).is_err());
        assert_eq!(started(&home), "old \n");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_swap_that_was_cut_off_is_put_right() {
        let home = home("cut", "");
        fs::rename(home.join("app/current"), home.join("app/previous")).unwrap();
        fs::write(home.join("state.json"), "{ half").unwrap();
        launch(&home, &[]).unwrap();
        assert_eq!(started(&home), "old \n");
        assert_eq!(read_state(&home)["installed"]["commit"], "old");
        let _ = fs::remove_dir_all(&home);
    }
}
