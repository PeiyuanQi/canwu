//! The 0.31.0 crossing contracts: interception by a running sum with no
//! draw (downstream gap G-126), which rounds the count of intercepted waves
//! to the nearest, keeps its sum through a save in mid-crossing, keeps one
//! sum per crossing, and moves only on a judged wave; and a wave capacity per
//! crossing (G-115), set by the host on the order and revised mid-crossing,
//! read in place of the rulebook's. A host may carry a sum across a cancel and
//! re-order, and a rulebook may make a crossing wait for the host's figure.

mod support;

use canwu_api::{
    Canwu, CanwuRun, CompactedCanwu, ErrorCode, SimDuration, SystemCadence, typed_domain_record,
};
use canwu_military::*;
use support::*;

fn crossing_id(value: &str) -> CrossingId {
    CrossingId::new(format!("test:crossing:{value}")).unwrap()
}

fn crossing_of<H: CanwuRun + ?Sized>(run: &H, value: &str) -> CrossingStateV1 {
    typed_domain_record(run, &crossing_reference(&crossing_id(value)))
        .unwrap()
        .decode_payload::<CrossingRecord>()
        .unwrap()
}

fn run(mode: InterceptMode, forces: &[ForceStateV1]) -> (Host, MilitaryPlugin) {
    run_with(&rulebook(&ParametricStepResolver::IDENTITY, mode), forces)
}

fn run_with(rulebook: &CombatRulebookV1, forces: &[ForceStateV1]) -> (Host, MilitaryPlugin) {
    let plugin = military_plugin();
    let records = scenario_records(rulebook, forces).unwrap();
    let canwu = Canwu::new_with_plugins(19, world(records), &[&plugin, &HostPlugin]).unwrap();
    (Host::new(canwu, Drive::Wake), plugin)
}

/// A crossing from site 3 to site 4 by `force`, in fog, with no defenders.
fn order(
    value: &str,
    force: &str,
    interceptor: Option<InterceptorInputV1>,
    wave_men: Option<u64>,
) -> MilitaryCommandV1 {
    order_in("fog", value, force, interceptor, wave_men)
}

/// A crossing from site 3 to site 4 by `force` under `weather` concealment.
fn order_in(
    weather: &str,
    value: &str,
    force: &str,
    interceptor: Option<InterceptorInputV1>,
    wave_men: Option<u64>,
) -> MilitaryCommandV1 {
    let mut environment = environment(false);
    environment.concealment = concealment(weather);
    MilitaryCommandV1::OrderCrossing(Box::new(OrderCrossingV1 {
        id: crossing_id(value),
        force: force_id(force),
        from: site(3),
        to: site(4),
        night: false,
        defenders: Vec::new(),
        holders: [Vec::new(), Vec::new()],
        inputs: [condition("march", 800), condition("defend", 700)],
        environment,
        interceptor,
        wave_men,
    }))
}

/// An interceptor whose wave score in fog is `score`: the fixture's control
/// weight is 10^4 and fog conceals 5,000.
fn interceptor(force: &str, score: u32) -> InterceptorInputV1 {
    InterceptorInputV1 {
        force: force_id(force),
        control_bp: score + 5_000,
        scouts: 0,
        evidence: Vec::new(),
    }
}

fn revise_wave(value: &str, expected_host_revision: u64, men: u64) -> MilitaryCommandV1 {
    MilitaryCommandV1::ReviseCrossing {
        crossing: crossing_id(value),
        expected_host_revision,
        interceptor: None,
        night: None,
        defenders: None,
        wave_men: Some(men),
        intercept_sum_bp: None,
    }
}

fn revise_sum(value: &str, expected_host_revision: u64, sum: u64) -> MilitaryCommandV1 {
    MilitaryCommandV1::ReviseCrossing {
        crossing: crossing_id(value),
        expected_host_revision,
        interceptor: None,
        night: None,
        defenders: None,
        wave_men: None,
        intercept_sum_bp: Some(sum),
    }
}

fn cancel(value: &str, expected_host_revision: u64) -> MilitaryCommandV1 {
    MilitaryCommandV1::CancelCrossing {
        crossing: crossing_id(value),
        expected_host_revision,
    }
}

/// A crossing's latest wave: its index, its men, and the men landed so far.
fn wave(host: &Host, value: &str) -> (u32, u64, u64) {
    let state = crossing_of(&host.canwu, value);
    let wave = state.last_wave.expect("a wave crossed");
    (wave.index, wave.men, state.landed)
}

/// The 1-based waves a running sum intercepts among `waves` waves at
/// `score`, and the sum it ends at.
fn intercepted(score: i64, waves: u32) -> (Vec<u32>, u64) {
    let mut sum = INTERCEPT_SUM_START_BP;
    let mut hits = Vec::new();
    for wave in 1..=waves {
        let (next, hit) = intercept_running_sum(sum, score);
        if hit {
            hits.push(wave);
        }
        sum = next;
    }
    (hits, sum)
}

/// Two `RunningSum` crossings ordered on day 0 and judged in the day-1
/// boundary: `a` at a score of 2,020, `b` at 5,020, each with its own
/// interceptor.
fn two_judged_crossings() -> (Host, MilitaryPlugin) {
    let forces = [
        force("red-a", 1, &red(), 3, &[("infantry", 10_000, infantry())]),
        force("red-b", 1, &red(), 3, &[("infantry", 10_000, infantry())]),
        force("fleet-a", 2, &blue(), 3, &[("vessels", 300, vessels())]),
        force("fleet-b", 2, &blue(), 3, &[("vessels", 300, vessels())]),
    ];
    let (mut host, plugin) = run(InterceptMode::RunningSum, &forces);
    host.day(
        0,
        &[
            (
                red(),
                order("a", "red-a", Some(interceptor("fleet-a", 2_020)), None),
            ),
            (
                red(),
                order("b", "red-b", Some(interceptor("fleet-b", 5_020)), None),
            ),
        ],
    );
    assert_eq!(crossing_of(&host.canwu, "a").intercept_sum_bp, 5_000);
    assert_eq!(crossing_of(&host.canwu, "b").intercept_sum_bp, 5_000);
    host.day(1, &[]);
    (host, plugin)
}

// G-126 acceptance 1.
#[test]
fn sixteen_waves_at_2020_intercept_exactly_waves_3_8_and_13() {
    assert_eq!(INTERCEPT_SUM_START_BP, 5_000);
    // 16 waves at 2,020 expect 3.232 interceptions: the count rounds to 3.
    assert_eq!(intercepted(2_020, 16), (vec![3, 8, 13], 5_000 + 16 * 2_020));
}

// G-126 acceptance 2.
#[test]
fn a_wave_at_10000_is_always_intercepted_and_a_wave_at_0_never() {
    // A score above 10^4 counts as 10^4.
    for score in [10_000, 12_345, i64::MAX] {
        let (hits, sum) = intercepted(score, 16);
        assert_eq!(hits, (1..=16).collect::<Vec<_>>(), "score {score}");
        assert_eq!(sum, 5_000 + 16 * 10_000, "score {score}");
    }
    // A negative score does not lower the sum.
    for score in [0, -7_000, i64::MIN] {
        assert_eq!(intercepted(score, 16), (Vec::new(), 5_000), "score {score}");
    }
}

// G-126 acceptance 3.
#[test]
fn waves_at_5020_alternate_from_the_first() {
    assert_eq!(
        intercepted(5_020, 16).0,
        (1..=16).step_by(2).collect::<Vec<_>>()
    );
}

// G-126 acceptance 4: a crossing saved after its first wave continues its
// sum after a continuation restore and after a snapshot restore exactly as
// the uninterrupted run does.
#[test]
fn a_save_and_continue_in_mid_crossing_keeps_the_sum() {
    let (mut host, plugin) = two_judged_crossings();
    assert_eq!(crossing_of(&host.canwu, "a").intercept_sum_bp, 7_020);

    let (checkpoint, hash) = host.canwu.continuation_checkpoint().unwrap();
    let mut continued = CompactedCanwu::from_continuation_checkpoint_verified(
        checkpoint,
        &hash,
        &[&plugin, &HostPlugin],
    )
    .unwrap();
    assert_eq!(crossing_of(&continued, "a").intercept_sum_bp, 7_020);
    let snapshot = host.canwu.snapshot_json().unwrap();
    let restored =
        Canwu::from_snapshot_json_with_plugins(&snapshot, &[&plugin, &HostPlugin]).unwrap();
    let mut loaded = Host::new(restored, Drive::Wake);
    loaded.skip_requests(&host);

    // Days 2 and 3: crossing a reaches 9,040 (landed), then 11,060, which
    // passes 10^4, so its third wave is caught. A sum lost on restore would
    // read 9,040 on day 3 and land the wave.
    for day in 2..=3 {
        host.day(day, &[]);
        loaded.day(day, &[]);
        let at = at_day(day);
        let now = continued.time();
        continued
            .advance_canonical(at.checked_sub(now).unwrap_or(SimDuration::ZERO))
            .unwrap();
        continued
            .schedule_calendar_boundary(at, vec![SystemCadence::Daily])
            .unwrap();
        continued.advance_canonical(SimDuration::ZERO).unwrap();
    }
    for state in [
        crossing_of(&host.canwu, "a"),
        crossing_of(&loaded.canwu, "a"),
        crossing_of(&continued, "a"),
    ] {
        assert_eq!(state.intercept_sum_bp, 11_060);
        assert_eq!(state.landed, 2_000);
        let wave = state.last_wave.expect("crossing a sent its third wave");
        assert_eq!((wave.index, wave.intercepted), (2, true));
    }
    assert_eq!(loaded.canwu.checkpoint_hash(), host.canwu.checkpoint_hash());
    assert_eq!(continued.checkpoint_hash(), host.canwu.checkpoint_hash());
}

// G-126 acceptance 5: both first waves are judged in one boundary. A shared
// sum would read 12,040 on both records.
#[test]
fn two_crossings_in_one_boundary_keep_their_own_sums() {
    let (host, _plugin) = two_judged_crossings();
    let a = crossing_of(&host.canwu, "a");
    let b = crossing_of(&host.canwu, "b");
    assert_eq!(a.intercept_sum_bp, 7_020);
    assert_eq!(b.intercept_sum_bp, 10_020);
    let first = a.last_wave.expect("crossing a sent its first wave");
    assert_eq!((first.index, first.intercepted), (0, false));
    assert_eq!(first.intercept_bp, Some(2_020));
    assert_eq!(first.draw, None, "a running sum draws nothing");
    let first = b.last_wave.expect("crossing b sent its first wave");
    assert_eq!((first.index, first.intercepted), (0, true));
    assert_eq!(first.draw, None, "a running sum draws nothing");
    assert!(
        first.engagement.is_some(),
        "the caught wave opens a ferry fight"
    );
}

// G-115 acceptance: three crossings in one boundary carry the rulebook's
// wave and each its own.
#[test]
fn two_crossings_in_one_boundary_carry_each_its_own_wave_men() {
    let forces = [
        force("red-a", 1, &red(), 3, &[("infantry", 5_000, infantry())]),
        force("red-b", 1, &red(), 3, &[("infantry", 5_000, infantry())]),
        force("red-c", 1, &red(), 3, &[("infantry", 5_000, infantry())]),
    ];
    let (mut host, _plugin) = run(InterceptMode::Threshold, &forces);
    host.day(
        0,
        &[
            (trusted(), order("a", "red-a", None, Some(300))),
            (trusted(), order("b", "red-b", None, Some(700))),
            (red(), order("c", "red-c", None, None)),
        ],
    );
    host.day(1, &[]);
    assert_eq!(wave(&host, "a"), (0, 300, 300));
    assert_eq!(wave(&host, "b"), (0, 700, 700));
    assert_eq!(wave(&host, "c"), (0, 1_000, 1_000), "the rulebook's wave");
    assert!(rejections(&host.canwu).is_empty());
}

/// A host revision mid-crossing changes the next wave; a zero capacity lets
/// the slot pass as a closed river does; and a wave that is not judged (no
/// interceptor, or a slot that sends no wave) leaves the running sum alone.
#[test]
fn a_host_revision_changes_the_next_wave_and_an_unjudged_wave_leaves_the_sum() {
    let forces = [
        force("red-a", 1, &red(), 3, &[("infantry", 5_000, infantry())]),
        force("red-b", 1, &red(), 3, &[("infantry", 5_000, infantry())]),
        force("fleet", 2, &blue(), 3, &[("vessels", 300, vessels())]),
    ];
    let (mut host, _plugin) = run(InterceptMode::RunningSum, &forces);
    host.day(
        0,
        &[
            (red(), order("a", "red-a", None, None)),
            (
                trusted(),
                order("b", "red-b", Some(interceptor("fleet", 2_020)), Some(300)),
            ),
        ],
    );
    host.day(1, &[]);
    assert_eq!(wave(&host, "a"), (0, 1_000, 1_000));
    assert_eq!(wave(&host, "b"), (0, 300, 300));
    assert_eq!(
        crossing_of(&host.canwu, "a").intercept_sum_bp,
        5_000,
        "no interceptor: not judged"
    );
    assert_eq!(crossing_of(&host.canwu, "b").intercept_sum_bp, 7_020);

    host.now(&[
        (trusted(), revise_wave("a", 0, 450)),
        (trusted(), revise_wave("b", 0, 0)),
    ]);
    host.day(2, &[]);
    assert_eq!(wave(&host, "a"), (1, 450, 1_450));
    let b = crossing_of(&host.canwu, "b");
    assert_eq!(
        (b.waves_sent, b.landed, b.next_wave_at),
        (1, 300, at_day(3)),
        "a zero wave passes its slot"
    );
    assert_eq!(b.intercept_sum_bp, 7_020, "a passed slot is not judged");

    host.now(&[(trusted(), revise_wave("b", 1, 200))]);
    host.day(3, &[]);
    assert_eq!(wave(&host, "b"), (1, 200, 500));
    let b = crossing_of(&host.canwu, "b");
    assert_eq!(b.intercept_sum_bp, 9_040);
    assert_eq!(crossing_of(&host.canwu, "a").intercept_sum_bp, 5_000);
    assert!(rejections(&host.canwu).is_empty());
}

/// Only the host sets `wave_men`: an actor's order carrying it is refused,
/// and after a host cut an actor's revision carrying it is refused and the
/// cut stands.
#[test]
fn after_a_host_cut_a_non_trusted_wave_men_revision_is_refused_and_the_cut_stands() {
    let forces = [
        force("red-a", 1, &red(), 3, &[("infantry", 5_000, infantry())]),
        force("red-b", 1, &red(), 3, &[("infantry", 5_000, infantry())]),
    ];
    let (mut host, _plugin) = run(InterceptMode::Threshold, &forces);
    host.day(
        0,
        &[
            (trusted(), order("a", "red-a", None, Some(1_000))),
            (red(), order("b", "red-b", None, Some(300))),
        ],
    );
    assert!(
        !registry(&host.canwu)
            .unwrap()
            .open_crossings
            .contains(&crossing_id("b")),
        "an actor's order carrying wave_men opens nothing"
    );

    // The host cuts the lift (the far bank withdrew its boats); the crossing
    // side's controller tries to restore it.
    host.now(&[
        (trusted(), revise_wave("a", 0, 400)),
        (red(), revise_wave("a", 1, 5_000)),
    ]);
    let rejected = rejections(&host.canwu);
    assert_eq!(rejected.len(), 2, "{rejected:#?}");
    assert!(
        rejected
            .iter()
            .all(|line| line.starts_with("InvalidAuthority")),
        "{rejected:#?}"
    );
    let a = crossing_of(&host.canwu, "a");
    assert_eq!((a.wave_men, a.host_revision), (Some(400), 1));

    host.day(1, &[]);
    assert_eq!(wave(&host, "a"), (0, 400, 400), "the cut stands");
}

/// R5: a wave with an eligible interceptor but no fight possible (the one
/// engagement slot taken by the ferry fight of a crossing settled before it in
/// the same boundary) lands unjudged and leaves the sum.
#[test]
fn a_wave_with_an_interceptor_but_no_fight_possible_leaves_the_sum() {
    let mut book = rulebook(&ParametricStepResolver::IDENTITY, InterceptMode::RunningSum);
    book.limits.open_engagements = 1;
    let book = book.sealed().unwrap();
    let forces = [
        force("red-a", 1, &red(), 3, &[("infantry", 10_000, infantry())]),
        force("red-b", 1, &red(), 3, &[("infantry", 10_000, infantry())]),
        force("fleet-a", 2, &blue(), 3, &[("vessels", 300, vessels())]),
        force("fleet-b", 2, &blue(), 3, &[("vessels", 300, vessels())]),
    ];
    let (mut host, _plugin) = run_with(&book, &forces);
    host.day(
        0,
        &[
            (
                red(),
                order("a", "red-a", Some(interceptor("fleet-a", 10_000)), None),
            ),
            (
                red(),
                order("b", "red-b", Some(interceptor("fleet-b", 2_020)), None),
            ),
        ],
    );
    host.day(1, &[]);
    let a = crossing_of(&host.canwu, "a");
    let caught = a.last_wave.expect("crossing a sent its first wave");
    assert!(caught.intercepted && caught.engagement.is_some());
    assert_eq!(registry(&host.canwu).unwrap().open_engagements.len(), 1);
    let b = crossing_of(&host.canwu, "b");
    let wave = b.last_wave.clone().expect("crossing b sent its first wave");
    assert_eq!(
        (wave.intercepted, wave.intercept_bp, wave.men, b.landed),
        (false, None, 1_000, 1_000),
        "no fight possible: the wave lands unjudged"
    );
    assert_eq!(b.intercept_sum_bp, 5_000);
}

/// R5: an interceptor below `min_control_bp` (4,000) is not eligible, so its
/// wave is not judged. Had it been scored, clear weather would have added
/// 3,999.
#[test]
fn a_wave_with_an_ineligible_interceptor_leaves_the_sum() {
    let forces = [
        force("red-a", 1, &red(), 3, &[("infantry", 10_000, infantry())]),
        force("fleet", 2, &blue(), 3, &[("vessels", 300, vessels())]),
    ];
    let (mut host, _plugin) = run(InterceptMode::RunningSum, &forces);
    let weak = InterceptorInputV1 {
        force: force_id("fleet"),
        control_bp: 3_999,
        scouts: 0,
        evidence: Vec::new(),
    };
    host.day(
        0,
        &[(red(), order_in("clear", "a", "red-a", Some(weak), None))],
    );
    host.day(1, &[]);
    let a = crossing_of(&host.canwu, "a");
    let wave = a.last_wave.clone().expect("crossing a sent its first wave");
    assert_eq!(
        (wave.intercepted, wave.intercept_bp, a.landed),
        (false, None, 1_000)
    );
    assert_eq!(a.intercept_sum_bp, 5_000);
}

/// R6 (i): the host carries the sum of a cancelled crossing to the crossing
/// re-ordered at the same ferry, which is then caught on the wave the
/// uncancelled one would have been (the third, at 11,060). A re-order the
/// host does not revise starts again at 5,000 and lands that wave.
#[test]
fn a_host_revise_carries_the_sum_across_a_cancel_and_re_order() {
    let forces = [
        force("red-a", 1, &red(), 3, &[("infantry", 10_000, infantry())]),
        force("red-b", 1, &red(), 3, &[("infantry", 10_000, infantry())]),
        force("fleet-a", 2, &blue(), 3, &[("vessels", 300, vessels())]),
        force("fleet-b", 2, &blue(), 3, &[("vessels", 300, vessels())]),
    ];
    let (mut host, _plugin) = run(InterceptMode::RunningSum, &forces);
    let screen_a = || Some(interceptor("fleet-a", 2_020));
    let screen_b = || Some(interceptor("fleet-b", 2_020));
    host.day(
        0,
        &[
            (red(), order("a", "red-a", screen_a(), None)),
            (red(), order("b", "red-b", screen_b(), None)),
        ],
    );
    host.day(1, &[]);
    host.day(2, &[]);
    let carried = crossing_of(&host.canwu, "a").intercept_sum_bp;
    assert_eq!(carried, 9_040);
    assert_eq!(crossing_of(&host.canwu, "b").intercept_sum_bp, 9_040);

    host.now(&[
        (red(), cancel("a", 0)),
        (red(), order("a2", "red-a", screen_a(), None)),
        (trusted(), revise_sum("a2", 0, carried)),
        (red(), cancel("b", 0)),
        (red(), order("b2", "red-b", screen_b(), None)),
    ]);
    assert!(rejections(&host.canwu).is_empty());
    assert_eq!(crossing_of(&host.canwu, "a2").intercept_sum_bp, 9_040);
    assert_eq!(crossing_of(&host.canwu, "b2").intercept_sum_bp, 5_000);

    host.day(3, &[]);
    let a2 = crossing_of(&host.canwu, "a2");
    let wave = a2.last_wave.expect("a2 sent its first wave");
    assert_eq!(
        (a2.intercept_sum_bp, wave.index, wave.intercepted),
        (11_060, 0, true)
    );
    let b2 = crossing_of(&host.canwu, "b2");
    let wave = b2.last_wave.expect("b2 sent its first wave");
    assert_eq!((b2.intercept_sum_bp, wave.intercepted), (7_020, false));
}

/// R6 (ii): with `wave_awaits_host` on, a crossing whose capacity the host
/// has not set passes its slots as on a closed river (nothing lands, nothing
/// is rejected, the sum does not move) and lands from the first slot after
/// the host's revision. A trusted order that names a capacity lands at once.
#[test]
fn with_wave_awaits_host_a_crossing_lands_nothing_until_the_host_sets_its_wave() {
    let mut book = rulebook(&ParametricStepResolver::IDENTITY, InterceptMode::RunningSum);
    book.crossing.wave_awaits_host = true;
    let book = book.sealed().unwrap();
    let forces = [
        force("red-a", 1, &red(), 3, &[("infantry", 5_000, infantry())]),
        force("red-b", 1, &red(), 3, &[("infantry", 5_000, infantry())]),
        force("fleet", 2, &blue(), 3, &[("vessels", 300, vessels())]),
    ];
    let (mut host, _plugin) = run_with(&book, &forces);
    host.day(
        0,
        &[
            (
                red(),
                order("a", "red-a", Some(interceptor("fleet", 2_020)), None),
            ),
            (trusted(), order("b", "red-b", None, Some(500))),
        ],
    );
    host.day(1, &[]);
    let a = crossing_of(&host.canwu, "a");
    assert_eq!(
        (
            a.last_wave.is_none(),
            a.waves_sent,
            a.landed,
            a.next_wave_at
        ),
        (true, 0, 0, at_day(2)),
        "the slot passes"
    );
    assert_eq!(a.intercept_sum_bp, 5_000, "a passed slot is not judged");
    assert_eq!(wave(&host, "b"), (0, 500, 500), "the host's order lands");

    host.now(&[(trusted(), revise_wave("a", 0, 600))]);
    host.day(2, &[]);
    assert_eq!(wave(&host, "a"), (0, 600, 600));
    assert_eq!(crossing_of(&host.canwu, "a").intercept_sum_bp, 7_020);
    assert!(rejections(&host.canwu).is_empty());
}

/// R6 (iii): the flag is off unless the rulebook says otherwise (also when
/// the key is left out of its JSON), and then an actor's crossing lands the
/// rulebook's wave from its first slot, as in 0.30.0.
#[test]
fn with_wave_awaits_host_off_an_actor_crossing_lands_the_rulebook_wave() {
    let book = rulebook(&ParametricStepResolver::IDENTITY, InterceptMode::Threshold);
    assert!(!book.crossing.wave_awaits_host);
    let mut json = serde_json::to_value(&book.crossing).unwrap();
    json.as_object_mut().unwrap().remove("wave_awaits_host");
    let read: CrossingRulesV1 = serde_json::from_value(json).unwrap();
    assert_eq!(read, book.crossing, "a missing key reads false");

    let forces = [force(
        "red-a",
        1,
        &red(),
        3,
        &[("infantry", 5_000, infantry())],
    )];
    let (mut host, _plugin) = run_with(&book, &forces);
    host.day(0, &[(red(), order("a", "red-a", None, None))]);
    host.day(1, &[]);
    assert_eq!(wave(&host, "a"), (0, 1_000, 1_000));
}

/// R6 (iv): only the host sets `intercept_sum_bp`; an actor's revision that
/// carries it is a recorded `InvalidAuthority` rejection, and a value below
/// the start or above `MAX_INTERCEPT_SUM_BP` is refused at admission (R8).
/// Both edges, exactly 5,000 and exactly the ceiling, are accepted (R9).
#[test]
fn a_non_trusted_revise_of_intercept_sum_bp_is_refused() {
    let forces = [
        force("red-a", 1, &red(), 3, &[("infantry", 5_000, infantry())]),
        force("fleet", 2, &blue(), 3, &[("vessels", 300, vessels())]),
    ];
    let (mut host, _plugin) = run(InterceptMode::RunningSum, &forces);
    host.day(
        0,
        &[(
            red(),
            order("a", "red-a", Some(interceptor("fleet", 2_020)), None),
        )],
    );
    host.day(1, &[]);
    host.now(&[(red(), revise_sum("a", 0, 9_999))]);
    let rejected = rejections(&host.canwu);
    assert_eq!(rejected.len(), 1, "{rejected:#?}");
    assert!(rejected[0].starts_with("InvalidAuthority"), "{rejected:#?}");
    host.now(&[(trusted(), revise_sum("a", 0, 4_999))]);
    host.now(&[(trusted(), revise_sum("a", 0, MAX_INTERCEPT_SUM_BP + 1))]);
    host.now(&[(trusted(), revise_sum("a", 0, u64::MAX))]);
    assert_eq!(
        refused_attempts(&host.canwu),
        vec![ErrorCode::ValueOutOfRange; 3]
    );
    let a = crossing_of(&host.canwu, "a");
    assert_eq!((a.intercept_sum_bp, a.host_revision), (7_020, 0));

    // The edges are accepted: a reset to exactly the start, then the ceiling.
    host.now(&[(trusted(), revise_sum("a", 0, 5_000))]);
    let a = crossing_of(&host.canwu, "a");
    assert_eq!((a.intercept_sum_bp, a.host_revision), (5_000, 1));
    host.now(&[(trusted(), revise_sum("a", 1, MAX_INTERCEPT_SUM_BP))]);
    let a = crossing_of(&host.canwu, "a");
    assert_eq!(
        (a.intercept_sum_bp, a.host_revision),
        (MAX_INTERCEPT_SUM_BP, 2)
    );
    assert_eq!(refused_attempts(&host.canwu).len(), 3);
    assert_eq!(rejections(&host.canwu).len(), 1);
}
