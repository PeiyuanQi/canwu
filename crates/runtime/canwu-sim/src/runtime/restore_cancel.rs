//! The cancel of a continuation restore (gap G-148).
//!
//! A restore of a large run takes tens of seconds. A host that lets its
//! player leave the load screen sets a flag from another thread, and the
//! restore stops at its next check. The long stages take a [`RestoreCancel`]
//! as an argument and check it as they go; every other caller of the same
//! functions passes [`RestoreCancel::never`].
//!
//! Layers between a check and the entry point wrap errors in messages of
//! their own, usually as `InvalidSnapshot`. So the token remembers that one of
//! its own checks saw the flag, and [`RestoreCancel::settle`] at the entry
//! point answers from that alone: a damaged checkpoint never looks cancelled,
//! and a cancelled restore never looks damaged, even when the host clears the
//! flag in between.

use super::{CanwuError, ErrorCode, restore_stages};
use std::sync::atomic::{AtomicBool, Ordering};

/// How many items a [`Pace`] lets pass between two checks. An item costs tens
/// of microseconds at most, so a check comes within tens of milliseconds. A
/// loop whose item can cost more checks the token itself at that item.
const ITEMS_PER_CHECK: u32 = 1_024;

/// The mark of a check that saw the flag, for the performance harness: what
/// follows the last one is only freeing.
const SEEN_STAGE: &str = "cancelled: a check saw the flag";

/// Whether the caller of a restore asked it to stop.
///
/// What a check saw is an atomic and not a `Cell`, because a plugin's
/// activation context borrows the token and must stay `Send` and `Sync`.
pub(crate) struct RestoreCancel<'a> {
    flag: Option<&'a AtomicBool>,
    /// A check of this token saw the flag. It never goes back to `false`.
    seen: AtomicBool,
    /// How often the token was checked, and the check that acts as if the
    /// flag were set.
    #[cfg(test)]
    checks: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    fires_at: Option<u64>,
}

impl RestoreCancel<'static> {
    /// The token of a caller that offers no cancel.
    pub(crate) const fn never() -> Self {
        Self {
            flag: None,
            seen: AtomicBool::new(false),
            #[cfg(test)]
            checks: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            fires_at: None,
        }
    }

    /// A token whose `check`th check, counted from 1, sees a set flag.
    #[cfg(test)]
    pub(crate) const fn firing_at(check: u64) -> Self {
        let mut token = Self::never();
        token.fires_at = Some(check);
        token
    }
}

impl<'a> RestoreCancel<'a> {
    /// A token that asks the restore to stop once `flag` is `true`.
    pub(crate) const fn watching(flag: &'a AtomicBool) -> Self {
        Self {
            flag: Some(flag),
            seen: AtomicBool::new(false),
            #[cfg(test)]
            checks: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            fires_at: None,
        }
    }

    /// Reads the flag, and answers `true` from then on once it was set.
    pub(crate) fn asked(&self) -> bool {
        #[cfg(test)]
        {
            let check = self.checks.fetch_add(1, Ordering::Relaxed) + 1;
            if self.fires_at == Some(check) {
                self.seen.store(true, Ordering::Relaxed);
            }
        }
        let asked = self.seen() || self.flag.is_some_and(|flag| flag.load(Ordering::Relaxed));
        if asked {
            self.seen.store(true, Ordering::Relaxed);
            restore_stages::ended(SEEN_STAGE);
        }
        asked
    }

    /// Fails with `RestoreCancelled` once the flag was set.
    pub(crate) fn check(&self) -> Result<(), CanwuError> {
        if self.asked() {
            Err(cancelled())
        } else {
            Ok(())
        }
    }

    /// Whether a check of this token can ever see a set flag.
    pub(crate) const fn can_stop(&self) -> bool {
        #[cfg(test)]
        {
            if self.fires_at.is_some() {
                return true;
            }
        }
        self.flag.is_some()
    }

    /// Whether a check of this token saw the flag. Reads the flag no more.
    pub(crate) fn seen(&self) -> bool {
        self.seen.load(Ordering::Relaxed)
    }

    /// A counter that checks at the first item of a loop and then once every
    /// [`ITEMS_PER_CHECK`] items.
    pub(crate) const fn pace(&self) -> Pace<'_> {
        Pace {
            cancel: self,
            left: 0,
        }
    }

    /// The result of the whole restore: `RestoreCancelled` when a check saw
    /// the flag, whatever the layers between made of that check's error, and
    /// `result` unchanged when none did.
    pub(crate) fn settle<T>(&self, result: Result<T, CanwuError>) -> Result<T, CanwuError> {
        if self.seen() {
            Err(cancelled())
        } else {
            result
        }
    }

    /// How often this token was checked.
    #[cfg(test)]
    pub(crate) fn checks(&self) -> u64 {
        self.checks.load(Ordering::Relaxed)
    }
}

/// Checks a token once every [`ITEMS_PER_CHECK`] items of a loop.
pub(crate) struct Pace<'a> {
    cancel: &'a RestoreCancel<'a>,
    left: u32,
}

impl Pace<'_> {
    /// Counts one item, and checks the token when a check is due.
    pub(crate) fn tick(&mut self) -> Result<(), CanwuError> {
        if self.left == 0 {
            self.cancel.check()?;
            self.left = ITEMS_PER_CHECK;
        }
        self.left -= 1;
        Ok(())
    }
}

fn cancelled() -> CanwuError {
    CanwuError::new(
        ErrorCode::RestoreCancelled,
        "the caller cancelled the restore; nothing was restored",
    )
}
