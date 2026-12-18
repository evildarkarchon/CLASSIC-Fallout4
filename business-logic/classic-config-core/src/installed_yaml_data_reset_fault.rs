//! Test-only hooks for Local Ignore creation and reset behaviors real files cannot provoke.
//!
//! Neither creation nor reset owns a staging-and-publish sequence any longer, so the private
//! filesystem and publisher traits that used to exist purely as fault seams are gone. What is left
//! here is deliberately small, and the bar for adding to it is high: a hook belongs here only when
//! the behavior it exercises is real and there is no portable way to provoke it.
//!
//! - [`ResetFaults::after_verified_backup`] runs arbitrary caller code at a real point in the
//!   reset sequence. Everything around it is real — a real backup was published, a real conflict
//!   recheck and a real replacement follow. It exists because the two things it proves, that an
//!   edit landing during backup publication is preserved and that the critical section does not
//!   yield once entered, are facts about ordering that can only be observed from inside.
//! - [`ResetFaults::replacement_durability_unknown`] forces the post-publish durability outcome on
//!   reset. The replacement is genuinely published first, so the test still observes real bytes at
//!   the canonical path; only the barrier result is substituted. A directory synchronization does
//!   not fail on demand, and `classic-durable-publication`'s own injection hooks are private to
//!   that crate, so this is the only seam from which config-core can prove that
//!   `Durability::Unknown` becomes `ReplacementDurabilityUnknown` with a complete receipt.
//! - [`ResetFaults::before_local_ignore_publish`] and [`ResetFaults::after_local_ignore_publish`]
//!   run arbitrary caller code immediately before or after missing Local Ignore publication. They
//!   exist strictly for concurrent creation barriers and failure-interleaving scenarios against
//!   real temporary directories.
//! - [`ResetFaults::local_ignore_create_durability_unknown`] substitutes `Durability::Unknown`
//!   after real missing Local Ignore publication completes so config-core can prove that creation
//!   logs a warning, consumes `into_durability()`, and still returns a ready snapshot.
//!
//! What deliberately does **not** live here is stage-failure and backup-mismatch injection. Those
//! fakes returned before any filesystem work happened, which made every assertion around them
//! either vacuous or an echo of a literal written a few lines away in the production path. The
//! conditions themselves are provoked against real files in `classic-durable-publication`'s suite,
//! and the only part config-core still owns — projecting a neutral failure onto a published error
//! code — is tested directly against [`super::project_publication_error`],
//! [`super::project_reset_lock_error`], and [`super::project_local_ignore_create_error`] instead.
//!
//! Hooks are thread-local and installed for the lifetime of a [`ResetFaultGuard`]. A test that
//! runs load or reset on another thread must install them *on that thread*.

use std::cell::RefCell;

/// Hooks applied to one Local Ignore load or reset call on the current thread.
#[derive(Default)]
pub(super) struct ResetFaults {
    /// Report the replacement's namespace durability as unconfirmed after it is visible.
    pub(super) replacement_durability_unknown: bool,
    /// Report missing Local Ignore creation's namespace durability as unconfirmed after creation.
    pub(super) local_ignore_create_durability_unknown: bool,
    /// Run arbitrary code once the verified backup exists, before the replacement is staged.
    pub(super) after_verified_backup: Option<Box<dyn Fn()>>,
    /// Run arbitrary code immediately before missing Local Ignore publication.
    pub(super) before_local_ignore_publish: Option<Box<dyn Fn()>>,
    /// Run arbitrary code immediately after missing Local Ignore publication, before reread.
    pub(super) after_local_ignore_publish: Option<Box<dyn Fn()>>,
}

thread_local! {
    static FAULTS: RefCell<Option<ResetFaults>> = const { RefCell::new(None) };
}

/// Install `faults` on the current thread until the returned guard drops.
pub(super) fn install(faults: ResetFaults) -> ResetFaultGuard {
    FAULTS.with(|slot| *slot.borrow_mut() = Some(faults));
    ResetFaultGuard
}

/// Return whether replacement durability should be reported as unconfirmed.
pub(super) fn replacement_durability_unknown() -> bool {
    FAULTS.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|faults| faults.replacement_durability_unknown)
    })
}

/// Return whether missing Local Ignore creation durability should be reported as unconfirmed.
pub(super) fn local_ignore_create_durability_unknown() -> bool {
    FAULTS.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|faults| faults.local_ignore_create_durability_unknown)
    })
}

/// Run the interleaving hook installed for the point just after the verified backup.
///
/// The hook is taken out of the `RefCell` and invoked outside the borrow, then put back, so that
/// it may itself touch fault state without panicking on a re-entrant borrow.
pub(super) fn after_verified_backup() {
    run_hook(|faults| &mut faults.after_verified_backup);
}

/// Run the interleaving hook installed for the point just before missing Local Ignore publication.
pub(super) fn before_local_ignore_publish() {
    run_hook(|faults| &mut faults.before_local_ignore_publish);
}

/// Run the interleaving hook installed for the point just after missing Local Ignore publication.
pub(super) fn after_local_ignore_publish() {
    run_hook(|faults| &mut faults.after_local_ignore_publish);
}

/// Take, invoke outside the `RefCell` borrow, and restore one optional hook slot.
fn run_hook(select: impl Fn(&mut ResetFaults) -> &mut Option<Box<dyn Fn()>>) {
    let hook = FAULTS.with(|slot| slot.borrow_mut().as_mut().and_then(|f| select(f).take()));
    if let Some(hook) = hook {
        hook();
        FAULTS.with(|slot| {
            if let Some(faults) = slot.borrow_mut().as_mut() {
                *select(faults) = Some(hook);
            }
        });
    }
}

/// Clears every hook installed on this thread when dropped.
pub(super) struct ResetFaultGuard;

impl Drop for ResetFaultGuard {
    fn drop(&mut self) {
        FAULTS.with(|slot| *slot.borrow_mut() = None);
    }
}
