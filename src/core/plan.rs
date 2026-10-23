use crate::core::error::{CoreError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanOutcome {
    Applied,
    RolledBack { reason: String },
}

/// Side effects needed to apply, verify, and roll back a change.
pub trait PlanOps {
    type Snapshot;

    fn snapshot(&mut self) -> Result<Self::Snapshot>;
    fn apply(&mut self) -> Result<()>;
    fn verify(&mut self) -> Result<()>;
    fn rollback(&mut self, snapshot: Self::Snapshot) -> Result<()>;
}

fn rollback_after_failure<P: PlanOps>(
    ops: &mut P,
    snapshot: P::Snapshot,
    cause: CoreError,
) -> CoreError {
    match ops.rollback(snapshot) {
        Ok(()) => cause,
        Err(rollback_error) => CoreError::Rollback(format!(
            "operation failed: {cause}; rollback failed: {rollback_error}"
        )),
    }
}

/// Runs snapshot -> apply -> verify -> confirm.
///
/// `confirm` is expected to block for the platform's confirmation window
/// (15 seconds for display mode changes). Returning `false` rolls back.
pub fn execute<P: PlanOps>(ops: &mut P, confirm: impl FnOnce() -> bool) -> Result<PlanOutcome> {
    let snapshot = ops.snapshot()?;

    if let Err(error) = ops.apply() {
        return Err(rollback_after_failure(ops, snapshot, error));
    }

    if let Err(error) = ops.verify() {
        return Err(rollback_after_failure(ops, snapshot, error));
    }

    if !confirm() {
        ops.rollback(snapshot)?;
        return Ok(PlanOutcome::RolledBack {
            reason: "user declined the change".into(),
        });
    }

    Ok(PlanOutcome::Applied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeOps {
        pub applied: bool,
        pub fail_apply: bool,
        pub fail_verify: bool,
        pub rollback_count: usize,
    }

    impl PlanOps for FakeOps {
        type Snapshot = bool;

        fn snapshot(&mut self) -> Result<bool> {
            Ok(self.applied)
        }

        fn apply(&mut self) -> Result<()> {
            if self.fail_apply {
                return Err(CoreError::Platform("apply failed".into()));
            }
            self.applied = true;
            Ok(())
        }

        fn verify(&mut self) -> Result<()> {
            if self.fail_verify {
                return Err(CoreError::Platform("verify failed".into()));
            }
            Ok(())
        }

        fn rollback(&mut self, snapshot: bool) -> Result<()> {
            self.rollback_count += 1;
            self.applied = snapshot;
            Ok(())
        }
    }

    #[test]
    fn applies_when_confirmed() {
        let mut ops = FakeOps::default();
        let outcome = execute(&mut ops, || true).expect("plan");
        assert_eq!(outcome, PlanOutcome::Applied);
        assert!(ops.applied);
        assert_eq!(ops.rollback_count, 0);
    }

    #[test]
    fn rolls_back_when_declined() {
        let mut ops = FakeOps::default();
        let outcome = execute(&mut ops, || false).expect("plan");
        assert!(matches!(outcome, PlanOutcome::RolledBack { .. }));
        assert!(!ops.applied);
        assert_eq!(ops.rollback_count, 1);
    }

    #[test]
    fn rolls_back_on_apply_failure() {
        let mut ops = FakeOps {
            fail_apply: true,
            ..Default::default()
        };
        assert!(execute(&mut ops, || true).is_err());
        assert_eq!(ops.rollback_count, 1);
    }

    #[test]
    fn rolls_back_on_verify_failure() {
        let mut ops = FakeOps {
            fail_verify: true,
            ..Default::default()
        };
        assert!(execute(&mut ops, || true).is_err());
        assert_eq!(ops.rollback_count, 1);
        assert!(!ops.applied);
    }
}
