//! A host that cancels a continuation restore also stops fiscal's own
//! activation check, the longest single step of a large world's restore
//! (downstream gap G-148).

mod support;

use canwu_api::{
    BoundaryRequest, CanwuError, CompactedCanwu, DomainRecord, ErrorCode, PluginActivationContext,
    PluginRegistrar, SimulationPlugin,
};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use support::{Fixture, scenario};

/// Fiscal, on a host that sets its flag just as fiscal's activation check
/// starts. It keeps what that check answered.
struct CancelledAsItActivates<'a> {
    fiscal: &'a dyn SimulationPlugin,
    flag: &'a AtomicBool,
    answer: RefCell<Option<Result<(), CanwuError>>>,
}

impl SimulationPlugin for CancelledAsItActivates<'_> {
    fn name(&self) -> &str {
        self.fiscal.name()
    }

    fn version(&self) -> &str {
        self.fiscal.version()
    }

    fn semantic_hash(&self) -> &str {
        self.fiscal.semantic_hash()
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        self.fiscal.register(registrar)
    }

    fn validate_activation_in(
        &self,
        records: &[DomainRecord],
        context: &PluginActivationContext<'_>,
    ) -> Result<(), CanwuError> {
        self.flag.store(true, Ordering::Relaxed);
        let answer = self.fiscal.validate_activation_in(records, context);
        *self.answer.borrow_mut() = Some(answer.clone());
        answer
    }
}

/// The restore would end without fiscal's help, at the engine's next check.
/// So the test asks what fiscal itself answered.
#[test]
fn a_cancelled_restore_stops_inside_the_fiscal_activation_check() {
    let fixture = Fixture::new();
    let mut canwu = fixture.runtime(scenario(|_| {}));
    canwu
        .settle_boundary(BoundaryRequest::at(canwu.time()))
        .expect("a quiet boundary");
    let (checkpoint, hash) = canwu
        .continuation_checkpoint()
        .expect("a continuation checkpoint");
    let json = checkpoint.to_json().expect("the checkpoint encodes");

    let [commissions, fiscal] = fixture.plugins();
    let flag = AtomicBool::new(false);
    let cancelled = CancelledAsItActivates {
        fiscal,
        flag: &flag,
        answer: RefCell::new(None),
    };
    let restored = CompactedCanwu::from_continuation_checkpoint_json_verified_cancellable(
        &json,
        &hash,
        &[commissions, &cancelled],
        &flag,
    );
    assert!(restored.is_err_and(|error| error.code == ErrorCode::RestoreCancelled));
    let answer = cancelled
        .answer
        .into_inner()
        .expect("the restore reached fiscal's activation check");
    assert_eq!(
        answer.map_err(|error| error.code),
        Err(ErrorCode::RestoreCancelled),
        "fiscal's own check reads the flag"
    );

    flag.store(false, Ordering::Relaxed);
    let restored = CompactedCanwu::from_continuation_checkpoint_json_verified_cancellable(
        &json,
        &hash,
        &fixture.plugins(),
        &flag,
    )
    .expect("the same checkpoint restores once the flag is cleared");
    assert_eq!(restored.checkpoint_hash(), canwu.checkpoint_hash());
}
