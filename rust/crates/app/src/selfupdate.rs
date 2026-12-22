//! Putting a downloaded, verified installer in place of the running app
//! (`mac-swap-update.ts`, and electron-updater's Windows and Linux installs).
//!
//! `stage` does the slow part while the app runs: the new Mac app is copied out
//! of its disk image and checked, the new AppImage is made ready, both beside
//! the old one so the swap is two renames. `apply` runs as the app exits. The
//! rule is the Electron app's: whatever fails, there is still a CardMirror to
//! open. Where the app can't replace itself (a .deb or pacman install, an app
//! run from the disk image or a folder it may not write to) `stage` says None,
//! and the installer is opened instead.

use std::path::{Path, PathBuf};
use std::process::Command;

const BUNDLE_ID: &str = "com.cardmirror.native";

#[derive(Clone, Debug, PartialEq)]
pub enum Staged {
    /// `new` (a file or an app folder) takes the place of `old`.
    Swap { new: PathBuf, old: PathBuf },
    /// The Windows installer, which waits for the app to be gone.
    Setup(PathBuf),
}

/// Get `installer` ready to replace the running app, or None where it can't.
pub fn stage(installer: &Path) -> Result<Option<Staged>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if cfg!(target_os = "macos") {
        match mac_bundle(&exe) {
            Some(app) => stage_mac(installer, &app).map(Some),
            None => Ok(None),
        }
    } else if cfg!(target_os = "windows") {
        // The installer puts its uninstaller beside the app.
        let installed = exe.parent().is_some_and(|d| d.join("uninstall.exe").is_file());
        Ok(installed.then(|| Staged::Setup(installer.to_path_buf())))
    } else {
        // Set by the AppImage runtime: the file that was opened.
        match std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file()) {
            Some(image) => Ok(stage_file(installer, &image).ok()),
            None => Ok(None),
        }
    }
}

/// The app folder `exe` runs from, if it can be replaced: a real one, not on a
/// disk image or macOS's read-only copy, in a folder this user can write to.
fn mac_bundle(exe: &Path) -> Option<PathBuf> {
    let app = exe.parent()?.parent()?.parent()?;
    let text = app.to_string_lossy();
    if app.extension()? != "app" || text.contains("/AppTranslocation/") || text.starts_with("/Volumes/") {
        return None;
    }
    let probe = beside(app, "write-test");
    std::fs::create_dir(&probe).ok()?;
    let _ = std::fs::remove_dir(&probe);
    Some(app.to_path_buf())
}

/// A hidden neighbor of `p`, on the same disk so a rename moves it.
fn beside(p: &Path, what: &str) -> PathBuf {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    p.with_file_name(format!(".{name}.{what}"))
}

fn remove(p: &Path) {
    let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
}

fn run(cmd: &mut Command, what: &str) -> Result<String, String> {
    let out = cmd.output().map_err(|e| format!("couldn't {what}: {e}"))?;
    if !out.status.success() {
        return Err(format!("couldn't {what}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Copy the app out of `dmg` to beside `app`, and check it is CardMirror
/// Native with its signature whole.
fn stage_mac(dmg: &Path, app: &Path) -> Result<Staged, String> {
    let new = beside(app, "update");
    remove(&new);
    let mount = std::env::temp_dir().join(format!("cardmirror-update-{}", std::process::id()));
    std::fs::create_dir_all(&mount).map_err(|e| e.to_string())?;
    run(Command::new("hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(dmg), "open the disk image")?;
    let copied = (|| {
        let inside = std::fs::read_dir(&mount).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "app")).ok_or("the disk image holds no app")?;
        run(Command::new("ditto").arg(&inside).arg(&new), "copy the new version")?;
        let id = run(Command::new("plutil").args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"]).arg(new.join("Contents/Info.plist")), "read the new version")?;
        if id != BUNDLE_ID {
            return Err(format!("the disk image holds a different app ({id})"));
        }
        run(Command::new("codesign").args(["--verify", "--deep", "--strict"]).arg(&new), "verify the new version")?;
        Ok(Staged::Swap { new: new.clone(), old: app.to_path_buf() })
    })();
    if run(Command::new("hdiutil").arg("detach").arg(&mount), "close the disk image").is_err() {
        let _ = Command::new("hdiutil").args(["detach", "-force"]).arg(&mount).output();
    }
    let _ = std::fs::remove_dir(&mount);
    if copied.is_err() {
        remove(&new);
    }
    copied
}

/// Copy `installer` to beside `image`, ready to run.
fn stage_file(installer: &Path, image: &Path) -> Result<Staged, String> {
    let new = beside(image, "update");
    std::fs::copy(installer, &new).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    Ok(Staged::Swap { new, old: image.to_path_buf() })
}

/// Put `new` in `old`'s place. If that fails, `old` is back where it was.
fn swap(new: &Path, old: &Path) -> Result<(), String> {
    let aside = beside(old, "previous");
    remove(&aside);
    if !new.exists() {
        return Err("the new version is gone".into());
    }
    std::fs::rename(old, &aside).map_err(|e| format!("couldn't move the old version aside: {e}"))?;
    if let Err(e) = std::fs::rename(new, old) {
        let _ = std::fs::rename(&aside, old);
        return Err(format!("couldn't move the new version in: {e}"));
    }
    remove(&aside);
    Ok(())
}

/// As the app exits: install, and open the new version if `reopen`.
pub fn apply(staged: &Staged, reopen: bool) -> Result<(), String> {
    match staged {
        Staged::Swap { new, old } => {
            let done = swap(new, old);
            // The person asked for a restart: they get one, new version or old.
            if reopen {
                let mut c = if cfg!(target_os = "macos") {
                    let mut c = Command::new("open");
                    c.arg("-n");
                    c
                } else {
                    Command::new(old)
                };
                if cfg!(target_os = "macos") {
                    c.arg(old);
                }
                // The old AppImage's own surroundings aren't the new one's.
                for v in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
                    c.env_remove(v);
                }
                c.spawn().map_err(|e| e.to_string())?;
            }
            done
        }
        Staged::Setup(exe) => {
            // It gives up if the app vanishes while it is closing it, so it
            // starts once the app is gone. `/P`: only a progress bar; `/S`:
            // nothing; `/R`: open the app after.
            let args = if reopen { "'/P','/R'" } else { "'/S'" };
            let script = format!(
                "Wait-Process -Id {} -Timeout 60 -ErrorAction SilentlyContinue; Start-Process -FilePath '{}' -ArgumentList {args}",
                std::process::id(),
                exe.to_string_lossy().replace('\'', "''")
            );
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            }
            c.spawn().map(|_| ()).map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cm-selfupdate-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_staged_file_takes_the_old_ones_place_and_name() {
        let d = dir("file");
        let (image, installer) = (d.join("CardMirror.AppImage"), d.join("CardMirror-Native_9.9.9.AppImage"));
        std::fs::write(&image, "old").unwrap();
        std::fs::write(&installer, "new").unwrap();
        let s = stage_file(&installer, &image).unwrap();
        assert_eq!(std::fs::read(&image).unwrap(), b"old", "nothing changes until the app exits");
        apply(&s, false).unwrap();
        assert_eq!(std::fs::read(&image).unwrap(), b"new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&image).unwrap().permissions().mode() & 0o777, 0o755);
        }
        // Only the app and the download are left.
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_swap_that_cant_finish_leaves_the_old_app() {
        let d = dir("gone");
        let old = d.join("CardMirror Native.app");
        std::fs::create_dir_all(old.join("Contents")).unwrap();
        let err = swap(&d.join("missing"), &old).unwrap_err();
        assert!(err.contains("gone"), "{err}");
        assert!(old.join("Contents").is_dir());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_app_that_isnt_an_installed_bundle_is_left_alone() {
        assert_eq!(mac_bundle(Path::new("/usr/local/bin/cardmirror-native")), None);
        assert_eq!(mac_bundle(Path::new("/Volumes/CardMirror Native/CardMirror Native.app/Contents/MacOS/cardmirror-native")), None);
        assert_eq!(mac_bundle(Path::new("/private/var/folders/x/AppTranslocation/Y/d/CardMirror Native.app/Contents/MacOS/cardmirror-native")), None);
        let d = dir("bundle");
        let app = d.join("CardMirror Native.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        assert_eq!(mac_bundle(&app.join("Contents/MacOS/cardmirror-native")), Some(app));
        let _ = std::fs::remove_dir_all(&d);
    }
}
