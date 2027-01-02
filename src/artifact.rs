//! File limits shared by the CLI and saved workspaces.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

const SETTINGS_MIB: u64 = 1;
pub(crate) const EVIDENCE_MIB: u64 = 64;

struct BoundedReader<R> {
    input: io::Take<R>,
    max_mib: u64,
}

pub(crate) fn evidence_reader(input: impl Read) -> impl Read {
    bounded_reader(input, EVIDENCE_MIB)
}

fn bounded_reader(input: impl Read, max_mib: u64) -> impl Read {
    BoundedReader {
        input: input.take(max_mib * 1024 * 1024 + 1),
        max_mib,
    }
}

impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(buf)?;
        // A file can grow after the metadata check. Never return EOF at a
        // valid CSV boundary when the file actually contains more records.
        if self.input.limit() == 0 {
            return Err(io::Error::other(format!(
                "file exceeds {} MiB",
                self.max_mib
            )));
        }
        Ok(count)
    }
}

pub(crate) fn open_artifact(path: &Path, kind: &str, max_mib: u64) -> io::Result<impl Read> {
    let limit = max_mib * 1024 * 1024;
    let cannot_open = |e: io::Error| io::Error::new(e.kind(), format!("cannot open {kind}"));
    let info = fs::metadata(path).map_err(cannot_open)?;
    if !info.is_file() || info.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{kind} must be a regular file of at most {max_mib} MiB"),
        ));
    }
    let file = File::open(path).map_err(cannot_open)?;
    Ok(bounded_reader(file, max_mib))
}

pub(crate) fn read_settings(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    open_artifact(path, "settings file", SETTINGS_MIB)?.read_to_string(&mut text)?;
    Ok(text)
}

pub(crate) fn check_settings_size(bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.len() > SETTINGS_MIB as usize * 1024 * 1024 {
        return Err("each settings file must fit within 1 MiB");
    }
    Ok(())
}
