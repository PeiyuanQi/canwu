//! The tally of the active reservations by account (G-145).
//!
//! An allocation pass needs what the active reservations hold on each
//! account it draws from, and how many reservations are active. Both used to
//! be read from every reservation of the root, once a pass: a boundary of N
//! passes, each adding a reservation, read O(N²) of them. On the plugin's
//! fast path ([`crate::settle::OperationChecks::Limits`]) a pass now reads a
//! tally kept beside the root.
//!
//! - **Built** with one read of the reservations, at the boundary's first
//!   allocation.
//! - **Kept current** by the reservations' undo log: every write to the map
//!   goes through the log's methods ([`crate::undo::KeyLog`]), which mark the
//!   key while a tally is kept, in an operation or between operations. Each
//!   read takes the marked keys and counts each again from the root as it
//!   is. A take-back on the log marks every key the operation wrote again.
//! - **Dropped** when a boundary begins, and when a whole other root takes
//!   the root's place (a take-back by copy, the expiry sweep's step back, an
//!   output batch that does not settle): the next allocation builds it again.
//!   A clone of the root has none.
//!
//! It is never state: it sits in [`crate::undo::OperationUndo`], is not
//! serialized, hashed, or compared, and only the fast path reads it. Every
//! other path (the fallback, `OperationChecks::Full`) reads the
//! reservations as before.
//!
//! **Its checks.** Debug builds compare it with a read of every reservation
//! at every allocation pass and after every operation of the fast path.
//! Every build compares the two once per boundary, after the end
//! validation (or without one, when the boundary changed nothing), and just
//! before every drop in the middle of the boundary (a whole-root
//! replacement, or a tally that fails where the read does not; review r1,
//! N1), whose difference the end of the boundary reports first.
//! When the attempt fails before that end, they are compared just before the
//! fallback drops its root (G-147).
//! A difference fails the fast attempt, so the boundary settles again on
//! the fallback, which records it, and the difference is counted in the
//! plugin's host diagnostics
//! ([`crate::settle::RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC`]).
//!
//! **What they catch** (CM Design, fix round 1). The release guard catches a
//! drift that lasts until the tally is dropped or the boundary ends. A drift
//! that a later write to the same reservation corrects within the boundary
//! heals before it: catching that in a release build would need the read of
//! every reservation after every operation that the tally avoids. It is
//! caught by the debug builds' per-operation compares, and by the unit
//! tests' property test, which compares the tally with the read after every
//! step, on its release-route seeds as well.

use crate::settle::OperationChecks;
use crate::{
    ReservationStatus, ResourceAccountId, ResourceError, ResourceReservation,
    ResourceReservationId, ResourceState,
};
use std::collections::{BTreeMap, BTreeSet};

/// What the active reservations hold on one account, and how many there are.
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    quantity: u64,
    count: usize,
}

/// The active reservations, by account (see the module documentation).
#[derive(Debug)]
pub(crate) struct ReservedTally {
    by_account: BTreeMap<ResourceAccountId, Held>,
    /// The account and quantity each active reservation was counted at.
    of: BTreeMap<ResourceReservationId, (ResourceAccountId, u64)>,
    active: usize,
}

impl ReservedTally {
    /// The tally of every active reservation of `reservations`: one read.
    fn of(
        reservations: &BTreeMap<ResourceReservationId, ResourceReservation>,
    ) -> Result<Self, ResourceError> {
        let mut tally = Self {
            by_account: BTreeMap::new(),
            of: BTreeMap::new(),
            active: 0,
        };
        for (id, reservation) in reservations {
            tally.add(id, reservation)?;
        }
        Ok(tally)
    }

    /// Counts `reservation` in, when it is active.
    fn add(
        &mut self,
        id: &ResourceReservationId,
        reservation: &ResourceReservation,
    ) -> Result<(), ResourceError> {
        if reservation.status != ReservationStatus::Active {
            return Ok(());
        }
        let held = self
            .by_account
            .entry(reservation.account.clone())
            .or_default();
        held.quantity = held
            .quantity
            .checked_add(reservation.quantity)
            .ok_or(ResourceError::Overflow)?;
        held.count += 1;
        self.of.insert(
            id.clone(),
            (reservation.account.clone(), reservation.quantity),
        );
        self.active += 1;
        Ok(())
    }

    /// Counts reservation `id` out, when it was counted.
    fn remove(&mut self, id: &ResourceReservationId) {
        let Some((account, quantity)) = self.of.remove(id) else {
            return;
        };
        if let Some(held) = self.by_account.get_mut(&account) {
            held.quantity -= quantity;
            held.count -= 1;
            if held.count == 0 {
                self.by_account.remove(&account);
            }
        }
        self.active -= 1;
    }

    /// Counts the `marked` reservations again from `reservations`. Every
    /// marked one is counted out first, then the active ones in, so the sum
    /// of an account overflows exactly when a read of every reservation
    /// would.
    fn sync(
        &mut self,
        reservations: &BTreeMap<ResourceReservationId, ResourceReservation>,
        marked: &BTreeSet<ResourceReservationId>,
    ) -> Result<(), ResourceError> {
        for id in marked {
            self.remove(id);
        }
        for id in marked {
            if let Some(reservation) = reservations.get(id) {
                self.add(id, reservation)?;
            }
        }
        Ok(())
    }

    /// What the active reservations hold on `account`.
    pub(crate) fn reserved(&self, account: &ResourceAccountId) -> u64 {
        self.by_account.get(account).map_or(0, |held| held.quantity)
    }

    /// How many reservations are active.
    pub(crate) const fn active(&self) -> usize {
        self.active
    }

    /// What the active reservations hold on each account that has one, as
    /// [`ResourceState::reserved_by_account`] gives it.
    fn by_account(&self) -> BTreeMap<ResourceAccountId, u64> {
        self.by_account
            .iter()
            .map(|(account, held)| (account.clone(), held.quantity))
            .collect()
    }

    /// Fills what the tally holds on `account` to `u64::MAX` (unit tests
    /// only), with one phantom reservation so that the account stays in the
    /// tally: the next sync that counts more onto it overflows where a read
    /// of every reservation does not.
    #[cfg(test)]
    pub(crate) fn fill(&mut self, account: &ResourceAccountId) {
        if let Some(held) = self.by_account.get_mut(account) {
            held.quantity = u64::MAX;
            held.count += 1;
        }
    }

    /// Spoils the tally (unit tests only): what a tally that went wrong
    /// would read.
    #[cfg(test)]
    pub(crate) fn poison(&mut self) {
        for held in self.by_account.values_mut() {
            held.quantity = held.quantity.saturating_add(1_000_000);
        }
        self.active += 1_000;
    }
}

impl ResourceState {
    /// Whether the allocations of this root read the tally: on the fast path
    /// only.
    fn reads_reserved_tally(&self) -> bool {
        self.settling.checks == OperationChecks::Limits
    }

    /// Brings the tally up to date, building it on the boundary's first
    /// call, and returns whether this root's allocations read it: `false`
    /// off the fast path, where nothing is built. An error (an account's
    /// reservations overflow, as a read of every reservation then fails)
    /// drops it.
    pub(crate) fn sync_reserved_tally(&mut self) -> Result<bool, ResourceError> {
        if !self.reads_reserved_tally() {
            return Ok(false);
        }
        let synced = if let Some(mut tally) = self.undo.tally.take() {
            let marked = self.undo.reservations.take_marked();
            tally.sync(&self.reservations, &marked).map(|()| tally)
        } else {
            // Marking starts before the read, so nothing written after it
            // is missed.
            self.undo.reservations.mark();
            ReservedTally::of(&self.reservations).map(Box::new)
        };
        match synced {
            Ok(tally) => {
                self.undo.tally = Some(tally);
                Ok(true)
            }
            Err(error) => {
                self.undo.drop_tally();
                // A tally that fails where a read of every reservation reads
                // differs from it: the end of the boundary reports that, as
                // for a tally dropped in the middle of it (review r1, N1).
                if self.undo.dropped_tally_mismatch.is_none() && self.reserved_by_account().is_ok()
                {
                    self.undo.dropped_tally_mismatch = Some(format!(
                        "the reservation tally failed ({error}) where the reservations read"
                    ));
                }
                Err(error)
            }
        }
    }

    /// What the active reservations hold on `account`, from the tally when
    /// `tallied` and from `scanned` otherwise, with `added`, what the
    /// current pass reserved on it so far. Within `u64`: each addition was
    /// checked.
    pub(crate) fn reserved_on(
        &self,
        account: &ResourceAccountId,
        scanned: Option<&BTreeMap<ResourceAccountId, u64>>,
        added: &BTreeMap<ResourceAccountId, u64>,
    ) -> u64 {
        let held = match scanned {
            Some(scanned) => scanned.get(account).copied().unwrap_or(0),
            None => self
                .undo
                .tally
                .as_deref()
                .map_or(0, |tally| tally.reserved(account)),
        };
        held.saturating_add(added.get(account).copied().unwrap_or(0))
    }

    /// How many reservations are active, read from every reservation.
    pub(crate) fn active_reservation_count(&self) -> usize {
        self.reservations
            .values()
            .filter(|reservation| reservation.status == ReservationStatus::Active)
            .count()
    }

    /// How the tally differs from a read of every reservation, if it does;
    /// `None` when they agree or no tally is kept. Brings it up to date
    /// first; an error is that of the update, which keeps a difference
    /// itself when the read succeeds ([`Self::sync_reserved_tally`]). A read
    /// that fails where the tally reads is a difference.
    pub(crate) fn reserved_tally_difference(&mut self) -> Result<Option<String>, ResourceError> {
        if self.undo.tally.is_none() {
            return Ok(None);
        }
        self.sync_reserved_tally()?;
        let Some(tally) = self.undo.tally.as_deref() else {
            return Ok(None);
        };
        let tallied = tally.by_account();
        let active = tally.active();
        let scanned = match self.reserved_by_account() {
            Ok(scanned) => scanned,
            Err(error) => {
                return Ok(Some(format!(
                    "the reservations failed ({error}) where the reservation tally read"
                )));
            }
        };
        let counted = self.active_reservation_count();
        Ok((tallied != scanned || active != counted).then(|| {
            format!(
                "the reservation tally ({} accounts, {active} active) differs from the reservations ({} accounts, {counted} active)",
                tallied.len(),
                scanned.len()
            )
        }))
    }

    /// The tally compared with a read of every reservation, once per
    /// boundary in every build: `Some` describes a difference, which fails
    /// the fast attempt (the caller counts it and falls back). A difference
    /// found when a tally was dropped earlier in the boundary
    /// ([`Self::compare_before_drop`]) comes first (review r1, N1).
    pub(crate) fn compare_reserved_tally(&mut self) -> Result<Option<String>, ResourceError> {
        if let Some(dropped) = &self.undo.dropped_tally_mismatch {
            return Ok(Some(dropped.clone()));
        }
        // An update that fails reports the difference it kept, if it kept
        // one, rather than its error (review r2, N1 (b)).
        let difference = match self.reserved_tally_difference() {
            Ok(difference) => difference,
            Err(error) => {
                return match self.undo.dropped_tally_mismatch.clone() {
                    Some(kept) => Ok(Some(kept)),
                    None => Err(error),
                };
            }
        };
        // A unit test may make a tally still kept differ, to see the
        // fallback.
        #[cfg(test)]
        let difference = difference.or_else(|| {
            (self.undo.tally.is_some() && crate::settle::switch::reserved_tally_shifted())
                .then(|| "the reservation tally is shifted by a unit test".to_owned())
        });
        Ok(difference)
    }

    /// The fast path's compares at the end of a boundary, in every build:
    /// the running count's (`<CMD-4>`) and the tally's. Returns the tally's
    /// difference, which the caller counts, and what ends the fast attempt:
    /// the count's error first, then the tally's. The tally is compared even
    /// when the count differs, so that its difference is counted whichever
    /// error ends the attempt, and a difference kept at a drop is handed
    /// over here once, not again when the attempt fails (review r2, N1;
    /// [`Self::compare_before_fallback`], G-147).
    pub(crate) fn compare_at_boundary_end(
        &mut self,
    ) -> (Option<String>, Result<(), ResourceError>) {
        let counted = self.compare_running_root_bytes();
        let (difference, tallied) = match self.compare_reserved_tally() {
            Ok(difference) => (difference, Ok(())),
            Err(error) => (None, Err(error)),
        };
        self.undo.dropped_tally_mismatch = None;
        self.undo.compared_at_end = true;
        (difference, counted.and(tallied))
    }

    /// Requires the tally, when one is kept, to equal a read of every
    /// reservation (debug builds: every allocation pass and every operation
    /// of the fast path).
    #[cfg(any(debug_assertions, test))]
    pub(crate) fn assert_reserved_tally(&mut self) {
        if self.undo.tally.is_none() {
            return;
        }
        let scanned = self.reserved_by_account();
        match self.reserved_tally_difference() {
            Ok(difference) => assert!(
                difference.is_none(),
                "G-145: {}",
                difference.unwrap_or_default()
            ),
            Err(error) => assert!(
                scanned.is_err(),
                "G-145: the tally failed ({error}) where the reservations read"
            ),
        }
    }
}
