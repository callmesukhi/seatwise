//! Receiver reservations are independent of any sender outbox.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Attempt, Error, Verified, digest};

/// Shared durable storage across all of a receiver's queues. Use an atomic
/// unique constraint on request ID, **not** the submission digest.
pub trait Journal {
    /// Private handle to an exclusively reserved, durable start.
    type Entry;
    /// Log details privately. The caller receives only a sanitized error.
    type Fault;

    /// Fail on any prior entry, incomplete record or storage fault. Persist
    /// the complete start before returning. Never release or reuse a key.
    fn start(&mut self, attempt: &Attempt) -> Result<Self::Entry, Self::Fault>;

    /// Durably append the result, including any verification receipt. A crash
    /// or missing result requires independent investigation, never a retry.
    fn finish(
        &mut self,
        entry: Self::Entry,
        result: &Result<Verified, Error>,
    ) -> Result<(), Self::Fault>;
}

/// Single-machine journal in an existing trusted private directory. Use one
/// absolute path across all workers and queues, outside the outbox. The host
/// must protect ancestors and verify filesystem durability and Windows ACLs.
/// Never move, truncate, replace or remove entries to allow another attempt.
pub struct LocalJournal<'a>(pub &'a Path);

fn encode(mut event: Value) -> io::Result<Vec<u8>> {
    event.sort_all_objects();
    let mut line = serde_json::to_vec(&event)?;
    line.push(b'\n');
    Ok(line)
}

fn started(attempt: &Attempt) -> io::Result<Vec<u8>> {
    encode(json!({"version":1, "event":"started", "attempt":attempt}))
}

fn completed(verified: &Verified) -> io::Result<Vec<u8>> {
    let receipt = std::str::from_utf8(&verified.receipt).map_err(|_| io::ErrorKind::InvalidData)?;
    encode(json!({
        "version":1, "event":"verified", "receipt_json":receipt,
        "receipt_sha256":verified.receipt_sha256,
        "access_sha256":verified.access_sha256,
        "grants_sha256":verified.grants_sha256,
        "workflow_sha256":verified.workflow_sha256,
    }))
}

fn append(mut file: &File, line: &[u8]) -> io::Result<()> {
    file.write_all(line)?;
    file.sync_all()
}

impl Journal for LocalJournal<'_> {
    type Entry = File;
    type Fault = io::Error;

    fn start(&mut self, attempt: &Attempt) -> io::Result<File> {
        let dir: PathBuf = self.0.components().collect();
        let metadata = dir.symlink_metadata()?;
        if !dir.is_absolute() || !metadata.is_dir() || !crate::valid_pin(&attempt.request_id) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut options = File::options();
        options.create_new(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            options.mode(0o600);
        }
        // Even a torn or empty file consumes the key. No error cleanup here.
        let file = options.open(dir.join(format!("workflow-{}.jsonl", attempt.request_id)))?;
        append(&file, &started(attempt)?)?;
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        Ok(file)
    }

    fn finish(&mut self, file: File, result: &Result<Verified, Error>) -> io::Result<()> {
        let event = match result {
            Ok(verified) => return append(&file, &completed(verified)?),
            Err(Error::Expired) => "expired",
            Err(Error::Uncertain) => "uncertain",
            Err(Error::Unverified) => "unverified",
            Err(_) => return Err(io::ErrorKind::InvalidInput.into()),
        };
        append(&file, &encode(json!({"version":1, "event":event}))?)
    }
}

/// Extra historical inputs for [`crate::apps::verification::Replay::check_receiver`].
/// Supply the original bytes, not a fresh export or reconstructed evidence.
pub struct ReceiverJournal<'a> {
    /// Complete private v1 JSONL from [`LocalJournal`].
    pub journal: &'a [u8],
    /// SHA-256 retained independently after completion.
    pub journal_sha256: &'a str,
    /// Whole-inventory application observations before the write.
    pub before_app: &'a [u8],
    /// Complete original bound-flat grants before the write.
    pub before_grants: &'a [u8],
    /// Complete original bound-flat grants after the write.
    pub after_grants: &'a [u8],
}

impl ReceiverJournal<'_> {
    pub(in crate::apps) fn check(
        &self,
        attempt: &Attempt,
        verified: &Verified,
    ) -> Result<(), &'static str> {
        let invalid = "cannot reproduce a completed receiver journal from this evidence";
        let first = started(attempt).map_err(|_| invalid)?;
        let last = completed(verified).map_err(|_| invalid)?;
        if self.journal.strip_prefix(first.as_slice()) != Some(last.as_slice())
            || !digest(self.journal).eq_ignore_ascii_case(self.journal_sha256)
        {
            return Err(invalid);
        }
        Ok(())
    }
}
