use super::release::Package;
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

type Result<T> = std::result::Result<T, String>;
struct Stage {
    dir: PathBuf,
    preserve: bool,
}
impl Stage {
    fn create(parent: &Path) -> Result<Self> {
        let mut random = [0u8; 16];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| "Cannot prepare private update folder.")?;
        let dir = parent.join(format!(
            ".haven-update-{:032x}",
            u128::from_be_bytes(random)
        ));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir).map_err(|_| {
            "Cannot write beside Haven. Move it to a writable folder or install from Releases."
        })?;
        Ok(Self {
            dir,
            preserve: false,
        })
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if !self.preserve {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}
// Staging beside the target keeps both renames on the same volume. If a
// restore itself fails, keep the original and report its path to the user.
fn replace(
    stage: &mut Stage,
    target: &Path,
    next: &Path,
    launch: impl FnOnce(&Path) -> bool,
) -> Result<()> {
    let old = stage.dir.join("previous");
    fs::rename(target, &old).map_err(|_| {
        "Haven couldn’t move the existing installation. Close other copies and try again."
    })?;
    stage.preserve = true;
    let swapped = fs::rename(next, target).is_ok();
    if swapped && launch(target) {
        stage.preserve = false;
        return Ok(());
    }
    if (!swapped || fs::rename(target, next).is_ok()) && fs::rename(&old, target).is_ok() {
        stage.preserve = false;
        Err("Couldn’t launch the update. The previous installation was restored.".into())
    } else {
        Err(format!(
            "Could not restore the previous installation. It is saved at {}",
            old.display()
        ))
    }
}
#[cfg(target_os = "macos")]
fn target(exe: &Path) -> Result<PathBuf> {
    let app = exe
        .ancestors()
        .nth(3)
        .ok_or("Run Haven from its application bundle.")?;
    if app.extension().is_none_or(|s| s != "app") || exe != app.join("Contents/MacOS/haven-native")
    {
        return Err(
            "Use the packaged Haven Native.app from Releases to enable installation.".into(),
        );
    }
    if app.starts_with("/Volumes")
        || app
            .components()
            .any(|c| c.as_os_str() == "AppTranslocation")
    {
        return Err("Copy Haven Native.app to Applications, open it there and check again.".into());
    }
    Ok(app.to_owned())
}
#[cfg(not(target_os = "macos"))]
fn target(exe: &Path) -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    if exe.starts_with("/usr/bin")
        || exe.starts_with("/opt")
        || exe.starts_with("/app")
        || exe.starts_with("/nix")
    {
        return Err(
            "This installation is managed by your system. Download the new package from Releases."
                .into(),
        );
    }
    if exe.components().any(|c| c.as_os_str() == "target") {
        return Err("Use a packaged build to install updates.".into());
    }
    Ok(exe.to_path_buf())
}
#[cfg(target_os = "macos")]
fn prepare(stage: &Stage, bytes: &[u8]) -> Result<(PathBuf, PathBuf)> {
    let zip = stage.dir.join("release.zip");
    fs::write(&zip, bytes).map_err(|_| "Cannot stage the release archive.")?;
    if !Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(&zip)
        .arg(&stage.dir)
        .status()
        .is_ok_and(|s| s.success())
    {
        return Err("Cannot extract the signed update.".into());
    }
    let app = stage.dir.join("Haven Native.app");
    let executable = app.join("Contents/MacOS/haven-native");
    if !app.is_dir()
        || app.is_symlink()
        || !executable.is_file()
        || executable.is_symlink()
        || !Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&app)
            .status()
            .is_ok_and(|s| s.success())
    {
        return Err("macOS could not verify the application bundle.".into());
    }
    Ok((app, executable))
}
#[cfg(target_os = "linux")]
fn prepare(stage: &Stage, bytes: &[u8]) -> Result<(PathBuf, PathBuf)> {
    use std::os::unix::fs::PermissionsExt;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let output = stage.dir.join("haven-native");
    let err = "Invalid Linux update archive.";
    for entry in archive.entries().map_err(|_| err)? {
        let mut entry = entry.map_err(|_| err)?;
        if entry.path_bytes().as_ref() != b"haven-native" {
            continue;
        }
        if !entry.header().entry_type().is_file()
            || entry.size() == 0
            || entry.size() > 256 * 1024 * 1024
        {
            return Err(err.into());
        }
        let mut file = fs::File::create_new(&output).map_err(|_| err)?;
        if std::io::copy(&mut entry, &mut file).map_err(|_| err)? != entry.size() {
            return Err(err.into());
        }
        file.sync_all().map_err(|_| err)?;
        file.set_permissions(fs::Permissions::from_mode(0o755))
            .map_err(|_| err)?;
    }
    if !output.is_file() {
        return Err(err.into());
    }
    Ok((output.clone(), output))
}
#[cfg(target_os = "windows")]
fn prepare(stage: &Stage, bytes: &[u8]) -> Result<(PathBuf, PathBuf)> {
    let next = stage.dir.join("haven-native.exe");
    fs::write(&next, bytes).map_err(|_| "Cannot stage the Windows executable.")?;
    Ok((next.clone(), next))
}
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn prepare(_: &Stage, _: &[u8]) -> Result<(PathBuf, PathBuf)> {
    Err("Download a release for this platform manually.".into())
}

pub fn install(package: &Package) -> Result<()> {
    package.update.verify(&package.bytes)?;
    let exe = std::env::current_exe().map_err(|_| "Unable to locate the current installation.")?;
    let target = target(&exe)?;
    let mut stage = Stage::create(target.parent().ok_or("Missing application directory.")?)?;
    let (next, test) = prepare(&stage, &package.bytes)?;
    if !Command::new(test)
        .arg("--update-health-check")
        .arg(package.update.version.to_string())
        .status()
        .is_ok_and(|s| s.success())
    {
        return Err(
            "The new executable could not start on this computer. Nothing was replaced.".into(),
        );
    }
    replace(&mut stage, &target, &next, |path| {
        #[cfg(target_os = "macos")]
        {
            Command::new("/usr/bin/open")
                .arg("-n")
                .arg(path)
                .status()
                .is_ok_and(|s| s.success())
        }
        #[cfg(not(target_os = "macos"))]
        {
            Command::new(path).spawn().is_ok()
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn swap_restores_old_copy_on_launch_failure() {
        let temp = Stage::create(&std::env::temp_dir()).unwrap();
        let mut stage = Stage::create(&temp.dir).unwrap();
        let target = temp.dir.join("app");
        let next = stage.dir.join("next");
        fs::write(&target, b"old").unwrap();
        assert!(replace(&mut stage, &target, &next, |_| true).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old");
        fs::write(&next, b"new").unwrap();
        assert!(replace(&mut stage, &target, &next, |_| false).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert!(!stage.preserve);
        replace(&mut stage, &target, &next, |p| {
            fs::read(p).unwrap() == b"new"
        })
        .unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn no_in_place_install_in_disk_image_or_development_tree() {
        assert!(target(Path::new(
            "/Volumes/Haven/Haven Native.app/Contents/MacOS/haven-native"
        ))
        .is_err());
        assert!(target(Path::new(
            "/Applications/Haven Native.app/Contents/MacOS/haven-native"
        ))
        .is_ok());
        assert!(target(Path::new("/work/target/debug/haven-native")).is_err());
    }
}
