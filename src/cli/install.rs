//! Per-user installs from already verified native archives. Never run the old executable.

use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{Result, Terminal, managed::hex_digest, write_private_file};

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

fn destination() -> Result<PathBuf> {
    let (variable, relative) = if cfg!(windows) {
        ("LOCALAPPDATA", "Seatwise/bin")
    } else {
        ("HOME", ".local/bin")
    };
    let root = env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| format!("expected an absolute {variable} directory"))?;
    Ok(root.join(relative))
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

fn remove_checked(bin: &Path, target: &Path, hash: &str) -> Result<()> {
    // Recheck the actual file moved out of PATH, not a replacement at the original name.
    let stage = bin.join(".seatwise-remove");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&stage).map_err(|e| {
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
        match ui
            .prompt("1 Try the offline demo, 2 Open a private workspace (Enter to finish):")?
            .as_str()
        {
            "" => return Ok(()),
            "1" => super::demo::run(ui, false)?,
            "2" => {
                let folder = ui.prompt("Full path to an existing, trusted private folder outside this archive (Enter to go back):")?;
                if folder.is_empty() {
                    continue;
                }
                let Some(path) = workspace(Path::new(&folder), source, bin)? else {
                    writeln!(
                        ui.out,
                        "Choose a full directory path outside the archive and installation bin, not a link."
                    )?;
                    continue;
                };
                // Use this verified archive, never a PATH lookup or an existing
                // installation. Keep the workspace local to the child process.
                if digest(source)? != hash {
                    return Err("archive executable changed; verify the archive again".into());
                }
                let status = std::process::Command::new(source)
                    .arg("app")
                    .current_dir(path)
                    .status()?;
                if !status.success() {
                    return Err("Seatwise is installed, but the workspace session failed".into());
                }
            }
            _ => writeln!(ui.out, "Choose 1, 2 or Enter.")?,
        }
    }
}

fn workspace(folder: &Path, source: &Path, bin: &Path) -> Result<Option<PathBuf>> {
    if !folder.is_absolute() || !folder.try_exists()? || !folder.symlink_metadata()?.is_dir() {
        return Ok(None);
    }
    let folder = folder.canonicalize()?;
    let archive = source
        .parent()
        .ok_or("missing archive directory")?
        .canonicalize()?;
    Ok(
        (!folder.starts_with(archive) && !folder.starts_with(bin.canonicalize()?))
            .then_some(folder),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert!(workspace(invalid, &source, &bin).unwrap().is_none());
        }
        let chosen = root.join("tests");
        assert_eq!(
            workspace(&chosen, &source, &bin).unwrap(),
            Some(chosen.canonicalize().unwrap())
        );
    }
}
