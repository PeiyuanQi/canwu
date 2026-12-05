//! Holder-relative movement reports.
//!
//! A report is a projection of one execution as it stood at the observer's
//! cut: the current time for the operator and owner, and the current time
//! minus the grant delay for a delayed remote observer. Only the operator and
//! owner see the execution detail (state, revision reasons, handoffs,
//! bookings and their revocations, failure reasons, the hold on the current
//! leg, and the schedule shift of re-timed legs); a remote observer sees
//! coarse progress and learns of a hold only from the leg's departure or
//! arrival time.
//!
//! A movement whose first leg starts at a point on its connection (downstream
//! gap G-133) is reported there: its `origin`, the leg's `from`, and its
//! `last_known_endpoint` until it first reaches a node all read
//! [`RoutePlace::OnConnection`], never the connection's far node.

use crate::PLUGIN_NAMESPACE;
use crate::model::{
    MovementError, MovementErrorCode, MovementLegHoldV1, MovementObserverGrant,
    MovementObserverRole, MovementOrderRecordV1, MovementState, route_leg,
};
use canwu_api::{
    CapacityBooking, Handoff, ItineraryRevisionId, ItineraryRevisionReason, KnowledgeHolderRef,
    KnowledgeRecordKind, KnowledgeSchemaId, LegExecutionId, LegExecutionStatus, MovementOrderId,
    MovementSubject, RoutePlace, RoutingNodeRef, SimDuration, SimTime, TransportExecution,
    TransportExecutionId, TransportExecutionState, canonical_hash,
};
use serde::{Deserialize, Serialize};

pub const MOVEMENT_REPORT_KNOWLEDGE: &str = "movement_report";
const REPORT_DIGEST_DOMAIN: &str = "canwu.movement.report.v1";

#[must_use]
pub fn movement_report_knowledge_schema_id() -> KnowledgeSchemaId {
    KnowledgeSchemaId::new(
        KnowledgeRecordKind::new(PLUGIN_NAMESPACE, MOVEMENT_REPORT_KNOWLEDGE),
        1,
    )
}

/// Coarse progress of a movement as an observer knows it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MovementPhaseV1 {
    /// Not travelling: before departure or between legs.
    Waiting,
    InTransit,
    /// The current leg failed and a new itinerary is awaited.
    Interrupted,
    ArrivalPending,
    Settled,
    Failed,
    Cancelled,
}

/// One leg as it stood at the observer's cut.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MovementLegObservationV1 {
    pub leg: LegExecutionId,
    pub revision: ItineraryRevisionId,
    pub leg_index: usize,
    /// Where the leg starts: its `from` node, or the point on its connection
    /// for a leg that starts mid-connection. A node encodes as its bare id.
    pub from: RoutePlace,
    pub to: RoutingNodeRef,
    pub status: LegExecutionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub departed_at: Option<SimTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrived_at: Option<SimTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_at: Option<SimTime>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MovementRevisionObservationV1 {
    pub revision: ItineraryRevisionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor: Option<ItineraryRevisionId>,
    pub reason: ItineraryRevisionReason,
    pub installed_at: SimTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_at: Option<SimTime>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MovementLegFailureV1 {
    pub leg: LegExecutionId,
    pub reason: String,
}

/// Execution detail visible only to the operator and owner.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MovementReportDetailV1 {
    pub state: TransportExecutionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_revision: Option<ItineraryRevisionId>,
    pub revisions: Vec<MovementRevisionObservationV1>,
    pub failures: Vec<MovementLegFailureV1>,
    pub handoffs: Vec<Handoff>,
    /// The bookings the execution keeps: requested and confirmed ones, those
    /// the leg under way consumed, and those lost for a leg that has not
    /// departed, until replaced. A closed booking leaves the list in the
    /// boundary that closes it, so a report shows it only if one was
    /// published while it was kept.
    pub bookings: Vec<CapacityBooking>,
    /// The latest hold on the current leg, until the held due settles or
    /// the leg departs, arrives, or fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<MovementLegHoldV1>,
    /// How far the legs that have not departed run behind their planned
    /// times by the holds that re-timed them
    /// ([`MovementOrderRecordV1::schedule_shift`]); omitted when zero.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub schedule_shift: SimDuration,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(duration: &SimDuration) -> bool {
    *duration == SimDuration::ZERO
}

/// Payload of one `canwu.movement.movement_report` knowledge record.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MovementReportV1 {
    pub execution: TransportExecutionId,
    pub order: MovementOrderId,
    pub holder: KnowledgeHolderRef,
    pub role: MovementObserverRole,
    pub observed_as_of: SimTime,
    pub subjects: Vec<MovementSubject>,
    /// Where the movement started: the order's origin node, or, when its
    /// first leg starts mid-connection, that point on the connection
    /// (`bp` in the connection's own frame) for the movement's whole life.
    /// A node encodes as its bare id.
    pub origin: RoutePlace,
    pub destination: RoutingNodeRef,
    pub phase: MovementPhaseV1,
    /// The last place the movement is known to have stood at the observer's
    /// cut: the node its latest visible arrival reached, or else its origin.
    /// Once any visible itinerary revision has started mid-connection, the
    /// place where the latest visible revision starts (that point, or the
    /// node a later reroute leaves from) replaces it when that revision was
    /// installed after the latest visible arrival. A node encodes as its
    /// bare id.
    pub last_known_endpoint: RoutePlace,
    pub legs: Vec<MovementLegObservationV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<MovementReportDetailV1>,
    /// Digest over every other field.
    pub digest: String,
}

/// The report `holder` may see about `order` at `at`, or `None` when the
/// holder has no grant or its cut precedes the order.
pub fn movement_report(
    state: &MovementState,
    order: MovementOrderId,
    holder: &KnowledgeHolderRef,
    at: SimTime,
) -> Result<Option<MovementReportV1>, MovementError> {
    let Some(record) = state.orders.get(&order) else {
        return Ok(None);
    };
    let Some(grant) = record
        .observers
        .iter()
        .find(|grant| grant.holder == *holder)
    else {
        return Ok(None);
    };
    project(state, record, grant, at)
}

pub(crate) fn project(
    state: &MovementState,
    record: &MovementOrderRecordV1,
    grant: &MovementObserverGrant,
    at: SimTime,
) -> Result<Option<MovementReportV1>, MovementError> {
    let Some(cut) = observer_cut(at, grant) else {
        return Ok(None);
    };
    if cut < record.admitted_at {
        return Ok(None);
    }
    let execution = state
        .executions
        .get(&record.execution)
        .ok_or_else(|| MovementError::state("order names a missing execution"))?;
    let closed = record.closed_at.filter(|closed| *closed <= cut);
    let mut legs = Vec::new();
    let mut visible_revision = None;
    // Where the latest visible revision starts, with the time it took
    // effect, and whether any visible revision started mid-connection.
    let mut latest_start: Option<(SimTime, RoutePlace)> = None;
    let mut on_connection_seen = false;
    for revision in &execution.revisions {
        let installed = installed_at(record, execution, revision.id)?;
        if installed > cut {
            continue;
        }
        visible_revision = Some(revision.id);
        if let Some(first) = revision.plan.legs.first() {
            on_connection_seen |= first.start_bp != 0;
            latest_start = Some((installed, first.start_place()));
        }
        for leg in execution
            .legs
            .iter()
            .filter(|leg| leg.itinerary_revision == revision.id)
        {
            let planned = route_leg(execution, revision.id, leg.leg_index)?;
            let seen = |time: Option<SimTime>| time.filter(|time| *time <= cut);
            let (departed_at, arrived_at, failed_at) = (
                seen(leg.actual_departure_at),
                seen(leg.actual_arrival_at),
                seen(leg.failed_at),
            );
            let status = if arrived_at.is_some() {
                LegExecutionStatus::Arrived
            } else if failed_at.is_some() {
                LegExecutionStatus::Failed
            } else if departed_at.is_some() {
                LegExecutionStatus::Departed
            } else if closed.is_some() && leg.status == LegExecutionStatus::Cancelled {
                LegExecutionStatus::Cancelled
            } else {
                LegExecutionStatus::Planned
            };
            legs.push(MovementLegObservationV1 {
                leg: leg.id,
                revision: revision.id,
                leg_index: leg.leg_index,
                from: planned.start_place(),
                to: planned.to.clone(),
                status,
                departed_at,
                arrived_at,
                failed_at,
            });
        }
    }
    let phase = if closed.is_some() {
        match execution.state {
            TransportExecutionState::Settled => MovementPhaseV1::Settled,
            TransportExecutionState::Cancelled => MovementPhaseV1::Cancelled,
            _ => MovementPhaseV1::Failed,
        }
    } else {
        let current = legs
            .iter()
            .filter(|leg| Some(leg.revision) == visible_revision)
            .collect::<Vec<_>>();
        if current
            .iter()
            .any(|leg| leg.status == LegExecutionStatus::Departed)
        {
            MovementPhaseV1::InTransit
        } else if current
            .iter()
            .any(|leg| leg.status == LegExecutionStatus::Failed)
        {
            MovementPhaseV1::Interrupted
        } else if !current.is_empty()
            && current
                .iter()
                .all(|leg| leg.status == LegExecutionStatus::Arrived)
        {
            MovementPhaseV1::ArrivalPending
        } else {
            MovementPhaseV1::Waiting
        }
    };
    let origin = record
        .order
        .plan
        .legs
        .first()
        .filter(|leg| leg.start_bp != 0)
        .map_or_else(
            || RoutePlace::Node(record.order.origin.clone()),
            canwu_api::RouteLeg::start_place,
        );
    let arrived = legs
        .iter()
        .filter_map(|leg| leg.arrived_at.map(|time| (time, leg.leg, &leg.to)))
        .max();
    // Once the movement has stood on a connection, where its latest visible
    // revision starts is a place it stood at: the point, or the node a later
    // reroute left from. A movement that never stood on a connection keeps
    // the node-only reading, and its bytes. An arrival at the instant a
    // revision took effect is the later fact: a revision is installed only
    // where the movement stands.
    let started = latest_start.filter(|_| on_connection_seen);
    let last_known_endpoint = match (arrived, started) {
        (Some((arrived_at, _, to)), Some((installed, _))) if arrived_at >= installed => {
            RoutePlace::Node(to.clone())
        }
        (_, Some((_, point))) => point,
        (Some((_, _, to)), None) => RoutePlace::Node(to.clone()),
        (None, None) => origin.clone(),
    };
    let detail = match grant.role {
        MovementObserverRole::DelayedRemote => None,
        MovementObserverRole::Operator | MovementObserverRole::Owner => {
            Some(detail(record, execution)?)
        }
    };
    let mut report = MovementReportV1 {
        execution: record.execution,
        order: record.order.id,
        holder: grant.holder.clone(),
        role: grant.role,
        // The latest fact the report reflects, never the publication time,
        // so an unchanged report is not republished and a delayed observer
        // learns nothing from when it was published.
        observed_as_of: event_times(
            state,
            record,
            grant.role != MovementObserverRole::DelayedRemote,
        )?
        .into_iter()
        .filter(|time| *time <= cut)
        .max()
        .unwrap_or(record.admitted_at),
        subjects: record.order.subjects.clone(),
        origin,
        destination: record.order.destination.clone(),
        phase,
        last_known_endpoint,
        legs,
        detail,
        digest: String::new(),
    };
    report.digest = canonical_hash(REPORT_DIGEST_DOMAIN, &report)
        .map_err(|error| MovementError::state(error.message))?;
    Ok(Some(report))
}

fn detail(
    record: &MovementOrderRecordV1,
    execution: &TransportExecution,
) -> Result<MovementReportDetailV1, MovementError> {
    let mut revisions = Vec::new();
    for revision in &execution.revisions {
        revisions.push(MovementRevisionObservationV1 {
            revision: revision.id,
            predecessor: revision.predecessor,
            reason: revision.reason.clone(),
            installed_at: installed_at(record, execution, revision.id)?,
            superseded_at: revision.superseded_at,
        });
    }
    Ok(MovementReportDetailV1 {
        state: execution.state,
        active_revision: execution.active_itinerary_revision,
        revisions,
        failures: execution
            .legs
            .iter()
            .filter_map(|leg| {
                leg.failure_reason
                    .as_ref()
                    .map(|reason| MovementLegFailureV1 {
                        leg: leg.id,
                        reason: reason.clone(),
                    })
            })
            .collect(),
        handoffs: execution.handoffs.clone(),
        bookings: execution.bookings.clone(),
        hold: record.hold.clone(),
        schedule_shift: record.schedule_shift,
    })
}

/// When a revision took effect: order admission for the initial revision and
/// the supersession time of its predecessor for a reroute.
fn installed_at(
    record: &MovementOrderRecordV1,
    execution: &TransportExecution,
    revision: ItineraryRevisionId,
) -> Result<SimTime, MovementError> {
    let item = execution
        .revisions
        .iter()
        .find(|item| item.id == revision)
        .ok_or_else(|| MovementError::state("revision disappeared"))?;
    let Some(predecessor) = item.predecessor else {
        return Ok(record.admitted_at);
    };
    execution
        .revisions
        .iter()
        .find(|item| item.id == predecessor)
        .and_then(|item| item.superseded_at)
        .ok_or_else(|| {
            MovementError::new(
                MovementErrorCode::InvalidState,
                "a rerouted revision's predecessor has no supersession time",
            )
        })
}

pub(crate) fn observer_cut(at: SimTime, grant: &MovementObserverGrant) -> Option<SimTime> {
    at.as_minutes()
        .checked_sub(grant.delay.as_minutes())
        .map(SimTime::from_minutes)
}

/// Every time at which a fact in the reports about `record` changed;
/// handoff, allocation, revocation, and hold times count only for detailed
/// reports.
pub(crate) fn event_times(
    state: &MovementState,
    record: &MovementOrderRecordV1,
    detailed: bool,
) -> Result<Vec<SimTime>, MovementError> {
    let execution = state
        .executions
        .get(&record.execution)
        .ok_or_else(|| MovementError::state("order names a missing execution"))?;
    let mut times = vec![record.admitted_at];
    times.extend(record.closed_at);
    for revision in &execution.revisions {
        times.push(installed_at(record, execution, revision.id)?);
    }
    for leg in &execution.legs {
        times.extend(leg.actual_departure_at);
        times.extend(leg.actual_arrival_at);
        times.extend(leg.failed_at);
    }
    if detailed {
        times.extend(record.hold.as_ref().map(|hold| hold.held_at));
        times.extend(execution.handoffs.iter().map(|handoff| handoff.at));
        times.extend(
            execution
                .bookings
                .iter()
                .filter_map(|booking| booking.revocation.as_ref().map(|revocation| revocation.at)),
        );
        times.extend(
            state
                .bookings
                .values()
                .filter(|binding| binding.execution == record.execution)
                .filter_map(|binding| {
                    binding
                        .allocation
                        .as_ref()
                        .map(|evidence| evidence.allocated_at)
                }),
        );
    }
    times.sort_unstable();
    times.dedup();
    Ok(times)
}
