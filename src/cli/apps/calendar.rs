//! Private iCalendar snapshots of dated contract terms, never meeting invitations.

use std::io::Write;
use std::path::Path;

use jiff::Timestamp;
use sha2::{Digest, Sha256};

use super::{Notice, Result, write_private_file};
use crate::cli::managed::hex_digest;

pub(super) fn export(path: &Path, notices: &[Notice]) -> Result<()> {
    if notices.is_empty() {
        return Err("no matching renewal dates; use .json to report missing terms".into());
    }
    let stamp = Timestamp::now().strftime("%Y%m%dT%H%M%SZ").to_string();
    write_private_file(path, "renewal calendar", |mut file| {
        file.write_all(b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Seatwise//Renewals//EN\r\n")?;
        for n in notices {
            let same_day = n.renewal == n.notice_deadline;
            let events = if same_day {
                &[("Notice and renewal", &n.renewal)][..]
            } else {
                &[
                    ("Notice deadline", &n.notice_deadline),
                    ("Review renewal", &n.renewal),
                ][..]
            };
            for &(label, date) in events {
                // Profile dates are canonical. iCalendar cannot represent signed years.
                if date.len() != 10 || date.starts_with("0000") {
                    return Err("calendar dates require years 0001 through 9999".into());
                }
                let identity = (
                    "seatwise-renewal-v1",
                    &n.application,
                    &n.workspace,
                    &n.renewal,
                    label,
                );
                let uid = hex_digest(Sha256::digest(serde_json::to_vec(&identity)?));
                write!(file, "BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:{stamp}\r\n")?;
                write!(file, "DTSTART;VALUE=DATE:{}\r\n", date.replace('-', ""))?;
                file.write_all(b"CLASS:PRIVATE\r\nSTATUS:TENTATIVE\r\nTRANSP:TRANSPARENT\r\n")?;
                // The validated profile key is ASCII and at most 64 bytes. Fold
                // before it to keep both physical lines within RFC 5545's 75 octets.
                write!(
                    file,
                    "SUMMARY:{label}:\r\n  {}\r\nEND:VEVENT\r\n",
                    n.profile
                )?;
            }
        }
        file.write_all(b"END:VCALENDAR\r\n")?;
        file.sync_all()?;
        Ok(())
    })
}
