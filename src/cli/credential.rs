use dialoguer::{Password, console::Term};
use keyring::Entry;
use zeroize::Zeroizing;

use super::{Result, Terminal};
use crate::http::valid_token;

pub(super) struct Credential {
    pub(super) service: &'static str,
    pub(super) account: String,
    pub(super) label: &'static str,
    pub(super) login: &'static str,
}

impl Credential {
    fn entry(&self) -> Result<Entry> {
        // keyring falls back to a mock store on platforms without a native backend.
        if !cfg!(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows"
        )) {
            return Err("no supported native credential manager on this platform".into());
        }
        Entry::new(self.service, &self.account)
            .map_err(|_| "cannot access the OS credential manager".into())
    }

    pub(super) fn read(&self) -> Result<Zeroizing<String>> {
        let token = Zeroizing::new(self.entry()?.get_password().map_err(|error| match error {
            keyring::Error::NoEntry => {
                format!("no {} token; run `seatwise {}`", self.label, self.login)
            }
            _ => format!(
                "could not read the {} token from the OS credential manager",
                self.label
            ),
        })?);
        if !valid_token(&token) {
            return Err(format!(
                "invalid {} token; run `seatwise {}`",
                self.label, self.login
            )
            .into());
        }
        Ok(token)
    }

    pub(super) fn save(&self, ui: &mut Terminal<'_>, check: &str) -> Result<()> {
        if self.prompt_save(ui)? {
            writeln!(ui.out, "{check}")?;
        }
        Ok(())
    }

    pub(super) fn prompt_save(&self, ui: &mut Terminal<'_>) -> Result<bool> {
        if ui.input.is_none() {
            return Err("use a terminal to enter the token privately".into());
        }
        let token = Zeroizing::new(
            Password::new()
                .with_prompt(format!(
                    "{} token for {} (hidden, Enter cancels)",
                    self.label, self.account
                ))
                .allow_empty_password(true)
                .report(false)
                .interact_on(&Term::stdout())
                .map_err(|_| "could not read a hidden token from the terminal")?,
        );
        if token.is_empty() {
            writeln!(ui.out, "Cancelled. No credential saved.")?;
            return Ok(false);
        }
        if !valid_token(&token) {
            return Err(format!("invalid {} token", self.label).into());
        }
        self.entry()?
            .set_password(&token)
            .map_err(|_| "could not save the token in the OS credential manager")?;
        writeln!(ui.out, "Token saved locally.")?;
        Ok(true)
    }

    pub(super) fn forget(&self, ui: &mut Terminal<'_>) -> Result<()> {
        let prompt = format!(
            "Forget the local {} token for {}? [y/N]",
            self.label, self.account
        );
        if !ui.prompt(&prompt)?.eq_ignore_ascii_case("y") {
            writeln!(ui.out, "Cancelled. No credential removed.")?;
            return Ok(());
        }
        self.entry()?
            .delete_credential()
            .map_err(|_| "could not remove the token from the OS credential manager")?;
        writeln!(
            ui.out,
            "Local token removed. This does not revoke it at the provider."
        )?;
        Ok(())
    }
}
