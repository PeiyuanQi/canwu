//! Deterministic routing over a versioned, time-dependent transfer network.
//!
//! This crate is deliberately pure: it does not read simulation state, mutate
//! capacity, draw randomness, schedule work, or resolve information recipients.
//!
//! A [`PlanningSnapshot`] is what an observer knows of the network at a read
//! cut. [`plan_route`] answers one request from a snapshot; a host that asks
//! many questions of the same snapshot compiles it once into a
//! [`RoutingIndex`] and plans against that, so a query no longer rebuilds the
//! adjacency index or hashes the network. [`RoutingIndex::reobserve`] moves an
//! index to a new read cut without recompiling an unchanged network.
//!
//! Timetables are part of the network: [`TraversalModel::Recurring`] states a
//! periodic service in integer simulated time (one period, sorted offsets, one
//! duration) instead of one absolute slot per departure. Time-windowed
//! conditions that close an edge or change its cost travel beside the network
//! in an [`EdgeConditionSet`] and are applied by
//! [`RoutingIndex::plan_route_with_conditions`] without rebuilding the
//! network.
//!
//! A route may start part-way along its first connection: a
//! [`RoutingRequest::start`] names that connection, which must leave the
//! origin, and a [`RouteStart::start_bp`] in basis points of the connection
//! measured from its own `from` node (0 to 9,999; [`CONNECTION_BASIS_POINTS`]
//! is the far end). The planner prorates the first leg once, from the
//! connection's full condition-adjusted minutes, rounding up
//! ([`prorated_leg_duration`]), and records the point on the leg
//! ([`RouteLeg::start_bp`]); every later leg follows from that leg's arrival.
//! Only the first leg may carry a start point ([`check_leg_starts`]). A
//! start at 0 is no start: the request is planned and keyed exactly as one
//! without `start` (the named connection is neither pinned nor checked), so
//! the legs, plan digest, and [`RoutingCache`] key are those of a request
//! without a start. [`point_on_leg`] floors a traveller's progress from the start point,
//! and [`RoutePlace`] names a place that is either a node or a point on a
//! connection.
//!
//! Two searches answer the same questions faster (downstream gap G-123).
//! [`RoutingIndex::plan_route_with_bound`] searches towards the destination
//! with a caller-supplied lower bound on the minutes still needed from each
//! node, and returns the plan [`RoutingIndex::plan_route_with_conditions`]
//! returns, digest included, whenever that bound is consistent; it checks
//! the bound on every connection it relaxes and falls back to the unbounded
//! search on the first violation. [`RoutingIndex::reach`] answers every node
//! a traveller reaches within a horizon, each with the arrival
//! [`RoutingIndex::plan_route_with_conditions`] plans to it, in one search
//! from the origin.

#![allow(clippy::missing_errors_doc)]

use canwu_time::{SimDuration, SimTime};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, OnceCell};
use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};
use std::fmt;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The routing algorithm and digest scheme of the plans this crate produces.
/// `v2` (0.18.0) composes the planning-snapshot digest from the network digest
/// and adds the edge-condition digest to the plan digest.
pub const ROUTING_ALGORITHM_VERSION: &str = "canwu-routing.v2";

/// The most offsets one [`TraversalModel::Recurring`] departure pattern may
/// hold. A denser pattern over a long period is a shorter period.
pub const MAX_RECURRING_OFFSETS: usize = 4_096;

/// The most overlays one [`EdgeConditionSet`] may hold.
pub const MAX_EDGE_CONDITIONS: usize = 65_536;

/// The most overlays one [`EdgeConditionSet`] may hold for one connection.
pub const MAX_EDGE_CONDITIONS_PER_CONNECTION: usize = 1_024;

/// The largest per-mille multiplier an [`EdgeConditionEffect::Adjusted`]
/// overlay may apply (one thousand times the base value).
pub const MAX_CONDITION_PER_MILLE: u32 = 1_000_000;

const PER_MILLE: u32 = 1_000;
const SNAPSHOT_DIGEST_DOMAIN: &str = "canwu-routing.planning-snapshot.v2";
const NETWORK_DIGEST_DOMAIN: &str = "canwu-routing.network.v2";
const EDGE_CONDITIONS_DIGEST_DOMAIN: &str = "canwu-routing.edge-conditions.v1";

#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct RoutingNodeRef(String);

impl RoutingNodeRef {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct RoutingConnectionRef(String);

impl RoutingConnectionRef {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The stable id of one [`EdgeConditionOverlay`] inside an
/// [`EdgeConditionSet`].
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct EdgeConditionRef(String);

impl EdgeConditionRef {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingEndpointKind {
    Settlement,
    RelayStation,
    RailwayStation,
    Port,
    Airport,
    TelegraphOffice,
    DeliveryDistrict,
    MilitaryPosition,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferMode {
    Foot,
    Horse,
    RoadVehicle,
    RiverBoat,
    Sea,
    Rail,
    Air,
    Signal,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RoutingEndpoint {
    pub id: RoutingNodeRef,
    pub kind: RoutingEndpointKind,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DepartureSlot {
    pub departure_at: SimTime,
    pub duration: SimDuration,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DurationSample {
    pub from: SimTime,
    pub duration: SimDuration,
}

/// How long a connection takes and when it can be entered.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TraversalModel {
    /// Depart at once; the traversal takes `duration`.
    Fixed { duration: SimDuration },
    /// Depart only at the listed absolute instants (strictly increasing).
    Departures { slots: Vec<DepartureSlot> },
    /// Depart at once; the duration is that of the latest sample starting at
    /// or before the departure instant.
    Piecewise { samples: Vec<DurationSample> },
    /// Depart at `EPOCH + k * period + offset` for every integer `k` (negative
    /// `k` included) and every listed offset; every departure takes
    /// `duration`. `period` and `duration` are positive, the offsets are
    /// strictly increasing, at least one and at most
    /// [`MAX_RECURRING_OFFSETS`], and each lies in `[0, period)`. A pattern
    /// anchored elsewhere folds its anchor into the offsets
    /// (`(anchor - EPOCH) mod period`); the connection's `available_from` and
    /// `available_until` bound the season the pattern runs.
    Recurring {
        period: SimDuration,
        offsets: Vec<SimDuration>,
        duration: SimDuration,
    },
}

impl TraversalModel {
    fn validate(&self) -> Result<(), RoutingError> {
        match self {
            Self::Fixed { duration } if duration.is_negative() => Err(
                RoutingError::InvalidNetwork("negative traversal duration".to_owned()),
            ),
            Self::Fixed { .. } => Ok(()),
            Self::Departures { slots } => {
                if slots
                    .windows(2)
                    .any(|pair| pair[0].departure_at >= pair[1].departure_at)
                    || slots.iter().any(|slot| slot.duration.is_negative())
                {
                    return Err(RoutingError::InvalidNetwork(
                        "departure slots must be sorted and non-negative".to_owned(),
                    ));
                }
                Ok(())
            }
            Self::Piecewise { samples } => {
                if samples.windows(2).any(|pair| pair[0].from >= pair[1].from)
                    || samples.iter().any(|sample| sample.duration.is_negative())
                {
                    return Err(RoutingError::InvalidNetwork(
                        "duration samples must be sorted and non-negative".to_owned(),
                    ));
                }
                Ok(())
            }
            Self::Recurring {
                period,
                offsets,
                duration,
            } => {
                if period.as_minutes() <= 0 || duration.as_minutes() <= 0 {
                    return Err(RoutingError::InvalidNetwork(
                        "recurring period and duration must be positive".to_owned(),
                    ));
                }
                if offsets.is_empty() || offsets.len() > MAX_RECURRING_OFFSETS {
                    return Err(RoutingError::InvalidNetwork(format!(
                        "recurring departures need 1 to {MAX_RECURRING_OFFSETS} offsets"
                    )));
                }
                if offsets.windows(2).any(|pair| pair[0] >= pair[1])
                    || offsets
                        .iter()
                        .any(|offset| offset.is_negative() || offset >= period)
                {
                    return Err(RoutingError::InvalidNetwork(
                        "recurring offsets must be strictly increasing and inside the period"
                            .to_owned(),
                    ));
                }
                Ok(())
            }
        }
    }

    /// The earliest departure at or after `at` and the duration of that
    /// traversal, ignoring the connection's availability window and any edge
    /// condition. `None` when no departure follows `at` or the departure is
    /// not representable.
    ///
    /// The lookup is a binary search: O(log slots) for `Departures`,
    /// O(log samples) for `Piecewise`, and O(log offsets) for `Recurring` at
    /// any `at`, computed exactly in integer minutes. For a model that
    /// [`RoutingNetwork::new`] would refuse the answer is unspecified, but the
    /// call never panics.
    #[must_use]
    pub fn next_departure(&self, at: SimTime) -> Option<(SimTime, SimDuration)> {
        match self {
            Self::Fixed { duration } => Some((at, *duration)),
            Self::Departures { slots } => {
                let index = slots.partition_point(|slot| slot.departure_at < at);
                slots
                    .get(index)
                    .map(|slot| (slot.departure_at, slot.duration))
            }
            Self::Piecewise { samples } => {
                let index = samples.partition_point(|sample| sample.from <= at);
                let sample = samples.get(index.checked_sub(1)?)?;
                Some((at, sample.duration))
            }
            Self::Recurring {
                period,
                offsets,
                duration,
            } => {
                let period_minutes = i128::from(period.as_minutes());
                let first = offsets.first()?;
                if period_minutes <= 0 {
                    return None;
                }
                let at_minutes = i128::from(at.as_minutes());
                let cycle_start = at_minutes - at_minutes.rem_euclid(period_minutes);
                let phase = at_minutes - cycle_start;
                let index =
                    offsets.partition_point(|offset| i128::from(offset.as_minutes()) < phase);
                let departure = match offsets.get(index) {
                    Some(offset) => cycle_start + i128::from(offset.as_minutes()),
                    None => cycle_start + period_minutes + i128::from(first.as_minutes()),
                };
                let departure = SimTime::from_minutes(i64::try_from(departure).ok()?);
                Some((departure, *duration))
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RoutingConnection {
    pub id: RoutingConnectionRef,
    pub from: RoutingNodeRef,
    pub to: RoutingNodeRef,
    pub mode: TransferMode,
    pub traversal: TraversalModel,
    pub available_from: Option<SimTime>,
    pub available_until: Option<SimTime>,
    pub risk_per_mille: u32,
    pub resource_cost: u64,
}

impl RoutingConnection {
    fn validate(&self, endpoints_known: bool) -> Result<(), RoutingError> {
        if !endpoints_known || self.from == self.to {
            return Err(RoutingError::InvalidNetwork(format!(
                "connection {} has invalid endpoints",
                self.id.0
            )));
        }
        if self.risk_per_mille > PER_MILLE {
            return Err(RoutingError::InvalidNetwork(format!(
                "connection {} risk exceeds 1000 per mille",
                self.id.0
            )));
        }
        if let (Some(start), Some(end)) = (self.available_from, self.available_until)
            && start > end
        {
            return Err(RoutingError::InvalidNetwork(format!(
                "connection {} availability is inverted",
                self.id.0
            )));
        }
        self.traversal.validate()
    }

    /// The traversal entered at or after `at`: the availability window, then
    /// the earliest departure outside every closure, then the adjustment in
    /// force at that departure instant. A traversal that starts `start_bp`
    /// basis points along the connection takes the prorated part of the
    /// adjusted duration ([`prorated_leg_duration`]).
    fn traverse_after(
        &self,
        at: SimTime,
        conditions: Option<&ConnectionConditions>,
        start_bp: u32,
    ) -> Option<EdgeTraversal> {
        let at = self.available_from.map_or(at, |start| at.max(start));
        if self.available_until.is_some_and(|end| at > end) {
            return None;
        }
        let closures = conditions.map_or(&[][..], |conditions| &conditions.closures);
        let (departure_at, duration) = open_departure(&self.traversal, at, closures)?;
        let (duration, risk_per_mille, resource_cost) =
            match conditions.and_then(|conditions| conditions.adjustment_at(departure_at)) {
                Some(adjustment) => (
                    scale_duration(duration, adjustment.duration_per_mille)?,
                    adjustment.risk_per_mille.unwrap_or(self.risk_per_mille),
                    scale_cost(self.resource_cost, adjustment.resource_cost_per_mille)?,
                ),
                None => (duration, self.risk_per_mille, self.resource_cost),
            };
        let duration = if start_bp == 0 {
            duration
        } else {
            prorated_leg_duration(duration, start_bp)?
        };
        let arrival_at = departure_at.checked_add(duration)?;
        if self.available_until.is_some_and(|end| arrival_at > end) {
            return None;
        }
        Some(EdgeTraversal {
            departure_at,
            arrival_at,
            risk_per_mille,
            resource_cost,
        })
    }
}

struct EdgeTraversal {
    departure_at: SimTime,
    arrival_at: SimTime,
    risk_per_mille: u32,
    resource_cost: u64,
}

/// The earliest departure of `model` at or after `at` that is not inside a
/// closure. `closures` are sorted, disjoint, and non-adjacent half-open
/// windows, so each jump passes one closure and the loop ends after at most
/// `closures.len() + 1` lookups.
fn open_departure(
    model: &TraversalModel,
    mut at: SimTime,
    closures: &[(SimTime, SimTime)],
) -> Option<(SimTime, SimDuration)> {
    loop {
        let (departure_at, duration) = model.next_departure(at)?;
        let index = closures.partition_point(|(from, _)| *from <= departure_at);
        match index.checked_sub(1).map(|index| closures[index]) {
            Some((_, until)) if departure_at < until => at = until,
            _ => return Some((departure_at, duration)),
        }
    }
}

fn ceil_per_mille(value: u128, per_mille: u32) -> u128 {
    (value * u128::from(per_mille)).div_ceil(u128::from(PER_MILLE))
}

fn scale_duration(duration: SimDuration, per_mille: u32) -> Option<SimDuration> {
    let minutes = u128::try_from(duration.as_minutes()).ok()?;
    let scaled = i64::try_from(ceil_per_mille(minutes, per_mille)).ok()?;
    Some(SimDuration::minutes(scaled))
}

fn scale_cost(cost: u64, per_mille: u32) -> Option<u64> {
    u64::try_from(ceil_per_mille(u128::from(cost), per_mille)).ok()
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RoutingNetwork {
    pub version: String,
    pub endpoints: Vec<RoutingEndpoint>,
    pub connections: Vec<RoutingConnection>,
}

impl RoutingNetwork {
    pub fn new(
        version: impl Into<String>,
        mut endpoints: Vec<RoutingEndpoint>,
        mut connections: Vec<RoutingConnection>,
    ) -> Result<Self, RoutingError> {
        endpoints.sort_by(|left, right| left.id.cmp(&right.id));
        connections.sort_by(|left, right| left.id.cmp(&right.id));
        let network = Self {
            version: version.into(),
            endpoints,
            connections,
        };
        Topology::compile(&network)?;
        Ok(network)
    }

    /// The content digest of the network: its version, endpoints, and
    /// connections in their stored order.
    #[must_use]
    pub fn digest(&self) -> String {
        canonical_digest(&(NETWORK_DIGEST_DOMAIN, self))
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PlanningSnapshot {
    pub observer: String,
    pub observed_at: SimTime,
    pub valid_until: Option<SimTime>,
    pub knowledge_cut: String,
    pub topology_version: String,
    pub timetable_version: Option<String>,
    pub network: RoutingNetwork,
}

impl PlanningSnapshot {
    pub fn validate(&self) -> Result<(), RoutingError> {
        validate_cut(self.observed_at, self.valid_until)?;
        if self.topology_version != self.network.version {
            return Err(RoutingError::InvalidSnapshot(
                "topology version does not match network version".to_owned(),
            ));
        }
        Ok(())
    }

    /// The snapshot digest: the read cut and versions composed with
    /// [`RoutingNetwork::digest`]. Equal to [`RoutingIndex::digest`] of an
    /// index compiled from this snapshot.
    #[must_use]
    pub fn digest(&self) -> String {
        snapshot_digest(
            &self.observer,
            self.observed_at,
            self.valid_until,
            &self.knowledge_cut,
            &self.topology_version,
            self.timetable_version.as_deref(),
            &self.network.digest(),
        )
    }
}

fn validate_cut(observed_at: SimTime, valid_until: Option<SimTime>) -> Result<(), RoutingError> {
    if valid_until.is_some_and(|until| until < observed_at) {
        return Err(RoutingError::InvalidSnapshot(
            "planning snapshot expires before it is observed".to_owned(),
        ));
    }
    Ok(())
}

fn snapshot_digest(
    observer: &str,
    observed_at: SimTime,
    valid_until: Option<SimTime>,
    knowledge_cut: &str,
    topology_version: &str,
    timetable_version: Option<&str>,
    network_digest: &str,
) -> String {
    canonical_digest(&(
        SNAPSHOT_DIGEST_DOMAIN,
        observer,
        observed_at,
        valid_until,
        knowledge_cut,
        topology_version,
        timetable_version,
        network_digest,
    ))
}

/// What an [`EdgeConditionOverlay`] does to departures inside its window.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EdgeConditionEffect {
    /// No departure inside the window: a traveller waits for the first
    /// departure at or after the window's end (or of any later closure).
    Closed,
    /// A departure inside the window takes `duration_per_mille / 1000` of
    /// the base duration and costs `resource_cost_per_mille / 1000` of the
    /// base resource cost, both rounded up to a whole unit, and carries
    /// `risk_per_mille` instead of the connection's risk when it is set.
    /// `duration_per_mille` is 1 to [`MAX_CONDITION_PER_MILLE`],
    /// `resource_cost_per_mille` 0 to [`MAX_CONDITION_PER_MILLE`], and
    /// `risk_per_mille` at most 1000.
    Adjusted {
        duration_per_mille: u32,
        resource_cost_per_mille: u32,
        risk_per_mille: Option<u32>,
    },
}

/// A time-windowed change to one connection, applied by departure instant:
/// a departure at `t` with `window_from <= t < window_until` takes the
/// effect.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EdgeConditionOverlay {
    pub id: EdgeConditionRef,
    pub connection: RoutingConnectionRef,
    pub window_from: SimTime,
    pub window_until: SimTime,
    pub effect: EdgeConditionEffect,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct EdgeAdjustment {
    from: SimTime,
    until: SimTime,
    duration_per_mille: u32,
    resource_cost_per_mille: u32,
    risk_per_mille: Option<u32>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct ConnectionConditions {
    /// Merged closure windows: sorted, disjoint, and non-adjacent.
    closures: Vec<(SimTime, SimTime)>,
    /// Adjustment windows sorted by start; they never overlap.
    adjustments: Vec<EdgeAdjustment>,
}

impl ConnectionConditions {
    /// Merges one connection's closures and orders its adjustments, refusing
    /// overlapping adjustments.
    fn build(
        connection: &RoutingConnectionRef,
        mut entries: Vec<&EdgeConditionOverlay>,
    ) -> Result<Self, RoutingError> {
        if entries.len() > MAX_EDGE_CONDITIONS_PER_CONNECTION {
            return Err(RoutingError::InvalidConditions(format!(
                "connection {} has more than {MAX_EDGE_CONDITIONS_PER_CONNECTION} edge conditions",
                connection.0
            )));
        }
        entries.sort_by(|left, right| {
            (left.window_from, &left.id).cmp(&(right.window_from, &right.id))
        });
        let mut conditions = Self::default();
        let mut last_adjustment: Option<&EdgeConditionOverlay> = None;
        for entry in entries {
            match entry.effect {
                EdgeConditionEffect::Closed => match conditions.closures.last_mut() {
                    Some((_, until)) if entry.window_from <= *until => {
                        *until = (*until).max(entry.window_until);
                    }
                    _ => conditions
                        .closures
                        .push((entry.window_from, entry.window_until)),
                },
                EdgeConditionEffect::Adjusted {
                    duration_per_mille,
                    resource_cost_per_mille,
                    risk_per_mille,
                } => {
                    if let Some(previous) = last_adjustment
                        && entry.window_from < previous.window_until
                    {
                        return Err(RoutingError::InvalidConditions(format!(
                            "edge conditions {} and {} overlap on connection {}",
                            previous.id.0, entry.id.0, connection.0
                        )));
                    }
                    last_adjustment = Some(entry);
                    conditions.adjustments.push(EdgeAdjustment {
                        from: entry.window_from,
                        until: entry.window_until,
                        duration_per_mille,
                        resource_cost_per_mille,
                        risk_per_mille,
                    });
                }
            }
        }
        Ok(conditions)
    }

    fn adjustment_at(&self, at: SimTime) -> Option<&EdgeAdjustment> {
        let index = self
            .adjustments
            .partition_point(|adjustment| adjustment.from <= at);
        let adjustment = self.adjustments.get(index.checked_sub(1)?)?;
        (at < adjustment.until).then_some(adjustment)
    }
}

/// A validated set of time-windowed edge conditions, indexed by connection.
///
/// Built once (O(n log n) in the overlays) and applied by
/// [`RoutingIndex::plan_route_with_conditions`] with one ordered lookup per
/// relaxed edge, so a condition change never rebuilds the network. Closures
/// may overlap anything; two `Adjusted` windows on one connection must not
/// overlap. An overlay naming a connection the queried network does not hold
/// has no effect, so one set can serve several observers' networks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EdgeConditionSet {
    overlays: Vec<EdgeConditionOverlay>,
    by_connection: BTreeMap<RoutingConnectionRef, ConnectionConditions>,
    digest: String,
}

impl Default for EdgeConditionSet {
    fn default() -> Self {
        Self {
            overlays: Vec::new(),
            by_connection: BTreeMap::new(),
            digest: edge_conditions_digest(&[]),
        }
    }
}

impl EdgeConditionSet {
    pub fn new(mut overlays: Vec<EdgeConditionOverlay>) -> Result<Self, RoutingError> {
        if overlays.len() > MAX_EDGE_CONDITIONS {
            return Err(RoutingError::InvalidConditions(format!(
                "at most {MAX_EDGE_CONDITIONS} edge conditions"
            )));
        }
        overlays.sort_by(|left, right| left.id.cmp(&right.id));
        if let Some(pair) = overlays.windows(2).find(|pair| pair[0].id == pair[1].id) {
            return Err(RoutingError::InvalidConditions(format!(
                "duplicate edge condition {}",
                pair[0].id.0
            )));
        }
        let mut grouped = BTreeMap::<RoutingConnectionRef, Vec<&EdgeConditionOverlay>>::new();
        for overlay in &overlays {
            overlay.validate()?;
            grouped
                .entry(overlay.connection.clone())
                .or_default()
                .push(overlay);
        }
        let by_connection = grouped
            .into_iter()
            .map(|(connection, entries)| {
                let conditions = ConnectionConditions::build(&connection, entries)?;
                Ok((connection, conditions))
            })
            .collect::<Result<BTreeMap<_, _>, RoutingError>>()?;
        let digest = edge_conditions_digest(&overlays);
        Ok(Self {
            overlays,
            by_connection,
            digest,
        })
    }

    /// The overlays, sorted by id.
    #[must_use]
    pub fn overlays(&self) -> &[EdgeConditionOverlay] {
        &self.overlays
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.overlays.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.overlays.len()
    }

    /// The content digest of the overlays, recorded by every plan made under
    /// a non-empty set as [`RoutePlan::edge_conditions_digest`].
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }

    fn applied_digest(&self) -> Option<String> {
        (!self.is_empty()).then(|| self.digest.clone())
    }

    fn for_connection(&self, connection: &RoutingConnectionRef) -> Option<&ConnectionConditions> {
        self.by_connection.get(connection)
    }
}

impl EdgeConditionOverlay {
    fn validate(&self) -> Result<(), RoutingError> {
        if self.window_from >= self.window_until {
            return Err(RoutingError::InvalidConditions(format!(
                "edge condition {} has an empty or inverted window",
                self.id.0
            )));
        }
        if let EdgeConditionEffect::Adjusted {
            duration_per_mille,
            resource_cost_per_mille,
            risk_per_mille,
        } = self.effect
            && (!(1..=MAX_CONDITION_PER_MILLE).contains(&duration_per_mille)
                || resource_cost_per_mille > MAX_CONDITION_PER_MILLE
                || risk_per_mille.is_some_and(|risk| risk > PER_MILLE))
        {
            return Err(RoutingError::InvalidConditions(format!(
                "edge condition {} has an out-of-range adjustment",
                self.id.0
            )));
        }
        Ok(())
    }
}

fn edge_conditions_digest(overlays: &[EdgeConditionOverlay]) -> String {
    canonical_digest(&(EDGE_CONDITIONS_DIGEST_DOMAIN, overlays))
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingAlgorithm {
    FifoDijkstraV1,
    BoundedLabelCorrectingV1,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RoutingPolicy {
    pub version: String,
    pub algorithm: RoutingAlgorithm,
    pub allowed_modes: BTreeSet<TransferMode>,
    pub max_arrival_at: Option<SimTime>,
    pub max_expanded_nodes: usize,
    pub max_transfers: usize,
    pub max_risk_per_mille: u64,
}

impl Default for RoutingPolicy {
    fn default() -> Self {
        Self {
            version: "canwu-routing.policy.v1".to_owned(),
            algorithm: RoutingAlgorithm::FifoDijkstraV1,
            allowed_modes: BTreeSet::new(),
            max_arrival_at: None,
            max_expanded_nodes: 10_000,
            max_transfers: 64,
            max_risk_per_mille: 1_000,
        }
    }
}

impl RoutingPolicy {
    fn allows(&self, mode: TransferMode) -> bool {
        self.allowed_modes.is_empty() || self.allowed_modes.contains(&mode)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RoutingRequest {
    pub origin: RoutingNodeRef,
    pub destination: RoutingNodeRef,
    pub departure_at: SimTime,
    pub policy: RoutingPolicy,
    /// Start the route at a point on one connection instead of at `origin`
    /// (downstream gap G-133). The connection must leave `origin`; the plan's
    /// first leg runs on it from [`RouteStart::start_bp`], its minutes
    /// prorated once by [`prorated_leg_duration`], and the search continues
    /// from the connection's `to` node at that leg's arrival. Omitted from
    /// JSON when `None`, so a request without a start keeps its bytes and its
    /// [`RoutingCache`] key. A start at `start_bp` 0 is no start: it is
    /// planned and keyed exactly as `None` ([`Self::effective_start`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<RouteStart>,
}

impl RoutingRequest {
    /// The start the planner acts on: [`Self::start`] unless its `start_bp`
    /// is 0, which is the origin node itself and so no start at all.
    #[must_use]
    pub fn effective_start(&self) -> Option<&RouteStart> {
        self.start.as_ref().filter(|start| start.start_bp != 0)
    }
}

/// Why a [`RouteStart`] names the wrong connection.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InvalidRouteStart {
    /// The network holds no connection with this id.
    UnknownConnection(RoutingConnectionRef),
    /// The connection does not leave the request's origin.
    NotFromOrigin(RoutingConnectionRef),
}

/// Basis points in one whole connection. A point on a connection is counted
/// in basis points from the connection's `from` node: 0 is that node and
/// 10,000 its `to` node.
pub const CONNECTION_BASIS_POINTS: u32 = 10_000;

/// Where a route starts on its first connection: `start_bp` basis points from
/// the connection's `from` node, in `0..10_000`.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RouteStart {
    pub connection: RoutingConnectionRef,
    pub start_bp: u32,
}

/// One point on one connection, `bp` basis points from the connection's own
/// `from` node ([`CONNECTION_BASIS_POINTS`] is its `to` node).
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionPoint {
    pub connection: RoutingConnectionRef,
    pub bp: u32,
}

/// Where something stands: at a node, or at a point on a connection.
///
/// The encoding is untagged: a node encodes as its id string, exactly as a
/// bare [`RoutingNodeRef`] does, and a point as the object
/// `{"connection": .., "bp": ..}`. A field that held a node id before
/// downstream gap G-133 therefore keeps its bytes for every node value.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(untagged)]
pub enum RoutePlace {
    Node(RoutingNodeRef),
    OnConnection(ConnectionPoint),
}

impl RoutePlace {
    /// The node, when the place is one.
    #[must_use]
    pub fn node(&self) -> Option<&RoutingNodeRef> {
        match self {
            Self::Node(node) => Some(node),
            Self::OnConnection(_) => None,
        }
    }

    /// The point on a connection, when the place is one.
    #[must_use]
    pub fn on_connection(&self) -> Option<&ConnectionPoint> {
        match self {
            Self::Node(_) => None,
            Self::OnConnection(point) => Some(point),
        }
    }
}

/// Why a leg's start point is refused.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LegStartRefusal {
    /// `start_bp` is exactly [`CONNECTION_BASIS_POINTS`]: the leg would be
    /// empty.
    EmptyLeg,
    /// `start_bp` is above [`CONNECTION_BASIS_POINTS`].
    OutOfRange,
    /// A leg other than the plan's first starts mid-connection.
    NotFirstLeg,
}

impl LegStartRefusal {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyLeg => "a leg that starts at its connection's far end is empty",
            Self::OutOfRange => "a leg's start point lies beyond its connection",
            Self::NotFirstLeg => "only a plan's first leg may start mid-connection",
        }
    }
}

/// Checks one start point: below [`CONNECTION_BASIS_POINTS`].
pub fn check_start_bp(start_bp: u32) -> Result<(), LegStartRefusal> {
    match start_bp.cmp(&CONNECTION_BASIS_POINTS) {
        Ordering::Less => Ok(()),
        Ordering::Equal => Err(LegStartRefusal::EmptyLeg),
        Ordering::Greater => Err(LegStartRefusal::OutOfRange),
    }
}

/// Checks the start points of a plan's legs: the first leg may start at a
/// point below [`CONNECTION_BASIS_POINTS`], every later leg at its `from`
/// node. The first refusal in leg order is returned; a range refusal on the
/// first leg comes before a later leg's [`LegStartRefusal::NotFirstLeg`].
pub fn check_leg_starts(legs: &[RouteLeg]) -> Result<(), LegStartRefusal> {
    let mut legs = legs.iter();
    if let Some(first) = legs.next() {
        check_start_bp(first.start_bp)?;
    }
    if legs.any(|leg| leg.start_bp != 0) {
        return Err(LegStartRefusal::NotFirstLeg);
    }
    Ok(())
}

/// The minutes of a leg that starts `start_bp` basis points along a
/// connection whose whole traversal takes `full`:
/// `ceil(full × (10,000 − start_bp) / 10,000)`, in exact integer arithmetic.
/// This is the one proration of a mid-connection start; planning applies it
/// once, to the connection's full (condition-adjusted) duration. `None` for a
/// negative `full` or a refused `start_bp` ([`check_start_bp`]).
#[must_use]
pub fn prorated_leg_duration(full: SimDuration, start_bp: u32) -> Option<SimDuration> {
    check_start_bp(start_bp).ok()?;
    let minutes = u128::try_from(full.as_minutes()).ok()?;
    let remaining = u128::from(CONNECTION_BASIS_POINTS - start_bp);
    let prorated = (minutes * remaining).div_ceil(u128::from(CONNECTION_BASIS_POINTS));
    Some(SimDuration::minutes(i64::try_from(prorated).ok()?))
}

/// The point reached on a leg that started `start_bp` basis points along its
/// connection and takes `duration` from its departure, `elapsed` after that
/// departure: `start_bp + floor((10,000 − start_bp) × elapsed / duration)`,
/// with `elapsed` clamped to `0..=duration`, so progress rounds down and the
/// point never passes the connection's `to` node. A leg of no duration is at
/// its `to` node once it departs. `start_bp` is assumed checked
/// ([`check_start_bp`]); a larger value is returned unchanged.
#[must_use]
pub fn point_on_leg(start_bp: u32, duration: SimDuration, elapsed: SimDuration) -> u32 {
    if start_bp >= CONNECTION_BASIS_POINTS {
        return start_bp;
    }
    let duration = u128::try_from(duration.as_minutes()).unwrap_or(0);
    if duration == 0 {
        return CONNECTION_BASIS_POINTS;
    }
    let elapsed = u128::try_from(elapsed.as_minutes())
        .unwrap_or(0)
        .min(duration);
    let remaining = u128::from(CONNECTION_BASIS_POINTS - start_bp);
    // `remaining * elapsed / duration <= remaining < 10,000`.
    let progressed = u32::try_from(remaining * elapsed / duration).unwrap_or(0);
    start_bp + progressed
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_bp(value: &u32) -> bool {
    *value == 0
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct RouteLeg {
    pub connection: RoutingConnectionRef,
    pub from: RoutingNodeRef,
    pub to: RoutingNodeRef,
    pub mode: TransferMode,
    pub planned_departure_at: SimTime,
    pub planned_arrival_at: SimTime,
    /// Where on `connection` the leg starts, in basis points from `from`
    /// (downstream gap G-133). Zero is an ordinary leg from `from` and is
    /// omitted from JSON, so every plan without a mid-connection start keeps
    /// its bytes and digest. Only a plan's first leg may start mid-connection
    /// ([`check_leg_starts`]); its planned times already hold the prorated
    /// minutes ([`prorated_leg_duration`]), so `from` names the connection's
    /// node, not where the traveller stands.
    #[serde(default, skip_serializing_if = "is_zero_bp")]
    pub start_bp: u32,
}

impl RouteLeg {
    /// Where the leg starts: its `from` node, or the point on its connection
    /// when `start_bp` is positive.
    #[must_use]
    pub fn start_place(&self) -> RoutePlace {
        if self.start_bp == 0 {
            RoutePlace::Node(self.from.clone())
        } else {
            RoutePlace::OnConnection(ConnectionPoint {
                connection: self.connection.clone(),
                bp: self.start_bp,
            })
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct RouteCost {
    pub estimated_arrival_at: SimTime,
    pub risk_per_mille: u64,
    pub resource_cost: u64,
    pub transfers: usize,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RoutePlan {
    pub algorithm_version: String,
    pub policy_version: String,
    pub planning_snapshot_digest: String,
    /// The [`EdgeConditionSet::digest`] the plan was made under; `None` when
    /// no condition set, or an empty one, was applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_conditions_digest: Option<String>,
    pub origin: RoutingNodeRef,
    pub destination: RoutingNodeRef,
    pub departure_at: SimTime,
    pub estimated_arrival_at: SimTime,
    pub cost: RouteCost,
    pub legs: Vec<RouteLeg>,
    pub digest: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum RoutingError {
    InvalidNetwork(String),
    InvalidSnapshot(String),
    InvalidConditions(String),
    UnknownOrigin,
    UnknownDestination,
    NoKnownRoute,
    SearchHorizonExceeded,
    ExpansionBudgetExceeded,
    RequirementsUnsatisfied,
    ArithmeticOverflow,
    /// The request's [`RouteStart`] names a connection the network does not
    /// hold or that does not leave the request's origin.
    InvalidStart(InvalidRouteStart),
    /// The request's [`RouteStart::start_bp`] is refused.
    StartRefused(LegStartRefusal),
}

impl fmt::Display for RoutingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidNetwork(message) => {
                write!(formatter, "invalid routing network: {message}")
            }
            Self::InvalidSnapshot(message) => {
                write!(formatter, "invalid planning snapshot: {message}")
            }
            Self::InvalidConditions(message) => {
                write!(formatter, "invalid edge conditions: {message}")
            }
            Self::UnknownOrigin => {
                formatter.write_str("routing origin is not present in the network")
            }
            Self::UnknownDestination => {
                formatter.write_str("routing destination is not present in the network")
            }
            Self::NoKnownRoute => formatter.write_str("no route satisfies the routing policy"),
            Self::SearchHorizonExceeded => {
                formatter.write_str("route departure is outside the planning snapshot horizon")
            }
            Self::ExpansionBudgetExceeded => {
                formatter.write_str("routing expansion budget was exceeded")
            }
            Self::RequirementsUnsatisfied => {
                formatter.write_str("routing requirements are not satisfied")
            }
            Self::ArithmeticOverflow => formatter.write_str("routing arithmetic overflowed"),
            Self::InvalidStart(InvalidRouteStart::UnknownConnection(connection)) => write!(
                formatter,
                "invalid route start: connection {} is not in the network",
                connection.0
            ),
            Self::InvalidStart(InvalidRouteStart::NotFromOrigin(connection)) => write!(
                formatter,
                "invalid route start: connection {} does not leave the request origin",
                connection.0
            ),
            Self::StartRefused(refusal) => {
                write!(formatter, "route start refused: {}", refusal.as_str())
            }
        }
    }
}

impl std::error::Error for RoutingError {}

/// The compiled adjacency of a network: dense node ranks (the endpoints in
/// id order), each node's outgoing connections in stored order, and each
/// connection's rank in id order, which orders route legs exactly as
/// [`RouteLeg`]'s `Ord` does because connection ids are unique.
#[derive(Clone, Debug)]
struct Topology {
    /// Endpoint positions in id order; a node's rank is its index here.
    node_order: Vec<usize>,
    /// `first_edge[rank]..first_edge[rank + 1]` indexes `edges`.
    first_edge: Vec<usize>,
    /// Connection positions grouped by source rank, in stored order.
    edges: Vec<usize>,
    /// Per connection position: the rank of its target node.
    targets: Vec<usize>,
    /// Per connection position: its rank among connection ids.
    connection_ranks: Vec<usize>,
    /// Connection positions in id order (the inverse of `connection_ranks`).
    connections_by_id: Vec<usize>,
    /// What a relaxation reads of each connection, in the order of `edges`,
    /// so a search walks a node's connections through one contiguous slice.
    /// Built only for a [`RoutingIndex`] ([`Self::with_adjacency`]); empty
    /// otherwise.
    adjacent: Vec<AdjacentEdge>,
}

/// The fields of one connection a goal-directed relaxation reads.
#[derive(Clone, Copy, Debug)]
struct AdjacentEdge {
    connection: usize,
    target: usize,
    /// The duration of a [`TraversalModel::Fixed`] connection without an
    /// availability window, which departs at once whenever it is entered;
    /// `None` for every other connection.
    always_fixed: Option<SimDuration>,
    mode: TransferMode,
    risk_per_mille: u32,
    resource_cost: u64,
}

impl Topology {
    fn compile(network: &RoutingNetwork) -> Result<Self, RoutingError> {
        let endpoints = &network.endpoints;
        let mut node_order = (0..endpoints.len()).collect::<Vec<_>>();
        node_order.sort_by(|left, right| endpoints[*left].id.cmp(&endpoints[*right].id));
        if node_order
            .windows(2)
            .any(|pair| endpoints[pair[0]].id == endpoints[pair[1]].id)
        {
            return Err(RoutingError::InvalidNetwork(
                "duplicate endpoint".to_owned(),
            ));
        }
        let rank_of = |node: &RoutingNodeRef| {
            node_order
                .binary_search_by(|position| endpoints[*position].id.cmp(node))
                .ok()
        };
        let connections = &network.connections;
        let mut by_id = (0..connections.len()).collect::<Vec<_>>();
        by_id.sort_by(|left, right| connections[*left].id.cmp(&connections[*right].id));
        if by_id
            .windows(2)
            .any(|pair| connections[pair[0]].id == connections[pair[1]].id)
        {
            return Err(RoutingError::InvalidNetwork(
                "duplicate connection".to_owned(),
            ));
        }
        let mut connection_ranks = vec![0; connections.len()];
        for (rank, position) in by_id.iter().enumerate() {
            connection_ranks[*position] = rank;
        }
        let mut sources = Vec::with_capacity(connections.len());
        let mut targets = Vec::with_capacity(connections.len());
        let mut first_edge = vec![0; endpoints.len() + 1];
        for connection in connections {
            let ranks = rank_of(&connection.from).zip(rank_of(&connection.to));
            connection.validate(ranks.is_some())?;
            let Some((source, target)) = ranks else {
                continue;
            };
            sources.push(source);
            targets.push(target);
            first_edge[source + 1] += 1;
        }
        for rank in 0..endpoints.len() {
            first_edge[rank + 1] += first_edge[rank];
        }
        let mut cursor = first_edge.clone();
        let mut edges = vec![0; connections.len()];
        for (position, source) in sources.into_iter().enumerate() {
            edges[cursor[source]] = position;
            cursor[source] += 1;
        }
        Ok(Self {
            node_order,
            first_edge,
            edges,
            targets,
            connection_ranks,
            connections_by_id: by_id,
            adjacent: Vec::new(),
        })
    }

    /// The same topology with [`Self::adjacent`] built, for a
    /// [`RoutingIndex`]: the goal-directed search reads it, and nothing a
    /// network check or a one-off [`plan_route`] runs does.
    fn with_adjacency(mut self, network: &RoutingNetwork) -> Self {
        self.adjacent = self
            .edges
            .iter()
            .map(|&position| {
                let connection = &network.connections[position];
                AdjacentEdge {
                    connection: position,
                    target: self.targets[position],
                    always_fixed: match connection.traversal {
                        TraversalModel::Fixed { duration }
                            if connection.available_from.is_none()
                                && connection.available_until.is_none() =>
                        {
                            Some(duration)
                        }
                        _ => None,
                    },
                    mode: connection.mode,
                    risk_per_mille: connection.risk_per_mille,
                    resource_cost: connection.resource_cost,
                }
            })
            .collect();
        self
    }

    fn rank(&self, network: &RoutingNetwork, node: &RoutingNodeRef) -> Option<usize> {
        self.node_order
            .binary_search_by(|position| network.endpoints[*position].id.cmp(node))
            .ok()
    }

    fn has_connection(&self, network: &RoutingNetwork, id: &RoutingConnectionRef) -> bool {
        self.connection_position(network, id).is_some()
    }

    /// The stored position of the connection with id `id`.
    fn connection_position(
        &self,
        network: &RoutingNetwork,
        id: &RoutingConnectionRef,
    ) -> Option<usize> {
        self.connections_by_id
            .binary_search_by(|position| network.connections[*position].id.cmp(id))
            .ok()
            .map(|index| self.connections_by_id[index])
    }

    fn outgoing(&self, rank: usize) -> &[usize] {
        &self.edges[self.first_edge[rank]..self.first_edge[rank + 1]]
    }

    /// [`Self::outgoing`] as [`AdjacentEdge`]s (built by
    /// [`Self::with_adjacency`]).
    fn adjacent(&self, rank: usize) -> &[AdjacentEdge] {
        &self.adjacent[self.first_edge[rank]..self.first_edge[rank + 1]]
    }
}

#[derive(Debug)]
struct CompiledNetwork {
    network: RoutingNetwork,
    digest: String,
    topology: Topology,
    reuse: SearchReuse,
}

/// What the searches of one compiled network keep for the next search.
/// Neither part changes an answer.
struct SearchReuse {
    /// The last condition set positioned for this network by a bounded plan
    /// or a `reach` ([`PositionedConditions`]), used only for a set with the
    /// same digest.
    positioned: Mutex<Option<Arc<PositionedConditions>>>,
    /// Clean buffers for goal-directed searches ([`GoalWorkspace`]).
    workspaces: Mutex<Vec<GoalWorkspace>>,
    /// How many workspaces `workspaces` keeps: the machine's available
    /// parallelism, or [`POOLED_GOAL_WORKSPACES_FALLBACK`] when unknown.
    pool_limit: usize,
}

impl SearchReuse {
    fn new() -> Self {
        Self {
            positioned: Mutex::new(None),
            workspaces: Mutex::new(Vec::new()),
            pool_limit: std::thread::available_parallelism()
                .map_or(POOLED_GOAL_WORKSPACES_FALLBACK, std::num::NonZero::get),
        }
    }
}

impl fmt::Debug for SearchReuse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SearchReuse")
            .finish_non_exhaustive()
    }
}

/// A planning snapshot compiled for repeated queries.
///
/// Compiling validates the snapshot and its network, hashes the network once,
/// and builds a dense adjacency index; every query then costs only the
/// search. The compiled network is shared (`Arc`), so cloning an index or
/// moving it to a new read cut with [`Self::reobserve`] is cheap, and an index
/// may be sent to and shared between threads. A host keeps one index per
/// network revision (its `topology_version` and `timetable_version`) and
/// compiles a new one when the network an observer knows changes.
///
/// Plans from an index are identical to [`plan_route`] on the same snapshot,
/// digests included.
///
/// The compiled network also keeps two things between queries, shared by
/// its clones and cuts and freed when the last of them is dropped. Neither
/// changes an answer.
/// - **A condition table**, kept by [`Self::plan_route_with_bound`] and
///   [`Self::reach`]: the last edge-condition set's overlaid connections by
///   position, used only for a set with the same digest. It holds a copy of
///   that set's conditions on this network and one bit per connection.
/// - **Search buffers**, kept by [`Self::plan_route_with_bound`] only: one
///   per bounded search running at once, at most the machine's available
///   parallelism (4 when unknown). Between queries each holds at most
///   544 bytes per node plus 32 KiB (16 bytes per node, and four buffers of
///   at most 2 × nodes entries; larger ones are shrunk when the search ends),
///   about 2.2 MB at 4,000 nodes. While a search runs, its buffers can grow
///   to about 530 bytes per connection (about 11 MB at 20,000 connections)
///   in the worst case, an exhaustive search; typical plans use far less.
#[derive(Clone, Debug)]
pub struct RoutingIndex {
    observer: String,
    observed_at: SimTime,
    valid_until: Option<SimTime>,
    knowledge_cut: String,
    timetable_version: Option<String>,
    compiled: Arc<CompiledNetwork>,
    digest: String,
}

// The index is documented as cheap to clone and shareable between threads;
// its kept state (`SearchReuse`) must not take that away.
const _: () = {
    const fn shareable<T: Clone + Send + Sync>() {}
    shareable::<RoutingIndex>();
};

impl RoutingIndex {
    pub fn new(snapshot: PlanningSnapshot) -> Result<Self, RoutingError> {
        snapshot.validate()?;
        let topology = Topology::compile(&snapshot.network)?.with_adjacency(&snapshot.network);
        let network_digest = snapshot.network.digest();
        let compiled = Arc::new(CompiledNetwork {
            network: snapshot.network,
            digest: network_digest,
            topology,
            reuse: SearchReuse::new(),
        });
        Self::at_cut(
            &compiled,
            snapshot.observer,
            snapshot.observed_at,
            snapshot.valid_until,
            snapshot.knowledge_cut,
            snapshot.timetable_version,
        )
    }

    /// The same compiled network at another read cut, without recompiling.
    ///
    /// The caller names the network revision the observer knows at the new
    /// cut; a `topology_version` or `timetable_version` other than this
    /// index's is refused as `InvalidSnapshot`, and the caller compiles a new
    /// index. The versions are the caller's statement: equal versions are
    /// trusted to name the same network content.
    pub fn reobserve(
        &self,
        topology_version: &str,
        timetable_version: Option<&str>,
        observer: impl Into<String>,
        observed_at: SimTime,
        valid_until: Option<SimTime>,
        knowledge_cut: impl Into<String>,
    ) -> Result<Self, RoutingError> {
        if topology_version != self.compiled.network.version
            || timetable_version != self.timetable_version.as_deref()
        {
            return Err(RoutingError::InvalidSnapshot(
                "the network revision differs from the index's; compile a new index".to_owned(),
            ));
        }
        Self::at_cut(
            &self.compiled,
            observer.into(),
            observed_at,
            valid_until,
            knowledge_cut.into(),
            self.timetable_version.clone(),
        )
    }

    fn at_cut(
        compiled: &Arc<CompiledNetwork>,
        observer: String,
        observed_at: SimTime,
        valid_until: Option<SimTime>,
        knowledge_cut: String,
        timetable_version: Option<String>,
    ) -> Result<Self, RoutingError> {
        validate_cut(observed_at, valid_until)?;
        let digest = snapshot_digest(
            &observer,
            observed_at,
            valid_until,
            &knowledge_cut,
            &compiled.network.version,
            timetable_version.as_deref(),
            &compiled.digest,
        );
        Ok(Self {
            observer,
            observed_at,
            valid_until,
            knowledge_cut,
            timetable_version,
            compiled: Arc::clone(compiled),
            digest,
        })
    }

    /// The planning-snapshot digest every plan from this index records.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }

    #[must_use]
    pub fn network_digest(&self) -> &str {
        &self.compiled.digest
    }

    #[must_use]
    pub fn network(&self) -> &RoutingNetwork {
        &self.compiled.network
    }

    #[must_use]
    pub fn observer(&self) -> &str {
        &self.observer
    }

    #[must_use]
    pub fn observed_at(&self) -> SimTime {
        self.observed_at
    }

    #[must_use]
    pub fn valid_until(&self) -> Option<SimTime> {
        self.valid_until
    }

    #[must_use]
    pub fn knowledge_cut(&self) -> &str {
        &self.knowledge_cut
    }

    #[must_use]
    pub fn topology_version(&self) -> &str {
        &self.compiled.network.version
    }

    #[must_use]
    pub fn timetable_version(&self) -> Option<&str> {
        self.timetable_version.as_deref()
    }

    /// The equivalent planning snapshot (clones the network).
    #[must_use]
    pub fn to_snapshot(&self) -> PlanningSnapshot {
        PlanningSnapshot {
            observer: self.observer.clone(),
            observed_at: self.observed_at,
            valid_until: self.valid_until,
            knowledge_cut: self.knowledge_cut.clone(),
            topology_version: self.compiled.network.version.clone(),
            timetable_version: self.timetable_version.clone(),
            network: self.compiled.network.clone(),
        }
    }

    pub fn plan_route(&self, request: &RoutingRequest) -> Result<RoutePlan, RoutingError> {
        self.plan(request, None)
    }

    /// Plans under time-windowed edge conditions; the plan records the set's
    /// digest unless the set is empty.
    pub fn plan_route_with_conditions(
        &self,
        request: &RoutingRequest,
        conditions: &EdgeConditionSet,
    ) -> Result<RoutePlan, RoutingError> {
        self.plan(request, Some(conditions))
    }

    /// The overlays of `conditions` that name a connection this index's
    /// network does not hold, in id order. They have no effect on its plans;
    /// a host checks a set against the networks it serves with this (a
    /// misspelled connection id shows up here). O(n log connections).
    #[must_use]
    pub fn unmatched_conditions<'a>(
        &self,
        conditions: &'a EdgeConditionSet,
    ) -> Vec<&'a EdgeConditionOverlay> {
        conditions
            .overlays()
            .iter()
            .filter(|overlay| {
                !self
                    .compiled
                    .topology
                    .has_connection(&self.compiled.network, &overlay.connection)
            })
            .collect()
    }

    /// Plans exactly as [`Self::plan_route_with_conditions`] does, searching
    /// towards the destination (A*) with `lower_bound`: the caller's lower
    /// bound on the minutes still needed from a node to the request's
    /// destination (for a courier, the geodesic distance over the class's
    /// fastest pace, rounded down).
    ///
    /// **Same plan.** When the bound is *consistent* — for every connection
    /// `u → v` the search may take, `lower_bound(u)` is at most the minutes
    /// from the arrival at `u` to the arrival at `v` (waiting included) plus
    /// `lower_bound(v)` — the plan is the unbounded plan, digest included,
    /// and every refusal is the same refusal (for the expansion budget, see
    /// **Budget**). A consistent bound is
    /// admissible; geodesic distance over the fastest pace is consistent when
    /// no connection, after any edge condition, beats that pace. The bound
    /// is read once per node per call; the destination's bound is taken as
    /// zero without asking, and a negative bound counts as zero.
    ///
    /// **A wrong bound.** The search checks consistency on every connection
    /// it relaxes and, on the first violation, discards its work and returns
    /// the unbounded search's answer, so a violation it sees costs time and
    /// never changes the plan. A violation on a connection the search never
    /// relaxes (a bound that overestimates at a node it then never expands)
    /// goes unseen, and the answer may then be another valid route under the
    /// request's policy, or a refusal where the unbounded search finds one.
    /// No plan or refusal is kept either way; the index keeps only what
    /// makes the next search faster (see [`RoutingIndex`]).
    ///
    /// **Budget.** `max_expanded_nodes` counts the nodes the goal-directed
    /// search settles (a stale queue entry is not counted). With a consistent
    /// bound it settles no node the unbounded search would not, so it never
    /// refuses a request that search answers; it may answer one that search
    /// refuses only for its budget, with the plan an unlimited budget gives.
    ///
    /// A request with a [`RoutingRequest::start`] is planned from its first
    /// leg as in the unbounded search. A [`RoutingAlgorithm::BoundedLabelCorrectingV1`]
    /// policy is planned by the unbounded label-correcting search and the
    /// bound is not read: goal direction applies to `FifoDijkstraV1` only.
    pub fn plan_route_with_bound(
        &self,
        request: &RoutingRequest,
        conditions: &EdgeConditionSet,
        mut lower_bound: impl FnMut(&RoutingNodeRef) -> SimDuration,
    ) -> Result<RoutePlan, RoutingError> {
        let search = self
            .search(Some(conditions))
            .with_adaptive_lookup(&self.compiled.reuse.positioned);
        let label = search.solve_bounded(request, self.valid_until, &mut lower_bound)?;
        Ok(self.finish(request, &search, &label))
    }

    /// Every node a traveller leaving `origin` at `departure_at` reaches by
    /// `departure_at + horizon`, in one search, sorted by node id, each with
    /// the arrival its plan gives it. The origin is listed at `departure_at`.
    ///
    /// Each arrival is the `estimated_arrival_at` of
    /// [`Self::plan_route_with_conditions`] to that node with the same
    /// origin, departure, `policy`, and `conditions` (the `FifoDijkstraV1`
    /// search, whatever `policy.algorithm` says): the arrival of the label
    /// that search keeps. At each node it keeps the least (by arrival, risk,
    /// cost, transfers, then legs) of the extensions of its predecessors'
    /// kept labels that the policy's limits allow; it does not search every
    /// route within the limits. So under a cap or a timetable that is not
    /// first-in, first-out the arrival need not be the earliest possible, and
    /// a node can go unlisted although a route to it within the limits
    /// exists (the plan then refuses it as [`RoutingError::NoKnownRoute`]
    /// too). A node is listed exactly
    /// when that plan arrives within the horizon, provided the plan stays
    /// within its own `max_expanded_nodes`: the plan counts every queue pop,
    /// stale ones included, so under a smaller budget it can refuse a node
    /// this lists. A negative horizon reaches nothing; a horizon past the
    /// representable range has no limit; `policy.max_arrival_at` still
    /// applies.
    ///
    /// `policy.max_expanded_nodes` counts the nodes the search settles; a
    /// search that would settle more is refused as
    /// [`RoutingError::ExpansionBudgetExceeded`]. An unknown origin is
    /// [`RoutingError::UnknownOrigin`], and a departure after the index's
    /// `valid_until` is [`RoutingError::SearchHorizonExceeded`], as for a
    /// plan. A start part-way along a connection is not taken here: plan the
    /// first leg, then reach from the connection's `to` node at its arrival
    /// (that leg's risk, cost, and transfer then do not count toward the
    /// policy's limits).
    pub fn reach(
        &self,
        origin: &RoutingNodeRef,
        departure_at: SimTime,
        horizon: SimDuration,
        policy: &RoutingPolicy,
        conditions: &EdgeConditionSet,
    ) -> Result<Vec<(RoutingNodeRef, SimTime)>, RoutingError> {
        self.search(Some(conditions))
            .with_adaptive_lookup(&self.compiled.reuse.positioned)
            .reach(origin, departure_at, horizon, policy, self.valid_until)
    }

    fn search<'a>(&'a self, conditions: Option<&'a EdgeConditionSet>) -> Search<'a> {
        Search {
            network: &self.compiled.network,
            topology: &self.compiled.topology,
            conditions: conditions.filter(|conditions| !conditions.is_empty()),
            lookup: ConditionLookup::ById,
            workspaces: Some(&self.compiled.reuse),
        }
    }

    fn finish(&self, request: &RoutingRequest, search: &Search<'_>, label: &Label) -> RoutePlan {
        finish_plan(
            request,
            self.digest.clone(),
            search.conditions.and_then(EdgeConditionSet::applied_digest),
            label,
            search,
        )
    }

    fn plan(
        &self,
        request: &RoutingRequest,
        conditions: Option<&EdgeConditionSet>,
    ) -> Result<RoutePlan, RoutingError> {
        let search = self.search(conditions);
        let label = search.solve(request, self.valid_until)?;
        Ok(self.finish(request, &search, &label))
    }
}

/// Plans one request from a snapshot. Validates and compiles the snapshot and
/// hashes its network on every call; compile a [`RoutingIndex`] to answer
/// several requests from one snapshot.
pub fn plan_route(
    snapshot: &PlanningSnapshot,
    request: &RoutingRequest,
) -> Result<RoutePlan, RoutingError> {
    snapshot.validate()?;
    let topology = Topology::compile(&snapshot.network)?;
    let search = Search {
        network: &snapshot.network,
        topology: &topology,
        conditions: None,
        lookup: ConditionLookup::ById,
        workspaces: None,
    };
    let label = search.solve(request, snapshot.valid_until)?;
    Ok(finish_plan(
        request,
        snapshot.digest(),
        None,
        &label,
        &search,
    ))
}

/// One step of a route under construction. Steps form a persistent list from
/// the newest leg back to the origin, so extending a label allocates one
/// step instead of copying the route.
#[derive(Debug)]
struct Step {
    connection: usize,
    connection_rank: usize,
    departure_at: SimTime,
    arrival_at: SimTime,
    /// Positive only on a route's first step when the request starts
    /// mid-connection; every route of one search shares that step.
    start_bp: u32,
    depth: usize,
    parent: Path,
}

type Path = Option<Rc<Step>>;

impl Step {
    fn key(&self) -> (usize, SimTime, SimTime) {
        (self.connection_rank, self.departure_at, self.arrival_at)
    }
}

fn depth(path: &Path) -> usize {
    path.as_ref().map_or(0, |step| step.depth)
}

/// Compares two routes leg by leg from the origin, as `Vec<RouteLeg>`'s
/// `Ord` does.
fn compare_paths(left: &Path, right: &Path) -> Ordering {
    if depth(left) != depth(right) {
        return collect_keys(left).cmp(&collect_keys(right));
    }
    // Walk both routes back towards the origin until they share a step; the
    // difference nearest the origin decides.
    let (mut left, mut right) = (left.as_deref(), right.as_deref());
    let mut decided = Ordering::Equal;
    while let (Some(left_step), Some(right_step)) = (left, right) {
        if std::ptr::eq(left_step, right_step) {
            break;
        }
        let ordering = left_step.key().cmp(&right_step.key());
        if ordering != Ordering::Equal {
            decided = ordering;
        }
        left = left_step.parent.as_deref();
        right = right_step.parent.as_deref();
    }
    decided
}

fn collect_keys(path: &Path) -> Vec<(usize, SimTime, SimTime)> {
    let mut keys = Vec::with_capacity(depth(path));
    let mut step = path.as_deref();
    while let Some(current) = step {
        keys.push(current.key());
        step = current.parent.as_deref();
    }
    keys.reverse();
    keys
}

#[derive(Clone, Debug)]
struct Label {
    arrival_at: SimTime,
    risk_per_mille: u64,
    resource_cost: u64,
    transfers: usize,
    path: Path,
}

impl Label {
    fn start(departure_at: SimTime) -> Self {
        Self {
            arrival_at: departure_at,
            risk_per_mille: 0,
            resource_cost: 0,
            transfers: 0,
            path: None,
        }
    }

    fn scalar_key(&self) -> (SimTime, u64, u64, usize) {
        (
            self.arrival_at,
            self.risk_per_mille,
            self.resource_cost,
            self.transfers,
        )
    }

    /// The label order: arrival, risk, resource cost, transfers, then the
    /// legs from the origin.
    fn cmp_key(&self, other: &Self) -> Ordering {
        self.scalar_key()
            .cmp(&other.scalar_key())
            .then_with(|| compare_paths(&self.path, &other.path))
    }

    /// The same label: equal scalars and the same route object. Labels only
    /// ever improve strictly, so this matches full equality.
    fn is(&self, other: &Self) -> bool {
        self.scalar_key() == other.scalar_key()
            && match (&self.path, &other.path) {
                (Some(left), Some(right)) => Rc::ptr_eq(left, right),
                (None, None) => true,
                _ => false,
            }
    }
}

struct QueueEntry {
    node: usize,
    label: Label,
}

impl QueueEntry {
    fn cmp_key(&self, other: &Self) -> Ordering {
        self.label
            .scalar_key()
            .cmp(&other.label.scalar_key())
            .then_with(|| self.node.cmp(&other.node))
            .then_with(|| compare_paths(&self.label.path, &other.label.path))
    }
}

impl PartialEq for QueueEntry {
    fn eq(&self, other: &Self) -> bool {
        self.cmp_key(other) == Ordering::Equal
    }
}

impl Eq for QueueEntry {}

impl Ord for QueueEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other.cmp_key(self)
    }
}

impl PartialOrd for QueueEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct Search<'a> {
    network: &'a RoutingNetwork,
    topology: &'a Topology,
    conditions: Option<&'a EdgeConditionSet>,
    lookup: ConditionLookup<'a>,
    /// The compiled network's pool of goal-directed workspaces, if any.
    workspaces: Option<&'a SearchReuse>,
}

/// After how many relaxations per overlaid connection a search with an
/// adaptive lookup ([`Search::with_adaptive_lookup`]) stops looking
/// conditions up by connection id and builds its position table.
///
/// Positioning one overlaid connection is one binary search over every
/// connection id (log2 connections string comparisons, about 14 on 20,000
/// connections); looking one relaxation up by id is one ordered search over
/// the overlaid ids (at least log2 overlaid, about 8 on 200; more in
/// practice, since a B-tree scans each node). In this model the two cost the
/// same after overlaid × log2 connections / log2 overlaid relaxations: on
/// 20,000 connections about 2.2 times the overlaid count at 100, 1.9 at 200
/// and 1.1 at 10,000, and less once the B-tree's scans are counted, so about
/// 1 to 2 times. A search that stops before twice the overlaid count never
/// pays for the table (its lookups cost what the unbounded search's cost).
/// One that goes on spends, in the model, at most 1 + 2 × log2 overlaid /
/// log2 connections times what the better of the two fixed choices would
/// (about 2.1 at 200, 2.9 at 10,000): within about 3×. The table is then
/// kept on the compiled network, and the next search under a set with the
/// same digest starts with it, so it is built once per set and network.
const POSITION_AFTER_RELAXATIONS_PER_OVERLAID: usize = 2;

/// How a search finds the conditions of a connection it relaxes. Both ways
/// find the same conditions, so the choice never changes an answer.
enum ConditionLookup<'a> {
    /// By connection id on every relaxation (the unbounded searches).
    ById,
    /// By id for the first `switch_after` relaxations, then from a table of
    /// the overlaid connections by position, built once
    /// ([`POSITION_AFTER_RELAXATIONS_PER_OVERLAID`]).
    /// A table the compiled network already holds for the same set (by
    /// digest) is used from the first relaxation.
    Adaptive {
        relaxations: Cell<usize>,
        switch_after: usize,
        positioned: OnceCell<Arc<PositionedConditions>>,
        cache: &'a Mutex<Option<Arc<PositionedConditions>>>,
    },
}

/// The overlaid connections of one condition set by stored position in one
/// network: a bit per connection position marking the overlaid ones, so a
/// connection without conditions costs one bit test, and the overlaid ones'
/// conditions sorted by position. Kept on the compiled network under the
/// set's digest, which names its overlays, so a later search under an equal
/// set reuses it.
struct PositionedConditions {
    digest: String,
    overlaid: Vec<u64>,
    table: Vec<(usize, ConnectionConditions)>,
}

impl PositionedConditions {
    fn get(&self, connection: usize) -> Option<&ConnectionConditions> {
        if self.overlaid[connection / 64] & (1 << (connection % 64)) == 0 {
            return None;
        }
        self.table
            .binary_search_by_key(&connection, |(position, _)| *position)
            .ok()
            .map(|index| &self.table[index].1)
    }
}

fn lock_positioned(
    cache: &Mutex<Option<Arc<PositionedConditions>>>,
) -> MutexGuard<'_, Option<Arc<PositionedConditions>>> {
    cache.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a request's search begins, once the request is checked.
enum Prepared {
    /// The request starts at its destination: the plan is this label.
    Arrived(Label),
    Search {
        origin: usize,
        start: Label,
        destination: usize,
    },
}

/// One extension of a label over a connection, before a step is allocated
/// for it.
struct Advance {
    departure_at: SimTime,
    arrival_at: SimTime,
    risk_per_mille: u64,
    resource_cost: u64,
    transfers: usize,
}

impl Advance {
    fn scalar_key(&self) -> (SimTime, u64, u64, usize) {
        (
            self.arrival_at,
            self.risk_per_mille,
            self.resource_cost,
            self.transfers,
        )
    }
}

/// The caller's lower bounds, read once per node per search: whole minutes,
/// never negative, and zero at the destination.
struct LowerBounds<'s, 'w, 'f> {
    network: &'s RoutingNetwork,
    topology: &'s Topology,
    destination: usize,
    /// Per node rank: the bound in minutes, or `UNREAD_BOUND`.
    minutes: &'w mut [i64],
    lower_bound: &'f mut dyn FnMut(&RoutingNodeRef) -> SimDuration,
}

const UNREAD_BOUND: i64 = -1;

impl LowerBounds<'_, '_, '_> {
    fn at(&mut self, node: usize) -> i64 {
        if node == self.destination {
            return 0;
        }
        let known = self.minutes[node];
        if known != UNREAD_BOUND {
            return known;
        }
        let id = &self.network.endpoints[self.topology.node_order[node]].id;
        let minutes = (self.lower_bound)(id).as_minutes().max(0);
        self.minutes[node] = minutes;
        minutes
    }
}

/// The goal-directed queue key of an arrival at a node whose bound is
/// `bound_minutes`: the arrival plus the bound, in `i128` so no sum
/// overflows.
fn goal_key(arrival_at: SimTime, bound_minutes: i64) -> i128 {
    i128::from(arrival_at.as_minutes()) + i128::from(bound_minutes)
}

/// One label of the goal-directed search, kept in a per-search arena
/// instead of a reference-counted step: the label's scalars, its last leg,
/// and the arena index of the label it extends. Entry 0 is the start label,
/// whose route is the request's start path. An arena entry stands for
/// exactly one step the unbounded search would allocate, so comparing two
/// arena routes walks the same steps [`compare_paths`] walks.
#[derive(Clone, Copy)]
struct ArenaLabel {
    arrival_at: SimTime,
    /// The last leg's departure (unused for the start label).
    departure_at: SimTime,
    risk_per_mille: u64,
    resource_cost: u64,
    transfers: usize,
    /// The last leg's connection position (unused for the start label).
    connection: usize,
    /// The arena index of the extended label; `NO_LABEL` for the start.
    parent: usize,
}

const NO_LABEL: usize = usize::MAX;

impl ArenaLabel {
    fn scalar_key(&self) -> (SimTime, u64, u64, usize) {
        (
            self.arrival_at,
            self.risk_per_mille,
            self.resource_cost,
            self.transfers,
        )
    }

    /// The scalars as a [`Label`] without a route, for [`Search::advance`].
    fn scalars(&self) -> Label {
        Label {
            arrival_at: self.arrival_at,
            risk_per_mille: self.risk_per_mille,
            resource_cost: self.resource_cost,
            transfers: self.transfers,
            path: None,
        }
    }
}

/// A queue entry of the goal-directed search: the arrival plus the node's
/// lower bound (`key`), then risk, resource cost, transfers, and node, as
/// [`QueueEntry`] orders with the arrival replaced by `key`. The route
/// tie-break [`QueueEntry`] ends with only ever orders two entries of one
/// node with equal scalars, of which at most one is the node's present
/// label and the other is skipped as stale, so the arena index stands in for
/// it without changing which label any node is settled with, or when.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct GoalEntry {
    key: i128,
    risk_per_mille: u64,
    resource_cost: u64,
    transfers: usize,
    node: usize,
    label: usize,
}

/// The goal-directed search's queue, a bucket queue on whole-minute keys:
/// one bucket per key in a circular window of `GOAL_WINDOW` keys from
/// `floor`, the least queued key, and a binary heap for keys past the window.
/// The entries of key `floor` wait in `least`, a binary heap, so entries
/// leave in [`GoalEntry`] order. It needs every pushed key to be at least
/// `floor`, which the search guarantees (a key below the expanded entry's
/// ends the search).
///
/// While the window holds entries, `pop` steps the floor one minute at a
/// time, so a search pays one cheap step per minute of key range it
/// crosses: nothing on a road network, where the open keys span the bound's
/// slack, but tens of µs for a thin frontier spread over weeks (a loose
/// bound on a route of about 40,000 minutes). An occupancy bitmap over the
/// window would skip empty minutes if that ever shows in a profile. An empty
/// window jumps straight to the least key beyond it.
struct GoalQueue<'w> {
    floor: i128,
    /// The bucket of `floor`.
    cursor: usize,
    least: &'w mut BinaryHeap<Reverse<GoalEntry>>,
    /// Per window slot: the last entry pushed to it in `linked`, or
    /// `NO_LABEL`.
    heads: &'w mut [usize],
    /// The window's entries, each with the index of the next one in its
    /// bucket.
    linked: &'w mut Vec<(GoalEntry, usize)>,
    in_window: usize,
    beyond: &'w mut BinaryHeap<Reverse<GoalEntry>>,
}

/// The keys the goal-directed queue's window holds, a power of two: more
/// than one connection's minutes plus its wait in most networks, so the
/// heap beyond the window is rarely used.
const GOAL_WINDOW: usize = 4_096;
const GOAL_WINDOW_KEYS: i128 = 4_096;

impl<'w> GoalQueue<'w> {
    /// A queue holding `first`, in a clean workspace's buffers.
    fn new(workspace: &'w mut GoalBuffers, first: GoalEntry) -> Self {
        workspace.least.push(Reverse(first));
        Self {
            floor: first.key,
            cursor: 0,
            least: &mut workspace.least,
            heads: &mut workspace.heads,
            linked: &mut workspace.linked,
            in_window: 0,
            beyond: &mut workspace.beyond,
        }
    }

    fn push(&mut self, entry: GoalEntry) {
        let ahead = entry.key - self.floor;
        // One comparison: a key below the floor would circle between the
        // window and the heap beyond it forever, so it fails loudly instead.
        assert!(
            ahead >= 0,
            "a goal-directed key fell below the queue's floor"
        );
        match usize::try_from(ahead) {
            Ok(0) => self.least.push(Reverse(entry)),
            Ok(ahead) if ahead < GOAL_WINDOW => {
                let slot = (self.cursor + ahead) % GOAL_WINDOW;
                self.linked.push((entry, self.heads[slot]));
                self.heads[slot] = self.linked.len() - 1;
                self.in_window += 1;
            }
            _ => self.beyond.push(Reverse(entry)),
        }
    }

    /// Moves the entries beyond the window that the window now reaches.
    fn admit(&mut self) {
        while let Some(&Reverse(entry)) = self.beyond.peek() {
            if entry.key - self.floor >= GOAL_WINDOW_KEYS {
                break;
            }
            self.beyond.pop();
            self.push(entry);
        }
    }

    fn pop(&mut self) -> Option<GoalEntry> {
        loop {
            if let Some(Reverse(entry)) = self.least.pop() {
                return Some(entry);
            }
            if self.in_window == 0 {
                // Jump to the least key beyond the window.
                self.floor = self.beyond.peek()?.0.key;
                self.admit();
                continue;
            }
            loop {
                self.cursor = (self.cursor + 1) % GOAL_WINDOW;
                self.floor += 1;
                self.admit();
                if self.heads[self.cursor] != NO_LABEL {
                    break;
                }
            }
            let mut at = std::mem::replace(&mut self.heads[self.cursor], NO_LABEL);
            while at != NO_LABEL {
                let (entry, next) = self.linked[at];
                self.least.push(Reverse(entry));
                self.in_window -= 1;
                at = next;
            }
        }
    }
}

/// The queue's buffers in a [`GoalWorkspace`].
#[derive(Default)]
struct GoalBuffers {
    least: BinaryHeap<Reverse<GoalEntry>>,
    heads: Vec<usize>,
    linked: Vec<(GoalEntry, usize)>,
    beyond: BinaryHeap<Reverse<GoalEntry>>,
}

/// The buffers of one goal-directed search, kept between searches in a
/// pool on the compiled network, so a search neither allocates them nor
/// starts from cold memory. A pooled workspace is clean: no bound read, no
/// present label, and the arena and queue empty. Reuse changes no answer.
#[derive(Default)]
struct GoalWorkspace {
    /// Per node rank: the bound in minutes, or `UNREAD_BOUND`.
    minutes: Vec<i64>,
    /// Per node rank: the arena index of the node's present label, or
    /// `NO_LABEL`.
    present: Vec<usize>,
    arena: Vec<ArenaLabel>,
    queue: GoalBuffers,
}

/// How many clean workspaces a compiled network keeps when the machine's
/// parallelism is unknown; a search beyond the pool's limit at once
/// allocates its own.
const POOLED_GOAL_WORKSPACES_FALLBACK: usize = 4;

/// The entries, per node, that each of a pooled workspace's growing buffers
/// (arena, linked window entries, and the two heaps) keeps between searches;
/// a buffer grown past it is shrunk back. Twice the nodes covers an
/// exhaustive search on a road network (about 1.5 labels per node), so the
/// shrink is rare.
const POOLED_ENTRIES_PER_NODE: usize = 2;

impl GoalWorkspace {
    /// Cleans the workspace for the pool, shrinking every growing buffer to
    /// at most `cap` entries.
    fn clean(&mut self, cap: usize) {
        self.minutes.fill(UNREAD_BOUND);
        self.present.fill(NO_LABEL);
        self.queue.heads.fill(NO_LABEL);
        self.arena.clear();
        self.queue.linked.clear();
        self.queue.least.clear();
        self.queue.beyond.clear();
        if self.arena.capacity() > cap {
            self.arena.shrink_to(cap);
        }
        if self.queue.linked.capacity() > cap {
            self.queue.linked.shrink_to(cap);
        }
        if self.queue.least.capacity() > cap {
            self.queue.least.shrink_to(cap);
        }
        if self.queue.beyond.capacity() > cap {
            self.queue.beyond.shrink_to(cap);
        }
    }
}

/// A clean workspace for one search, taken from the pool (or new) and
/// cleaned back into it when dropped, on every return and on a panic.
struct WorkspaceLease<'p> {
    pool: Option<&'p SearchReuse>,
    workspace: GoalWorkspace,
}

impl<'p> WorkspaceLease<'p> {
    fn take(pool: Option<&'p SearchReuse>, node_count: usize) -> Self {
        let mut workspace = pool
            .and_then(|pool| {
                pool.workspaces
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .pop()
            })
            .unwrap_or_default();
        workspace.minutes.resize(node_count, UNREAD_BOUND);
        workspace.present.resize(node_count, NO_LABEL);
        workspace.queue.heads.resize(GOAL_WINDOW, NO_LABEL);
        Self { pool, workspace }
    }
}

impl Drop for WorkspaceLease<'_> {
    fn drop(&mut self) {
        let Some(pool) = self.pool else {
            return;
        };
        let mut workspace = std::mem::take(&mut self.workspace);
        let cap = workspace
            .present
            .len()
            .saturating_mul(POOLED_ENTRIES_PER_NODE);
        workspace.clean(cap);
        let mut pooled = pool
            .workspaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if pooled.len() < pool.pool_limit {
            pooled.push(workspace);
        }
    }
}

impl<'a> Search<'a> {
    /// The same search with an adaptive condition lookup: by connection id
    /// at first, then, once the search has relaxed
    /// [`POSITION_AFTER_RELAXATIONS_PER_OVERLAID`] connections per overlaid
    /// connection, by position from a table built once (O(overlaid × log
    /// connections)), so a relaxed connection costs a bit test (and, if
    /// overlaid, an integer binary search) instead of an ordered lookup by
    /// id. A short search never builds the
    /// table. The table is left in `cache` (the compiled network's), and a
    /// search under a set with the same digest starts from it, so after the
    /// first long search under a set every relaxation is looked up by
    /// position. The conditions found are the same, so every answer is the
    /// same.
    fn with_adaptive_lookup(mut self, cache: &'a Mutex<Option<Arc<PositionedConditions>>>) -> Self {
        if let Some(conditions) = self.conditions {
            let positioned = OnceCell::new();
            if let Some(cached) = lock_positioned(cache)
                .as_ref()
                .filter(|cached| cached.digest == conditions.digest)
            {
                positioned.get_or_init(|| Arc::clone(cached));
            }
            self.lookup = ConditionLookup::Adaptive {
                relaxations: Cell::new(0),
                switch_after: conditions
                    .by_connection
                    .len()
                    .saturating_mul(POSITION_AFTER_RELAXATIONS_PER_OVERLAID),
                positioned,
                cache,
            };
        }
        self
    }

    /// The overlaid connections of `conditions` by stored position, sorted;
    /// an overlay naming no connection of the network is left out.
    fn position_conditions(&self, conditions: &EdgeConditionSet) -> PositionedConditions {
        let mut table = conditions
            .by_connection
            .iter()
            .filter_map(|(connection, entry)| {
                self.topology
                    .connection_position(self.network, connection)
                    .map(|position| (position, entry.clone()))
            })
            .collect::<Vec<_>>();
        table.sort_unstable_by_key(|(position, _)| *position);
        let mut overlaid = vec![0_u64; self.network.connections.len().div_ceil(64)];
        for (position, _) in &table {
            overlaid[position / 64] |= 1 << (position % 64);
        }
        PositionedConditions {
            digest: conditions.digest.clone(),
            overlaid,
            table,
        }
    }

    /// The conditions of the connection at `connection`, through the
    /// search's lookup.
    fn conditions_for(&self, connection: usize) -> Option<&ConnectionConditions> {
        let conditions = self.conditions?;
        if let ConditionLookup::Adaptive {
            relaxations,
            switch_after,
            positioned,
            cache,
        } = &self.lookup
        {
            let table = positioned.get().or_else(|| {
                let seen = relaxations.get() + 1;
                relaxations.set(seen);
                (seen > *switch_after).then(|| {
                    positioned.get_or_init(|| {
                        let built = Arc::new(self.position_conditions(conditions));
                        *lock_positioned(cache) = Some(Arc::clone(&built));
                        built
                    })
                })
            });
            if let Some(table) = table {
                return table.get(connection);
            }
        }
        conditions.for_connection(&self.network.connections[connection].id)
    }

    fn solve(
        &self,
        request: &RoutingRequest,
        valid_until: Option<SimTime>,
    ) -> Result<Label, RoutingError> {
        let (origin, start, destination) = match self.prepare(request, valid_until)? {
            Prepared::Arrived(label) => return Ok(label),
            Prepared::Search {
                origin,
                start,
                destination,
            } => (origin, start, destination),
        };
        match request.policy.algorithm {
            RoutingAlgorithm::FifoDijkstraV1 => {
                self.solve_dijkstra(request, origin, start, destination)
            }
            RoutingAlgorithm::BoundedLabelCorrectingV1 => {
                self.solve_label_correcting(request, origin, start, destination)
            }
        }
    }

    /// [`Self::solve`] towards the destination under a lower bound: the
    /// goal-directed search for `FifoDijkstraV1`, falling back to the
    /// unbounded search when the bound proves inconsistent.
    fn solve_bounded(
        &self,
        request: &RoutingRequest,
        valid_until: Option<SimTime>,
        lower_bound: &mut dyn FnMut(&RoutingNodeRef) -> SimDuration,
    ) -> Result<Label, RoutingError> {
        let (origin, start, destination) = match self.prepare(request, valid_until)? {
            Prepared::Arrived(label) => return Ok(label),
            Prepared::Search {
                origin,
                start,
                destination,
            } => (origin, start, destination),
        };
        match request.policy.algorithm {
            RoutingAlgorithm::FifoDijkstraV1 => {
                match self.solve_goal_directed(request, origin, &start, destination, lower_bound)? {
                    Some(label) => Ok(label),
                    None => self.solve_dijkstra(request, origin, start, destination),
                }
            }
            RoutingAlgorithm::BoundedLabelCorrectingV1 => {
                self.solve_label_correcting(request, origin, start, destination)
            }
        }
    }

    /// Checks a request and finds where its search begins, in the order every
    /// search refuses: unknown origin, unknown destination, a departure past
    /// the snapshot, then the start on a connection.
    fn prepare(
        &self,
        request: &RoutingRequest,
        valid_until: Option<SimTime>,
    ) -> Result<Prepared, RoutingError> {
        let origin = self
            .topology
            .rank(self.network, &request.origin)
            .ok_or(RoutingError::UnknownOrigin)?;
        let destination = self
            .topology
            .rank(self.network, &request.destination)
            .ok_or(RoutingError::UnknownDestination)?;
        if valid_until.is_some_and(|until| request.departure_at > until) {
            return Err(RoutingError::SearchHorizonExceeded);
        }
        let (origin, start) = match request.effective_start() {
            None => (origin, Label::start(request.departure_at)),
            Some(start) => self.start_on_connection(request, start)?,
        };
        if origin == destination {
            return Ok(Prepared::Arrived(start));
        }
        Ok(Prepared::Search {
            origin,
            start,
            destination,
        })
    }

    /// The route's first leg when the request starts mid-connection: the
    /// named connection, which must leave the origin, entered at or after the
    /// requested departure from `start_bp`, under the same policy limits as
    /// any leg. Returns the connection's `to` node and the one-leg label the
    /// search continues from.
    fn start_on_connection(
        &self,
        request: &RoutingRequest,
        start: &RouteStart,
    ) -> Result<(usize, Label), RoutingError> {
        check_start_bp(start.start_bp).map_err(RoutingError::StartRefused)?;
        let connection = self
            .topology
            .connection_position(self.network, &start.connection)
            .ok_or_else(|| {
                RoutingError::InvalidStart(InvalidRouteStart::UnknownConnection(
                    start.connection.clone(),
                ))
            })?;
        if self.network.connections[connection].from != request.origin {
            return Err(RoutingError::InvalidStart(
                InvalidRouteStart::NotFromOrigin(start.connection.clone()),
            ));
        }
        let label = self
            .extend_from(
                &Label::start(request.departure_at),
                connection,
                &request.policy,
                start.start_bp,
            )
            .ok_or(RoutingError::NoKnownRoute)?;
        Ok((self.topology.targets[connection], label))
    }

    fn extend(&self, label: &Label, connection: usize, policy: &RoutingPolicy) -> Option<Label> {
        self.extend_from(label, connection, policy, 0)
    }

    fn extend_from(
        &self,
        label: &Label,
        connection: usize,
        policy: &RoutingPolicy,
        start_bp: u32,
    ) -> Option<Label> {
        let advance = self.advance(label, connection, policy, start_bp)?;
        Some(self.label_after(label, connection, start_bp, &advance))
    }

    /// `label` extended over `connection` under `policy`, without allocating
    /// the step: `None` when the policy, the connection's availability, a
    /// closure, or arithmetic refuses it.
    fn advance(
        &self,
        label: &Label,
        connection: usize,
        policy: &RoutingPolicy,
        start_bp: u32,
    ) -> Option<Advance> {
        let edge = &self.network.connections[connection];
        if !policy.allows(edge.mode) || label.transfers >= policy.max_transfers {
            return None;
        }
        let conditions = self.conditions_for(connection);
        let traversal = edge.traverse_after(label.arrival_at, conditions, start_bp)?;
        Self::advance_over(label, policy, &traversal)
    }

    /// [`Self::advance`] over an [`AdjacentEdge`] from its node (no start
    /// point): the same answer, computed from the compact record when the
    /// connection is always open, fixed, and without conditions.
    fn advance_adjacent(
        &self,
        label: &Label,
        edge: &AdjacentEdge,
        policy: &RoutingPolicy,
    ) -> Option<Advance> {
        if !policy.allows(edge.mode) || label.transfers >= policy.max_transfers {
            return None;
        }
        let conditions = self.conditions_for(edge.connection);
        let traversal = match (edge.always_fixed, conditions) {
            (Some(duration), None) => EdgeTraversal {
                departure_at: label.arrival_at,
                arrival_at: label.arrival_at.checked_add(duration)?,
                risk_per_mille: edge.risk_per_mille,
                resource_cost: edge.resource_cost,
            },
            _ => self.network.connections[edge.connection].traverse_after(
                label.arrival_at,
                conditions,
                0,
            )?,
        };
        Self::advance_over(label, policy, &traversal)
    }

    /// The tail of [`Self::advance`]: `label`'s scalars after `traversal`,
    /// or `None` past the policy's limits or on overflow.
    fn advance_over(
        label: &Label,
        policy: &RoutingPolicy,
        traversal: &EdgeTraversal,
    ) -> Option<Advance> {
        let risk_per_mille = label
            .risk_per_mille
            .checked_add(u64::from(traversal.risk_per_mille))?;
        let resource_cost = label.resource_cost.checked_add(traversal.resource_cost)?;
        let transfers = label.transfers + 1;
        if risk_per_mille > policy.max_risk_per_mille
            || policy
                .max_arrival_at
                .is_some_and(|limit| traversal.arrival_at > limit)
        {
            return None;
        }
        Some(Advance {
            departure_at: traversal.departure_at,
            arrival_at: traversal.arrival_at,
            risk_per_mille,
            resource_cost,
            transfers,
        })
    }

    fn label_after(
        &self,
        label: &Label,
        connection: usize,
        start_bp: u32,
        advance: &Advance,
    ) -> Label {
        Label {
            arrival_at: advance.arrival_at,
            risk_per_mille: advance.risk_per_mille,
            resource_cost: advance.resource_cost,
            transfers: advance.transfers,
            path: Some(Rc::new(Step {
                connection,
                connection_rank: self.topology.connection_ranks[connection],
                departure_at: advance.departure_at,
                arrival_at: advance.arrival_at,
                start_bp,
                depth: advance.transfers,
                parent: label.path.clone(),
            })),
        }
    }

    /// The label `advance` gives `target` when it is better than the
    /// target's present label by [`Label::cmp_key`], the comparison the
    /// unbounded search makes; the step is allocated only for a better label
    /// or to break a tie on every scalar.
    fn improved_label(
        &self,
        labels: &[Option<Label>],
        target: usize,
        label: &Label,
        connection: usize,
        advance: &Advance,
    ) -> Option<Label> {
        let Some(existing) = labels[target].as_ref() else {
            return Some(self.label_after(label, connection, 0, advance));
        };
        match advance.scalar_key().cmp(&existing.scalar_key()) {
            Ordering::Less => Some(self.label_after(label, connection, 0, advance)),
            Ordering::Greater => None,
            Ordering::Equal => {
                let candidate = self.label_after(label, connection, 0, advance);
                (compare_paths(&candidate.path, &existing.path) == Ordering::Less)
                    .then_some(candidate)
            }
        }
    }

    fn solve_dijkstra(
        &self,
        request: &RoutingRequest,
        origin: usize,
        start: Label,
        destination: usize,
    ) -> Result<Label, RoutingError> {
        let mut labels = vec![None::<Label>; self.topology.node_order.len()];
        labels[origin] = Some(start.clone());
        let mut queue = BinaryHeap::from([QueueEntry {
            node: origin,
            label: start,
        }]);
        let mut expanded = 0;
        while let Some(entry) = queue.pop() {
            expanded += 1;
            if expanded > request.policy.max_expanded_nodes {
                return Err(RoutingError::ExpansionBudgetExceeded);
            }
            let Some(current) = labels[entry.node].clone() else {
                continue;
            };
            if !current.is(&entry.label) {
                // The label may have been improved since this queue entry was added.
                continue;
            }
            if entry.node == destination {
                return Ok(current);
            }
            for &connection in self.topology.outgoing(entry.node) {
                let Some(candidate) = self.extend(&current, connection, &request.policy) else {
                    continue;
                };
                let target = self.topology.targets[connection];
                let replace = labels[target]
                    .as_ref()
                    .is_none_or(|existing| candidate.cmp_key(existing) == Ordering::Less);
                if replace {
                    queue.push(QueueEntry {
                        node: target,
                        label: candidate.clone(),
                    });
                    labels[target] = Some(candidate);
                }
            }
        }
        Err(RoutingError::NoKnownRoute)
    }

    /// [`Self::solve_dijkstra`] ordered by arrival plus the node's lower
    /// bound (A*). Labels are compared per node exactly as the unbounded
    /// search compares them, and a node's bound is the same for all its
    /// labels, so the order only changes which node is settled next.
    ///
    /// With a consistent bound the key never falls along a connection, so a
    /// node is settled once with its final label, which is the unbounded
    /// search's label for that node (both are the one fixed point of "each
    /// node's label is the best extension of a better label"), and the
    /// destination's label is the unbounded plan's. Every relaxed connection
    /// is checked: a key below the expanded entry's is a violation, and
    /// `Ok(None)` hands the request back to the unbounded search.
    ///
    /// The budget counts settled nodes, which with a consistent bound are a
    /// subset of the nodes the unbounded search settles before its
    /// destination: a node settled here has arrival plus bound at most the
    /// destination's arrival, so arrival at most that, with equal keys only
    /// where the bound is zero.
    ///
    /// Labels live in an arena ([`ArenaLabel`]) and the queue holds plain
    /// scalars ([`GoalEntry`]), so a relaxation allocates nothing; the
    /// winning route is turned into [`Step`]s once, at the destination.
    fn solve_goal_directed(
        &self,
        request: &RoutingRequest,
        origin: usize,
        start: &Label,
        destination: usize,
        lower_bound: &mut dyn FnMut(&RoutingNodeRef) -> SimDuration,
    ) -> Result<Option<Label>, RoutingError> {
        let mut lease = WorkspaceLease::take(self.workspaces, self.topology.node_order.len());
        self.goal_directed_in(
            &mut lease.workspace,
            request,
            origin,
            start,
            destination,
            lower_bound,
        )
    }

    /// [`Self::solve_goal_directed`] in a clean workspace.
    fn goal_directed_in(
        &self,
        workspace: &mut GoalWorkspace,
        request: &RoutingRequest,
        origin: usize,
        start: &Label,
        destination: usize,
        lower_bound: &mut dyn FnMut(&RoutingNodeRef) -> SimDuration,
    ) -> Result<Option<Label>, RoutingError> {
        let policy = &request.policy;
        let GoalWorkspace {
            minutes,
            present,
            arena,
            queue,
        } = workspace;
        let mut bounds = LowerBounds {
            network: self.network,
            topology: self.topology,
            destination,
            minutes,
            lower_bound,
        };
        arena.push(ArenaLabel {
            arrival_at: start.arrival_at,
            departure_at: start.arrival_at,
            risk_per_mille: start.risk_per_mille,
            resource_cost: start.resource_cost,
            transfers: start.transfers,
            connection: NO_LABEL,
            parent: NO_LABEL,
        });
        present[origin] = 0;
        let mut queue = GoalQueue::new(
            queue,
            GoalEntry {
                key: goal_key(start.arrival_at, bounds.at(origin)),
                risk_per_mille: start.risk_per_mille,
                resource_cost: start.resource_cost,
                transfers: start.transfers,
                node: origin,
                label: 0,
            },
        );
        let mut settled = 0;
        while let Some(entry) = queue.pop() {
            if present[entry.node] != entry.label {
                // The label has been improved since this queue entry was added.
                continue;
            }
            settled += 1;
            if settled > policy.max_expanded_nodes {
                return Err(RoutingError::ExpansionBudgetExceeded);
            }
            if entry.node == destination {
                return Ok(Some(self.arena_route(arena, &start.path, entry.label)));
            }
            let current = arena[entry.label].scalars();
            for edge in self.topology.adjacent(entry.node) {
                let Some(advance) = self.advance_adjacent(&current, edge, policy) else {
                    continue;
                };
                let (connection, target) = (edge.connection, edge.target);
                let key = goal_key(advance.arrival_at, bounds.at(target));
                if key < entry.key {
                    return Ok(None);
                }
                let existing = present[target];
                let candidate = arena.len();
                let better = existing == NO_LABEL
                    || match advance.scalar_key().cmp(&arena[existing].scalar_key()) {
                        Ordering::Less => true,
                        Ordering::Greater => false,
                        Ordering::Equal => {
                            // A tie on every scalar: the legs decide, as in
                            // `improved_label`.
                            arena.push(Self::arena_label(entry.label, connection, &advance));
                            let better =
                                self.compare_arena_paths(arena, &start.path, candidate, existing)
                                    == Ordering::Less;
                            arena.truncate(candidate);
                            better
                        }
                    };
                if better {
                    arena.push(Self::arena_label(entry.label, connection, &advance));
                    present[target] = candidate;
                    queue.push(GoalEntry {
                        key,
                        risk_per_mille: advance.risk_per_mille,
                        resource_cost: advance.resource_cost,
                        transfers: advance.transfers,
                        node: target,
                        label: candidate,
                    });
                }
            }
        }
        Err(RoutingError::NoKnownRoute)
    }

    fn arena_label(parent: usize, connection: usize, advance: &Advance) -> ArenaLabel {
        ArenaLabel {
            arrival_at: advance.arrival_at,
            departure_at: advance.departure_at,
            risk_per_mille: advance.risk_per_mille,
            resource_cost: advance.resource_cost,
            transfers: advance.transfers,
            connection,
            parent,
        }
    }

    /// The [`Step::key`] of an arena label's last leg (not the start label).
    fn arena_key(&self, label: &ArenaLabel) -> (usize, SimTime, SimTime) {
        (
            self.topology.connection_ranks[label.connection],
            label.departure_at,
            label.arrival_at,
        )
    }

    /// [`compare_paths`] over two arena routes that share the start label
    /// (entry 0, whose route is `start_path`): an arena entry is one step,
    /// and two routes meet exactly where they reach the same entry.
    fn compare_arena_paths(
        &self,
        arena: &[ArenaLabel],
        start_path: &Path,
        left: usize,
        right: usize,
    ) -> Ordering {
        if arena[left].transfers != arena[right].transfers {
            return self
                .arena_keys(arena, start_path, left)
                .cmp(&self.arena_keys(arena, start_path, right));
        }
        // Equal depths reach the start label together, so the walk stops by
        // the time both are there.
        let (mut left, mut right) = (left, right);
        let mut decided = Ordering::Equal;
        while left != right {
            let ordering = self
                .arena_key(&arena[left])
                .cmp(&self.arena_key(&arena[right]));
            if ordering != Ordering::Equal {
                decided = ordering;
            }
            left = arena[left].parent;
            right = arena[right].parent;
        }
        decided
    }

    /// [`collect_keys`] of an arena route.
    fn arena_keys(
        &self,
        arena: &[ArenaLabel],
        start_path: &Path,
        mut label: usize,
    ) -> Vec<(usize, SimTime, SimTime)> {
        let mut tail = Vec::new();
        while label != 0 {
            tail.push(self.arena_key(&arena[label]));
            label = arena[label].parent;
        }
        let mut keys = collect_keys(start_path);
        keys.extend(tail.into_iter().rev());
        keys
    }

    /// The [`Label`] of an arena route, its steps allocated as the
    /// unbounded search allocates them (`start_path` first).
    fn arena_route(&self, arena: &[ArenaLabel], start_path: &Path, label: usize) -> Label {
        let mut chain = Vec::with_capacity(arena[label].transfers);
        let mut at = label;
        while at != 0 {
            chain.push(at);
            at = arena[at].parent;
        }
        let mut path = start_path.clone();
        for &index in chain.iter().rev() {
            let entry = &arena[index];
            path = Some(Rc::new(Step {
                connection: entry.connection,
                connection_rank: self.topology.connection_ranks[entry.connection],
                departure_at: entry.departure_at,
                arrival_at: entry.arrival_at,
                start_bp: 0,
                depth: entry.transfers,
                parent: path,
            }));
        }
        let entry = &arena[label];
        Label {
            arrival_at: entry.arrival_at,
            risk_per_mille: entry.risk_per_mille,
            resource_cost: entry.resource_cost,
            transfers: entry.transfers,
            path,
        }
    }

    /// The `FifoDijkstraV1` search from `origin` run to exhaustion, with
    /// every candidate arriving after `departure_at + horizon` dropped. A
    /// dropped candidate never decides a node inside the horizon: arrivals
    /// never fall along a route, so every route to such a node keeps every
    /// prefix inside the horizon, and a dropped label only ever stood at a
    /// node outside it. So each listed node holds the label the unbounded
    /// search gives it, whichever destination that search was asked for.
    fn reach(
        &self,
        origin: &RoutingNodeRef,
        departure_at: SimTime,
        horizon: SimDuration,
        policy: &RoutingPolicy,
        valid_until: Option<SimTime>,
    ) -> Result<Vec<(RoutingNodeRef, SimTime)>, RoutingError> {
        let origin = self
            .topology
            .rank(self.network, origin)
            .ok_or(RoutingError::UnknownOrigin)?;
        if valid_until.is_some_and(|until| departure_at > until) {
            return Err(RoutingError::SearchHorizonExceeded);
        }
        if horizon.is_negative() {
            return Ok(Vec::new());
        }
        let limit = departure_at.checked_add(horizon);
        let start = Label::start(departure_at);
        let mut labels = vec![None::<Label>; self.topology.node_order.len()];
        labels[origin] = Some(start.clone());
        let mut queue = BinaryHeap::from([QueueEntry {
            node: origin,
            label: start,
        }]);
        let mut settled = 0;
        while let Some(entry) = queue.pop() {
            let Some(current) = labels[entry.node].clone() else {
                continue;
            };
            if !current.is(&entry.label) {
                continue;
            }
            settled += 1;
            if settled > policy.max_expanded_nodes {
                return Err(RoutingError::ExpansionBudgetExceeded);
            }
            for &connection in self.topology.outgoing(entry.node) {
                let Some(advance) = self.advance(&current, connection, policy, 0) else {
                    continue;
                };
                if limit.is_some_and(|limit| advance.arrival_at > limit) {
                    continue;
                }
                let target = self.topology.targets[connection];
                if let Some(candidate) =
                    self.improved_label(&labels, target, &current, connection, &advance)
                {
                    queue.push(QueueEntry {
                        node: target,
                        label: candidate.clone(),
                    });
                    labels[target] = Some(candidate);
                }
            }
        }
        Ok(labels
            .into_iter()
            .enumerate()
            .filter_map(|(rank, label)| {
                label.map(|label| {
                    let endpoint = &self.network.endpoints[self.topology.node_order[rank]];
                    (endpoint.id.clone(), label.arrival_at)
                })
            })
            .collect())
    }

    /// Expands every label in first-in, first-out order within the budget and
    /// keeps the best label reaching the destination. No duplicate check is
    /// needed: a candidate is its parent's route plus one leg, each label is
    /// expanded once, and connection ids are unique (`Topology::compile`
    /// refuses a duplicate when the route is planned), so two candidates never
    /// hold the same sequence of legs.
    fn solve_label_correcting(
        &self,
        request: &RoutingRequest,
        origin: usize,
        start: Label,
        destination: usize,
    ) -> Result<Label, RoutingError> {
        let mut queue = VecDeque::from([(origin, start)]);
        let mut best: Option<Label> = None;
        let mut expanded = 0;
        while let Some((node, current)) = queue.pop_front() {
            expanded += 1;
            if expanded > request.policy.max_expanded_nodes {
                return Err(RoutingError::ExpansionBudgetExceeded);
            }
            for &connection in self.topology.outgoing(node) {
                let Some(candidate) = self.extend(&current, connection, &request.policy) else {
                    continue;
                };
                let target = self.topology.targets[connection];
                if target == destination
                    && best
                        .as_ref()
                        .is_none_or(|best| candidate.cmp_key(best) == Ordering::Less)
                {
                    best = Some(candidate.clone());
                }
                queue.push_back((target, candidate));
            }
        }
        best.ok_or(RoutingError::NoKnownRoute)
    }

    fn legs(&self, path: &Path) -> Vec<RouteLeg> {
        let mut legs = Vec::with_capacity(depth(path));
        let mut step = path.as_deref();
        while let Some(current) = step {
            let connection = &self.network.connections[current.connection];
            legs.push(RouteLeg {
                connection: connection.id.clone(),
                from: connection.from.clone(),
                to: connection.to.clone(),
                mode: connection.mode,
                planned_departure_at: current.departure_at,
                planned_arrival_at: current.arrival_at,
                start_bp: current.start_bp,
            });
            step = current.parent.as_deref();
        }
        legs.reverse();
        legs
    }
}

fn finish_plan(
    request: &RoutingRequest,
    planning_snapshot_digest: String,
    edge_conditions_digest: Option<String>,
    label: &Label,
    search: &Search<'_>,
) -> RoutePlan {
    let mut plan = RoutePlan {
        algorithm_version: ROUTING_ALGORITHM_VERSION.to_owned(),
        policy_version: request.policy.version.clone(),
        planning_snapshot_digest,
        edge_conditions_digest,
        origin: request.origin.clone(),
        destination: request.destination.clone(),
        departure_at: request.departure_at,
        estimated_arrival_at: label.arrival_at,
        cost: RouteCost {
            estimated_arrival_at: label.arrival_at,
            risk_per_mille: label.risk_per_mille,
            resource_cost: label.resource_cost,
            transfers: label.transfers,
        },
        legs: search.legs(&label.path),
        digest: String::new(),
    };
    plan.digest = canonical_digest(&plan_without_digest(&plan));
    plan
}

type PlanDigestInput<'a> = (
    &'a str,
    &'a str,
    &'a str,
    Option<&'a str>,
    &'a RoutingNodeRef,
    &'a RoutingNodeRef,
    SimTime,
    SimTime,
    &'a RouteCost,
    &'a Vec<RouteLeg>,
);

fn plan_without_digest(plan: &RoutePlan) -> PlanDigestInput<'_> {
    (
        &plan.algorithm_version,
        &plan.policy_version,
        &plan.planning_snapshot_digest,
        plan.edge_conditions_digest.as_deref(),
        &plan.origin,
        &plan.destination,
        plan.departure_at,
        plan.estimated_arrival_at,
        &plan.cost,
        &plan.legs,
    )
}

fn canonical_digest<T: Serialize>(value: &T) -> String {
    let bytes = serde_json::to_vec(value).expect("routing types must be serializable");
    blake3::hash(&bytes).to_hex().to_string()
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct RoutingCache {
    entries: BTreeMap<String, RoutePlan>,
}

impl RoutingCache {
    /// The cache key of a request against a snapshot. Hashes the network;
    /// prefer [`Self::index_key`] when the snapshot is compiled.
    #[must_use]
    pub fn key(snapshot: &PlanningSnapshot, request: &RoutingRequest) -> String {
        cache_key(&snapshot.digest(), None, request)
    }

    /// The cache key of a request against a compiled index and an optional
    /// condition set, without hashing the network. Equal to [`Self::key`] for
    /// the same snapshot when no condition set, or an empty one, is given.
    #[must_use]
    pub fn index_key(
        index: &RoutingIndex,
        conditions: Option<&EdgeConditionSet>,
        request: &RoutingRequest,
    ) -> String {
        cache_key(
            index.digest(),
            conditions
                .filter(|conditions| !conditions.is_empty())
                .map(EdgeConditionSet::digest),
            request,
        )
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&RoutePlan> {
        self.entries.get(key)
    }

    pub fn insert(&mut self, key: String, plan: RoutePlan) {
        self.entries.insert(key, plan);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

fn cache_key(
    planning_snapshot_digest: &str,
    edge_conditions_digest: Option<&str>,
    request: &RoutingRequest,
) -> String {
    // A start at 0 is no start, and keys as a request without one.
    if request.start.is_some() && request.effective_start().is_none() {
        let request = RoutingRequest {
            start: None,
            ..request.clone()
        };
        return canonical_digest(&(planning_snapshot_digest, edge_conditions_digest, &request));
    }
    canonical_digest(&(planning_snapshot_digest, edge_conditions_digest, request))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(id: &str) -> RoutingEndpoint {
        RoutingEndpoint {
            id: RoutingNodeRef::new(id),
            kind: RoutingEndpointKind::Settlement,
        }
    }

    fn connection(id: &str, from: &str, to: &str, minutes: i64) -> RoutingConnection {
        RoutingConnection {
            id: RoutingConnectionRef::new(id),
            from: RoutingNodeRef::new(from),
            to: RoutingNodeRef::new(to),
            mode: TransferMode::Horse,
            traversal: TraversalModel::Fixed {
                duration: SimDuration::minutes(minutes),
            },
            available_from: None,
            available_until: None,
            risk_per_mille: 0,
            resource_cost: 0,
        }
    }

    fn snapshot(connections: Vec<RoutingConnection>) -> PlanningSnapshot {
        snapshot_with_endpoints(connections, ["a", "b", "c"])
    }

    fn snapshot_with_endpoints<const N: usize>(
        connections: Vec<RoutingConnection>,
        endpoint_ids: [&str; N],
    ) -> PlanningSnapshot {
        let network = RoutingNetwork::new(
            "roads.v1",
            endpoint_ids.into_iter().map(endpoint).collect(),
            connections,
        )
        .unwrap();
        PlanningSnapshot {
            observer: "courier".to_owned(),
            observed_at: SimTime::EPOCH,
            valid_until: None,
            knowledge_cut: "knowledge:1".to_owned(),
            topology_version: "roads.v1".to_owned(),
            timetable_version: None,
            network,
        }
    }

    #[test]
    fn chooses_deterministic_earliest_arrival_across_multiple_legs() {
        let snapshot = snapshot(vec![
            connection("a-c", "a", "c", 90),
            connection("a-b", "a", "b", 30),
            connection("b-c", "b", "c", 30),
        ]);
        let plan = plan_route(
            &snapshot,
            &RoutingRequest {
                origin: RoutingNodeRef::new("a"),
                destination: RoutingNodeRef::new("c"),
                departure_at: SimTime::EPOCH,
                policy: RoutingPolicy::default(),
                start: None,
            },
        )
        .unwrap();
        assert_eq!(plan.estimated_arrival_at, SimTime::from_minutes(60));
        assert_eq!(
            plan.legs
                .iter()
                .map(|leg| leg.connection.clone())
                .collect::<Vec<_>>(),
            vec![
                RoutingConnectionRef::new("a-b"),
                RoutingConnectionRef::new("b-c")
            ]
        );
    }

    #[test]
    fn scheduled_connections_wait_for_the_next_departure() {
        let mut rail = connection("rail", "a", "c", 1);
        rail.mode = TransferMode::Rail;
        rail.traversal = TraversalModel::Departures {
            slots: vec![DepartureSlot {
                departure_at: SimTime::from_minutes(60),
                duration: SimDuration::minutes(20),
            }],
        };
        let snapshot = snapshot(vec![rail]);
        let plan = plan_route(
            &snapshot,
            &RoutingRequest {
                origin: RoutingNodeRef::new("a"),
                destination: RoutingNodeRef::new("c"),
                departure_at: SimTime::from_minutes(10),
                policy: RoutingPolicy::default(),
                start: None,
            },
        )
        .unwrap();
        assert_eq!(plan.estimated_arrival_at, SimTime::from_minutes(80));
    }

    #[test]
    fn label_correcting_handles_piecewise_duration_changes() {
        let mut edge = connection("edge", "a", "c", 10);
        edge.traversal = TraversalModel::Piecewise {
            samples: vec![
                DurationSample {
                    from: SimTime::EPOCH,
                    duration: SimDuration::minutes(100),
                },
                DurationSample {
                    from: SimTime::from_minutes(10),
                    duration: SimDuration::minutes(5),
                },
            ],
        };
        let snapshot = snapshot(vec![edge]);
        let policy = RoutingPolicy {
            algorithm: RoutingAlgorithm::BoundedLabelCorrectingV1,
            ..RoutingPolicy::default()
        };
        let plan = plan_route(
            &snapshot,
            &RoutingRequest {
                origin: RoutingNodeRef::new("a"),
                destination: RoutingNodeRef::new("c"),
                departure_at: SimTime::from_minutes(10),
                policy,
                start: None,
            },
        )
        .unwrap();
        assert_eq!(plan.estimated_arrival_at, SimTime::from_minutes(15));
    }

    #[test]
    fn label_correcting_keeps_a_later_label_for_a_faster_non_fifo_departure() {
        let mut final_leg = connection("b-d", "b", "d", 100);
        final_leg.traversal = TraversalModel::Piecewise {
            samples: vec![
                DurationSample {
                    from: SimTime::EPOCH,
                    duration: SimDuration::minutes(100),
                },
                DurationSample {
                    from: SimTime::from_minutes(10),
                    duration: SimDuration::minutes(1),
                },
            ],
        };
        let snapshot = snapshot_with_endpoints(
            vec![
                connection("a-b", "a", "b", 5),
                connection("a-c", "a", "c", 10),
                connection("c-b", "c", "b", 0),
                final_leg,
            ],
            ["a", "b", "c", "d"],
        );
        let policy = RoutingPolicy {
            algorithm: RoutingAlgorithm::BoundedLabelCorrectingV1,
            ..RoutingPolicy::default()
        };
        let plan = plan_route(
            &snapshot,
            &RoutingRequest {
                origin: RoutingNodeRef::new("a"),
                destination: RoutingNodeRef::new("d"),
                departure_at: SimTime::EPOCH,
                policy,
                start: None,
            },
        )
        .unwrap();
        assert_eq!(plan.estimated_arrival_at, SimTime::from_minutes(11));
        assert_eq!(plan.legs[1].connection, RoutingConnectionRef::new("c-b"));
    }

    #[test]
    fn cache_key_changes_with_snapshot_or_policy() {
        let snapshot = snapshot(vec![connection("a-c", "a", "c", 10)]);
        let request = RoutingRequest {
            origin: RoutingNodeRef::new("a"),
            destination: RoutingNodeRef::new("c"),
            departure_at: SimTime::EPOCH,
            policy: RoutingPolicy::default(),
            start: None,
        };
        let first = RoutingCache::key(&snapshot, &request);
        let mut changed = request.clone();
        changed.policy.version = "policy.v2".to_owned();
        assert_ne!(first, RoutingCache::key(&snapshot, &changed));
    }
}
