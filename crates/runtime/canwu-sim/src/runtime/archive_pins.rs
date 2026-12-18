//! The archive pin hook (G-140): the archived records live objects read.
//!
//! A plugin that keeps an archive registers as its owner
//! ([`super::PluginRegistrar::register_archive_pin_owner`]); a plugin whose
//! live objects read archived records registers as a participant of that
//! archive ([`super::PluginRegistrar::register_archive_pin_participant`]).
//! When the owner needs the pins, its own view asks for them
//! ([`super::SimulationView::archive_pins`]), and the kernel runs every
//! participant of the archive with a view scoped to the participant's own
//! states at the owner's cut.
//!
//! An archive name is `<owner plugin name>/<suffix>`: the owner's plugin
//! name, a slash, and a non-empty suffix without `/`. Plugin names may hold
//! `/`, so the owner part of a name is everything before its last `/`.

use super::{CanwuError, ErrorCode, SimulationView, StateKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The longest pin key or holder label, in bytes.
const MAX_ARCHIVE_PIN_TEXT_BYTES: usize = 128;

/// One archived record a live object reads.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Hash, Serialize, Deserialize)]
pub struct ArchivePin {
    /// The archive the record is in, `<owner plugin>/<suffix>`.
    pub archive: String,
    /// The owner-defined key of the record: canonical text of at most 128
    /// bytes.
    pub key: String,
}

/// Who holds a pin: the plugin (filled in by the kernel) and its label.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Hash, Serialize, Deserialize)]
pub struct ArchivePinHolder {
    /// The participant plugin whose handler emitted the pin. The kernel
    /// fills it in; a handler cannot name another plugin.
    pub plugin: String,
    /// The participant's label for the live object that reads the record,
    /// such as `execution:e17`: canonical text of at most 128 bytes.
    pub holder: String,
}

/// The collector one participant writes into, for one archive and one call.
pub struct ArchivePins<'a> {
    archive: &'a str,
    plugin: &'a str,
    pins: &'a mut BTreeMap<String, BTreeSet<ArchivePinHolder>>,
}

impl ArchivePins<'_> {
    /// The archive whose pins are being collected.
    #[must_use]
    pub const fn archive(&self) -> &str {
        self.archive
    }

    /// Records that `holder`, a live object of the calling participant,
    /// reads the archived record `key`. Pinning the same key for the same
    /// holder twice records it once.
    ///
    /// Refused only with [`ErrorCode::InvalidPayload`], for a key or a
    /// holder label that is not canonical text (non-empty, no leading or
    /// trailing whitespace, no control characters) of at most 128 bytes.
    /// There is no count budget: a participant pins from its own live
    /// records, which its own limits already bound.
    pub fn pin(&mut self, key: &str, holder: &str) -> Result<(), CanwuError> {
        for (label, value) in [("key", key), ("holder label", holder)] {
            if !archive_pin_text(value) {
                return Err(CanwuError::new(
                    ErrorCode::InvalidPayload,
                    format!(
                        "plugin {} pinned archive {} with a {label} that is not canonical text of at most {MAX_ARCHIVE_PIN_TEXT_BYTES} bytes",
                        self.plugin, self.archive
                    ),
                ));
            }
        }
        self.pins
            .entry(key.to_owned())
            .or_default()
            .insert(ArchivePinHolder {
                plugin: self.plugin.to_owned(),
                holder: holder.to_owned(),
            });
        Ok(())
    }
}

impl std::fmt::Debug for ArchivePins<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ArchivePins")
            .field("archive", &self.archive)
            .field("plugin", &self.plugin)
            .field("keys", &self.pins.len())
            .finish()
    }
}

/// Every pinned key of one archive with its holders, in key order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ArchivePinSet {
    /// The archive the pins name.
    pub archive: String,
    /// Each pinned key, with every holder that pins it.
    pub pins: BTreeMap<String, BTreeSet<ArchivePinHolder>>,
}

/// A participant's pin handler: it reads only its own plugin's states (the
/// view is scoped to them, at the owner's cut, with no random session,
/// ingress, reservations, or change reads) and pins, for every live object
/// its root holds, each archived key that object reads.
pub type PluginArchivePinParticipant =
    fn(&SimulationView<'_>, &mut ArchivePins<'_>) -> Result<(), CanwuError>;

/// The participants of the registry: plugin name to its sorted targets and
/// its handler.
pub(super) type ArchivePinParticipants =
    BTreeMap<String, (Vec<String>, PluginArchivePinParticipant)>;

/// Canonical text without control characters.
fn canonical_archive_text(value: &str) -> bool {
    super::canonical_text(value) && !value.chars().any(char::is_control)
}

/// A pin key or holder label: canonical text of at most 128 bytes.
fn archive_pin_text(value: &str) -> bool {
    value.len() <= MAX_ARCHIVE_PIN_TEXT_BYTES && canonical_archive_text(value)
}

/// The owner part of an archive name: everything before its last `/`.
pub(super) fn archive_owner_of(name: &str) -> Option<&str> {
    name.rsplit_once('/').map(|(owner, _)| owner)
}

/// Checks the shape of an archive name: canonical text, a non-empty owner
/// part, a `/`, and a non-empty suffix. Returns the owner part.
pub(super) fn validate_archive_name(name: &str) -> Result<&str, String> {
    if !canonical_archive_text(name) {
        return Err(format!("archive name {name:?} is not canonical text"));
    }
    let Some((owner, suffix)) = name.rsplit_once('/') else {
        return Err(format!(
            "archive name {name:?} has no '/': it must be <owner plugin>/<suffix>"
        ));
    };
    if suffix.is_empty() {
        return Err(format!("archive name {name:?} has an empty suffix"));
    }
    if owner.is_empty() {
        return Err(format!("archive name {name:?} names no owner plugin"));
    }
    Ok(owner)
}

/// Checks a name an owner plugin registers: a valid name whose owner part is
/// the plugin itself, so it starts with `"{plugin}/"` and its suffix has no
/// `/`.
pub(super) fn validate_owned_archive_name(plugin: &str, name: &str) -> Result<(), String> {
    validate_archive_name(name)?;
    let owned = name
        .strip_prefix(plugin)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|suffix| !suffix.contains('/'));
    if !owned {
        return Err(format!(
            "plugin {plugin} may own only archives named {plugin}/<suffix> with no '/' in the suffix, not {name:?}"
        ));
    }
    Ok(())
}

/// Checks a participant's target list and returns it sorted: non-empty, each
/// name valid, none listed twice.
pub(super) fn validate_archive_pin_targets(archives: &[&str]) -> Result<Vec<String>, String> {
    if archives.is_empty() {
        return Err("an archive pin participant names no archive".to_owned());
    }
    let mut targets = Vec::with_capacity(archives.len());
    for archive in archives {
        validate_archive_name(archive)?;
        targets.push((*archive).to_owned());
    }
    targets.sort();
    if let Some([twice, ..]) = targets.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(format!(
            "an archive pin participant names archive {twice:?} twice"
        ));
    }
    Ok(targets)
}

/// The cross-plugin name rule, checked pairwise when a plugin registers:
/// every participant naming an archive `X` whose owner part is a registered
/// plugin (`registered`) must name an archive that plugin owns. A target
/// whose owner part is not registered is accepted and never called.
pub(super) fn check_archive_pin_pairs(
    participants: &ArchivePinParticipants,
    owners: &BTreeMap<String, String>,
    registered: impl Fn(&str) -> bool,
) -> Result<(), CanwuError> {
    for (participant, (targets, _)) in participants {
        for target in targets {
            let Some(owner) = archive_owner_of(target) else {
                continue;
            };
            if registered(owner) && owners.get(target).map(String::as_str) != Some(owner) {
                return Err(CanwuError::new(
                    ErrorCode::InvalidPluginRegistration,
                    format!(
                        "plugin {participant} names archive {target} as an archive pin target, but plugin {owner} is registered and does not own it"
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Every (participant, archive) pair whose archive's owner part names no
/// plugin in `descriptors`: targets that are accepted and never called.
pub(super) fn unowned_archive_pin_targets(
    descriptors: &BTreeMap<String, super::PluginDescriptor>,
) -> BTreeSet<(String, String)> {
    descriptors
        .values()
        .flat_map(|descriptor| {
            descriptor
                .archive_pin_targets
                .iter()
                .map(move |target| (descriptor, target))
        })
        .filter(|(_, target)| {
            archive_owner_of(target).is_none_or(|owner| !descriptors.contains_key(owner))
        })
        .map(|(descriptor, target)| (descriptor.name.clone(), target.clone()))
        .collect()
}

/// The state keys `plugin` owns: what its participant view may read.
pub(super) fn owned_state_reads(
    state_owners: &BTreeMap<StateKey, String>,
    plugin: &str,
) -> Vec<StateKey> {
    state_owners
        .iter()
        .filter(|(_, owner)| *owner == plugin)
        .map(|(state, _)| state.clone())
        .collect()
}

/// The prefix of a pin participant's error message, followed by the
/// participant's plugin name, `: `, and the handler's own message.
pub const ARCHIVE_PIN_PARTICIPANT_ERROR_PREFIX: &str = "archive pin participant ";

/// An empty owner table, lent to participant views so that a participant
/// cannot itself collect pins.
pub(super) static NO_ARCHIVE_PIN_OWNERS: BTreeMap<String, String> = BTreeMap::new();

impl SimulationView<'_> {
    /// Collects the pins of `archive`: runs every participant registered for
    /// it, in plugin-name order, each with a view scoped to that
    /// participant's own states at this view's cut (a boundary view's
    /// participants see the boundary's visible overlays), and gathers what
    /// they pin. [`ArchivePinHolder::plugin`] is filled in by the kernel.
    ///
    /// Only the archive's owner may ask: the view must be one of the owner
    /// plugin's own (a boundary system, command, event system, or participant
    /// callback of the owner), or the call is refused with
    /// [`ErrorCode::UndeclaredStateRead`]. A participant's own view cannot
    /// collect pins. A handler's error is returned with its code, its
    /// message prefixed `archive pin participant <plugin>: ` so that the
    /// owner can name the participant; a handler panic is
    /// [`ErrorCode::PluginPanicked`] with the same prefix.
    pub fn archive_pins(&self, archive: &str) -> Result<ArchivePinSet, CanwuError> {
        let owner = self.archive_pin_owners.get(archive);
        if self
            .plugin
            .is_none_or(|plugin| owner.is_none_or(|owner| owner != plugin))
        {
            return Err(CanwuError::new(
                ErrorCode::UndeclaredStateRead,
                format!(
                    "{} may not read the pins of archive {archive}: only the archive's owner plugin may",
                    self.reader.unwrap_or("unscoped caller")
                ),
            ));
        }
        let slot = self.archive_scope_slot();
        let mut pins = BTreeMap::new();
        for (participant, (targets, handler)) in self.archive_pin_participants {
            if targets
                .binary_search_by(|target| target.as_str().cmp(archive))
                .is_err()
            {
                continue;
            }
            let reads = owned_state_reads(self.state_owners, participant);
            let reader = format!("{participant}.archive_pins");
            let view = self.archive_pin_participant_view(participant, &reader, &reads, slot);
            let mut collector = ArchivePins {
                archive,
                plugin: participant,
                pins: &mut pins,
            };
            catch_unwind(AssertUnwindSafe(|| handler(&view, &mut collector)))
                .map_err(|_| {
                    CanwuError::new(
                        ErrorCode::PluginPanicked,
                        format!("{ARCHIVE_PIN_PARTICIPANT_ERROR_PREFIX}{participant}: panicked"),
                    )
                })?
                .map_err(|mut error| {
                    error.message = format!(
                        "{ARCHIVE_PIN_PARTICIPANT_ERROR_PREFIX}{participant}: {}",
                        error.message
                    );
                    error
                })?;
        }
        Ok(ArchivePinSet {
            archive: archive.to_owned(),
            pins,
        })
    }
}
