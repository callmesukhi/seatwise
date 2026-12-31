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
    upgrade_from: Option<&str>,
    rollback_to: Option<&str>,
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
    } else {
        fs::create_dir_all(&bin)?;
    }
    if !bin.symlink_metadata()?.is_dir() {
        return Err("expected a regular per-user bin directory, not a link".into());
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
    writeln!(ui.out, "Revision: {revision}\nExecutable SHA-256: {hash}")?;
    writeln!(ui.out, "Add {} to your user PATH if needed.", bin.display())?;
    Ok(())
}
