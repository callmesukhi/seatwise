//! Per-user installs from already verified native archives. Never run the old executable.

use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{Result, Terminal, managed::hex_digest, write_private_file};

const HOME_WORKSPACE: &str = "Seatwise Workspace";

fn digest(path: &Path) -> Result<String> {
    if !path.symlink_metadata()?.is_file() {
        return Err("expected a regular executable, not a directory or link".into());
    }
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hex_digest(hash.finalize()))
}

fn user_directory(variable: &str) -> Result<PathBuf> {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| format!("expected an absolute {variable} directory").into())
}

fn destination() -> Result<PathBuf> {
    if cfg!(windows) {
        Ok(user_directory("LOCALAPPDATA")?.join("Seatwise/bin"))
    } else {
        Ok(user_directory("HOME")?.join(".local/bin"))
    }
}

pub(super) fn run(
    ui: &mut Terminal<'_>,
    welcome: bool,
    upgrade_from: Option<&str>,
    rollback_to: Option<&str>,
    remove: Option<&str>,
) -> Result<()> {
    let source = env::current_exe()?;
    let binary = format!("seatwise{}", env::consts::EXE_SUFFIX);
    let invalid = "run install from a verified, extracted Seatwise archive";
    let revision = fs::read_to_string(source.with_file_name("REVISION")).map_err(|_| invalid)?;
    let revision = revision.trim_end_matches(['\r', '\n']);
    if source.file_name() != Some(binary.as_ref())
        || revision.len() != 40
        || !revision.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(invalid.into());
    }
    let hash = digest(&source)?;
    if fs::read_to_string(source.with_file_name("BINARY.sha256")).map_err(|_| invalid)?
        != format!("{hash}  {binary}\n")
    {
        return Err("executable checksum mismatch; verify and extract the archive again".into());
    }
    let bin = destination()?;
    let target = bin.join(&binary);
    let backup = bin.join(format!("seatwise.previous{}", env::consts::EXE_SUFFIX));
    if let Some(expected) = upgrade_from.or(rollback_to) {
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("provide the previous executable's full SHA-256".into());
        }
        if hash.eq_ignore_ascii_case(expected) {
            return Err("the previous and new executable checksums are identical".into());
        }
    } else if remove.is_none() {
        fs::create_dir_all(&bin)?;
    }
    if !bin
        .symlink_metadata()
        .map_err(|e| format!("cannot inspect {}: {e}", bin.display()))?
        .is_dir()
    {
        return Err("expected a regular per-user bin directory, not a link".into());
    }
    if let Some(expected) = remove {
        if !hash.eq_ignore_ascii_case(expected) {
            return Err("provide this archive's full executable SHA-256 for --remove".into());
        }
        let parent = bin.parent().ok_or("missing installation root")?;
        if !parent.symlink_metadata()?.is_dir()
            || source.canonicalize()?.parent() == Some(bin.canonicalize()?.as_path())
        {
            return Err(
                "use a separate verified archive and an unlinked installation directory".into(),
            );
        }
        if !target.try_exists()? {
            return Err(format!("no installed executable at {}", target.display()).into());
        }
        if digest(&target)? != hash {
            return Err("installed executable no longer matches this archive".into());
        }
        remove_checked(&bin, &target, &hash)?;
        writeln!(ui.out, "Removed {}.", target.display())?;
        writeln!(
            ui.out,
            "Rollback copies, workspaces, credentials and PATH are unchanged."
        )?;
        return Ok(());
    }
    if welcome && target.try_exists()? {
        if digest(&target)? != hash {
            return Err("a different Seatwise executable is installed; verify it and use install --upgrade-from to replace it".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if target.metadata()?.permissions().mode() & 0o100 == 0 {
                return Err("the existing installation is not executable".into());
            }
        }
        writeln!(
            ui.out,
            "Already installed at {}. No files replaced.",
            target.display()
        )?;
        return finish(ui, &source, &bin, revision, &hash, welcome);
    }
    if let Some(expected) = rollback_to {
        if !digest(&backup)?.eq_ignore_ascii_case(expected) {
            return Err("rollback copy does not match --rollback-to".into());
        }
        if digest(&target)? != hash {
            return Err("installed executable no longer matches this archive".into());
        }
        fs::rename(&backup, &target)
            .map_err(|e| format!("cannot restore the rollback copy: {e}"))?;
        writeln!(
            ui.out,
            "Restored {} from the rollback copy.",
            target.display()
        )?;
        writeln!(ui.out, "Executable SHA-256: {expected}")?;
        return Ok(());
    }
    let stage = bin.join(".seatwise-install.tmp");
    write_private_file(&stage, "installer staging", |mut file| {
        io::copy(&mut File::open(&source)?, &mut file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        file.sync_all()?;
        drop(file);
        if digest(&stage)? != hash {
            return Err("staged executable differs from the verified archive".into());
        }
        if let Some(expected) = upgrade_from {
            if !digest(&target)?.eq_ignore_ascii_case(expected) {
                return Err("installed executable does not match --upgrade-from".into());
            }
            // Reserve the backup without clobbering a previous rollback copy.
            fs::hard_link(&target, &backup)
                .map_err(|e| format!("cannot create rollback copy {}: {e}", backup.display()))?;
            if !digest(&backup)?.eq_ignore_ascii_case(expected) {
                return Err("installation changed; inspect the retained rollback copy".into());
            }
            fs::rename(&stage, &target).map_err(|e| {
                format!(
                    "cannot replace executable; rollback copy retained at {}: {e}",
                    backup.display()
                )
            })?;
        } else {
            fs::hard_link(&stage, &target).map_err(|e| {
                format!(
                    "cannot install {} without overwriting: {e}",
                    target.display()
                )
            })?;
        }
        Ok(())
    })?;
    if upgrade_from.is_some() {
        writeln!(ui.out, "Rollback copy: {}", backup.display())?;
    } else {
        fs::remove_file(&stage)
            .map_err(|e| format!("installed, but cannot remove staging file: {e}"))?;
    }
    writeln!(
        ui.out,
        "Installed seatwise {} at {}",
        env!("CARGO_PKG_VERSION"),
        target.display()
    )?;
    finish(ui, &source, &bin, revision, &hash, welcome)
}

fn create_private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn remove_checked(bin: &Path, target: &Path, hash: &str) -> Result<()> {
    // Recheck the actual file moved out of PATH, not a replacement at the original name.
    let stage = bin.join(".seatwise-remove");
    create_private_directory(&stage).map_err(|e| {
        format!(
            "cannot reserve removal directory {}; inspect before retrying: {e}",
            stage.display()
        )
    })?;
    let moved = stage.join("installed");
    if let Err(e) = fs::rename(target, &moved) {
        fs::remove_dir(&stage).map_err(|cleanup| {
            format!(
                "cannot move installed CLI: {e}; cannot remove {}: {cleanup}",
                stage.display()
            )
        })?;
        return Err(format!("cannot move installed CLI for removal: {e}").into());
    }
    let actual = digest(&moved).map_err(|e| {
        format!(
            "cannot verify the file retained at {}: {e}",
            moved.display()
        )
    })?;
    if actual != hash {
        return Err(format!(
            "installation changed; inspect the file retained at {}",
            moved.display()
        )
        .into());
    }
    fs::remove_file(&moved).map_err(|e| format!("cannot remove {}: {e}", moved.display()))?;
    fs::remove_dir(&stage)
        .map_err(|e| format!("removed CLI, but cannot remove {}: {e}", stage.display()))?;
    Ok(())
}

fn finish(
    ui: &mut Terminal<'_>,
    source: &Path,
    bin: &Path,
    revision: &str,
    hash: &str,
    welcome: bool,
) -> Result<()> {
    writeln!(ui.out, "Revision: {revision}\nExecutable SHA-256: {hash}")?;
    writeln!(ui.out, "Add {} to your user PATH if needed.", bin.display())?;
    if !welcome || ui.input.is_none() {
        return Ok(());
    }
    ui.step("Reopen this launcher while the installed copy matches. No PATH changes needed.")?;
    loop {
        writeln!(
            ui.out,
            "  1  Try the offline demo\n  2  Open a private workspace by path\n  3  Create or reopen Seatwise Workspace in my home folder"
        )?;
        let path = match ui.prompt("Choose 1, 2 or 3 (Enter to finish):")?.as_str() {
            "" => return Ok(()),
            "1" => {
                super::demo::run(ui, false)?;
                continue;
            }
            "2" => {
                let folder = ui.prompt("Full path to an existing, trusted private folder outside this archive (Enter to go back):")?;
                if folder.is_empty() {
                    continue;
                }
                let Some(path) = workspace(Path::new(&folder), source, Some(bin))? else {
                    writeln!(
                        ui.out,
                        "Choose a full directory path outside the archive and installation bin, not a link."
                    )?;
                    continue;
                };
                path
            }
            "3" => match home_workspace(ui, &home_directory()?, source, Some(bin)) {
                Ok(Some(path)) => path,
                Ok(None) => continue,
                Err(error) => {
                    writeln!(ui.out, "{error}. Choose 2 for a trusted private path.")?;
                    continue;
                }
            },
            _ => {
                writeln!(ui.out, "Choose 1, 2, 3 or Enter.")?;
                continue;
            }
        };
        // Launch the verified archive, not a PATH lookup or the installed copy.
        if digest(source)? != hash {
            return Err("archive executable changed; verify the archive again".into());
        }
        launch_workspace(source, &path)?;
    }
}

fn launch_workspace(source: &Path, path: &Path) -> Result<()> {
    let status = std::process::Command::new(source)
        .arg("app")
        .current_dir(path)
        .status()?;
    if !status.success() {
        return Err("the workspace session failed".into());
    }
    Ok(())
}

fn home_directory() -> Result<PathBuf> {
    user_directory(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

/// Return true only when the new session replaced the current menu.
pub(super) fn open_home(ui: &mut Terminal<'_>, from_menu: bool) -> Result<bool> {
    if ui.input.is_none() {
        return Err("a terminal is required to confirm the home workspace".into());
    }
    let home = home_directory()?;
    let folder = home.join(HOME_WORKSPACE);
    if from_menu
        && folder.try_exists()?
        && folder.canonicalize()? == env::current_dir()?.canonicalize()?
    {
        writeln!(
            ui.out,
            "Already in Seatwise Workspace. Use :refresh to reload it."
        )?;
        return Ok(false);
    }
    let source = env::current_exe()?;
    let path = match home_workspace(ui, &home, &source, None) {
        Ok(Some(path)) => path,
        Ok(None) => return Ok(false),
        Err(error) if from_menu => {
            writeln!(ui.out, "Cannot open the home workspace: {error}")?;
            return Ok(false);
        }
        Err(error) => return Err(error),
    };
    launch_workspace(&source, &path)?;
    Ok(true)
}

fn home_workspace(
    ui: &mut Terminal<'_>,
    home: &Path,
    source: &Path,
    bin: Option<&Path>,
) -> Result<Option<PathBuf>> {
    let Some(parent) = workspace(home, source, bin)? else {
        return Err("cannot use this home folder".into());
    };
    let folder = parent.join(HOME_WORKSPACE);
    let existing = match folder.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Some(meta),
        Ok(_) => return Err("Seatwise Workspace is not a regular folder".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    writeln!(
        ui.out,
        "Workspace: {}",
        home.join(HOME_WORKSPACE).to_string_lossy().escape_debug()
    )?;
    let question = if existing.is_some() {
        "Open this existing folder? Only continue if it is private and you trust its contents."
    } else {
        "Create and open this empty folder? Only continue if the location is private."
    };
    if !ui.confirm(question, false)? {
        return Ok(None);
    }
    if workspace(home, source, bin)?.as_ref() != Some(&parent) {
        return Err("home folder changed; check the location before retrying".into());
    }
    if existing.is_none() {
        create_private_directory(&folder)
            .map_err(|e| format!("cannot create a new Seatwise workspace: {e}"))?;
    }
    let Some(path) = workspace(&folder, source, bin)? else {
        return Err("expected a regular folder outside the executable directory".into());
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let current = path.metadata()?;
        if existing.is_some_and(|original| {
            (original.dev(), original.ino()) != (current.dev(), current.ino())
        }) {
            return Err(
                "workspace changed during confirmation; check the folder before retrying".into(),
            );
        }
        if current.mode() & 0o077 != 0 {
            return Err("this folder allows group or other access".into());
        }
    }
    Ok(Some(path))
}

fn workspace(folder: &Path, source: &Path, bin: Option<&Path>) -> Result<Option<PathBuf>> {
    if !folder.is_absolute() || !folder.try_exists()? {
        return Ok(None);
    }
    let metadata = folder.symlink_metadata()?;
    if !metadata.is_dir() {
        return Ok(None);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Directory junctions can redirect a workspace even when not symlinks.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Ok(None);
        }
    }
    let folder = folder.canonicalize()?;
    let archive = source
        .parent()
        .ok_or("missing archive directory")?
        .canonicalize()?;
    if folder.starts_with(archive)
        || bin
            .map(Path::canonicalize)
            .transpose()?
            .is_some_and(|b| folder.starts_with(b))
    {
        return Ok(None);
    }
    Ok(Some(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_workspace_requires_consent_for_both_creation_and_reopening() {
        let home = env::temp_dir().join(format!("seatwise-home-{}", std::process::id()));
        let archive = home.join("archive");
        let bin = home.join("bin");
        let folder = home.join("Seatwise Workspace");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&archive).unwrap();
        fs::create_dir(&bin).unwrap();
        let choose = |root: &Path, response: &str| {
            let mut input = response.as_bytes();
            let mut output = Vec::new();
            let mut ui = Terminal {
                input: Some(&mut input),
                out: &mut output,
                color: false,
            };
            home_workspace(&mut ui, root, &archive.join("seatwise"), Some(&bin))
        };
        for root in [&archive, &bin, Path::new(".")] {
            assert_eq!(
                choose(root, "y\n").unwrap_err().to_string(),
                "cannot use this home folder"
            );
        }
        assert!(choose(&home, "\n").unwrap().is_none() && !folder.exists());
        let path = choose(&home, "y\n").unwrap().unwrap();
        assert_eq!(path, folder.canonicalize().unwrap());
        assert_eq!(folder.read_dir().unwrap().count(), 0);
        let saved = folder.join("existing.toml");
        fs::write(&saved, "original").unwrap();
        assert!(choose(&home, "\n").unwrap().is_none());
        assert_eq!(choose(&home, "yes\n").unwrap(), Some(path));
        assert_eq!(fs::read_to_string(&saved).unwrap(), "original");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                folder.metadata().unwrap().permissions().mode() & 0o777,
                0o700
            );
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o750)).unwrap();
            assert!(choose(&home, "y\n").is_err());
        }
        fs::remove_file(saved).unwrap();
        fs::remove_dir(&folder).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&archive, &folder).unwrap();
            assert!(choose(&home, "y\n").is_err());
            fs::remove_file(&folder).unwrap();
        }
        fs::write(&folder, "not a directory").unwrap();
        assert!(choose(&home, "y\n").is_err());
        fs::remove_file(folder).unwrap();
        fs::remove_dir(bin).unwrap();
        fs::remove_dir(archive).unwrap();
        fs::remove_dir(home).unwrap();
    }

    #[test]
    fn welcome_can_try_the_demo_and_decline_a_workspace_without_opening_profiles() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let archive = root.join("examples");
        let source = archive.join("seatwise");
        let bin = root.join("src");
        let answers = format!("1\nn\n2\n\n2\n{}\n\n", archive.display());
        let mut input = answers.as_bytes();
        let mut output = Vec::new();
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut output,
            color: false,
        };
        finish(&mut ui, &source, &bin, "revision", "digest", true).unwrap();
        let log = String::from_utf8(output).unwrap();
        assert!(log.contains("17 assignments") && log.contains("Choose a full directory path"));
        assert!(!log.contains("Seatwise / Applications") && !log.contains('@'));
        for invalid in [Path::new("."), &bin.join("cli"), &bin.join("../examples")] {
            assert!(workspace(invalid, &source, Some(&bin)).unwrap().is_none());
        }
        let chosen = root.join("tests");
        assert_eq!(
            workspace(&chosen, &source, Some(&bin)).unwrap(),
            Some(chosen.canonicalize().unwrap())
        );
    }
}
