//! Test-only hooks for User Settings migration behaviors real files cannot provoke.
//!
//! Mirroring `classic-config-core`'s `installed_yaml_data_reset_fault.rs`, this file holds only
//! the narrow ordering and durability-uncertainty hooks that no cooperating filesystem can
//! deterministically trigger on demand:
//!
//! - [`MigrationFaults::backup_durability_unknown`] substitutes `Durability::Unknown` after a
//!   real verified backup completes, proving `apply` fails closed with
//!   `migration_backup_sync_failed` before replacing live User Settings.
//! - [`MigrationFaults::after_publish_destination`] runs immediately after `apply` publishes the
//!   migrated document and before reopen verification, proving corrupted publications roll back.
//! - [`MigrationFaults::after_restore_publish`] runs immediately after `restore` publishes the
//!   backup and before reopen verification, proving corrupted restores roll back.
//!
//! Stage-failure projection is tested directly against the error-mapper functions rather than
//! through publisher trait fakes.

use std::cell::RefCell;

/// Hooks applied to migration persistence operations on the current thread.
#[derive(Default)]
pub(super) struct MigrationFaults {
    /// Report the verified backup's namespace durability as unconfirmed before replacing live
    /// User Settings.
    pub(super) backup_durability_unknown: bool,
    /// Run arbitrary code immediately after `apply` publishes the migrated document, before
    /// reopen verification.
    pub(super) after_publish_destination: Option<Box<dyn Fn()>>,
    /// Run arbitrary code immediately after `restore` publishes the backup (and removes a legacy
    /// canonical winner), before reopen verification.
    pub(super) after_restore_publish: Option<Box<dyn Fn()>>,
}

thread_local! {
    static FAULTS: RefCell<Option<MigrationFaults>> = const { RefCell::new(None) };
}

/// Install `faults` on the current thread until the returned guard drops.
pub(super) fn install(faults: MigrationFaults) -> MigrationFaultGuard {
    FAULTS.with(|slot| *slot.borrow_mut() = Some(faults));
    MigrationFaultGuard
}

/// Return whether the verified backup's durability should be reported as unconfirmed.
pub(super) fn backup_durability_unknown() -> bool {
    FAULTS.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|faults| faults.backup_durability_unknown)
    })
}

/// Run the hook installed for the point immediately after `apply` publishes the destination.
pub(super) fn after_publish_destination() {
    run_hook(|faults| &mut faults.after_publish_destination);
}

/// Run the hook installed for the point immediately after `restore` publishes the restored file.
pub(super) fn after_restore_publish() {
    run_hook(|faults| &mut faults.after_restore_publish);
}

/// Take, invoke outside the `RefCell` borrow, and restore one optional hook slot.
fn run_hook(select: impl Fn(&mut MigrationFaults) -> &mut Option<Box<dyn Fn()>>) {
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
pub(super) struct MigrationFaultGuard;

impl Drop for MigrationFaultGuard {
    fn drop(&mut self) {
        FAULTS.with(|slot| *slot.borrow_mut() = None);
    }
}
