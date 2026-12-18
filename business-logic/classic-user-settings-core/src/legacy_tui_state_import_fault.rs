//! Test-only hooks for legacy TUI state import behaviors real files cannot provoke.
//!
//! Mirroring `classic-config-core`'s `installed_yaml_data_reset_fault.rs`, this file holds only
//! the narrow interleaving and durability-uncertainty hooks that no cooperating filesystem can
//! deterministically trigger on demand:
//!
//! - [`ImportFaults::legacy_backup_durability_unknown`] substitutes `Durability::Unknown` after
//!   real legacy JSON backup verification, proving import fails closed with
//!   `legacy_tui_state_backup_temp_sync_failed` before touching live User Settings.
//! - [`ImportFaults::settings_backup_durability_unknown`] substitutes `Durability::Unknown` after
//!   real pre-import User Settings backup verification, proving import fails closed with
//!   `legacy_tui_state_settings_backup_temp_sync_failed` before touching live User Settings.
//! - [`ImportFaults::after_backups`] runs immediately after backup verification and before the
//!   conflict rechecks and commit, proving external edits during the backup window return typed
//!   conflicts without overwriting newer bytes.
//! - [`ImportFaults::after_restore_publish`] runs immediately after restore publication and
//!   before reopen verification, proving corrupted restores roll back to the imported document.

use std::cell::RefCell;

/// Hooks applied to legacy TUI state import and restore operations on the current thread.
#[derive(Default)]
pub(super) struct ImportFaults {
    /// Report the legacy JSON backup's namespace durability as unconfirmed.
    pub(super) legacy_backup_durability_unknown: bool,
    /// Report the pre-import User Settings backup's namespace durability as unconfirmed.
    pub(super) settings_backup_durability_unknown: bool,
    /// Run arbitrary code after backup verification, before the conflict rechecks and commit.
    pub(super) after_backups: Option<Box<dyn Fn()>>,
    /// Run arbitrary code immediately after restore publication, before reopen verification.
    pub(super) after_restore_publish: Option<Box<dyn Fn()>>,
}

thread_local! {
    static FAULTS: RefCell<Option<ImportFaults>> = const { RefCell::new(None) };
}

/// Install `faults` on the current thread until the returned guard drops.
pub(super) fn install(faults: ImportFaults) -> ImportFaultGuard {
    FAULTS.with(|slot| *slot.borrow_mut() = Some(faults));
    ImportFaultGuard
}

/// Return whether the legacy JSON backup's durability should be reported as unconfirmed.
pub(super) fn legacy_backup_durability_unknown() -> bool {
    FAULTS.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|faults| faults.legacy_backup_durability_unknown)
    })
}

/// Return whether the pre-import User Settings backup's durability should be reported as
/// unconfirmed.
pub(super) fn settings_backup_durability_unknown() -> bool {
    FAULTS.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|faults| faults.settings_backup_durability_unknown)
    })
}

/// Run the hook installed for the point after backup verification and before conflict rechecks.
pub(super) fn after_backups() {
    run_hook(|faults| &mut faults.after_backups);
}

/// Run the hook installed for the point immediately after restore publication.
pub(super) fn after_restore_publish() {
    run_hook(|faults| &mut faults.after_restore_publish);
}

/// Take, invoke outside the `RefCell` borrow, and restore one optional hook slot.
fn run_hook(select: impl Fn(&mut ImportFaults) -> &mut Option<Box<dyn Fn()>>) {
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
pub(super) struct ImportFaultGuard;

impl Drop for ImportFaultGuard {
    fn drop(&mut self) {
        FAULTS.with(|slot| *slot.borrow_mut() = None);
    }
}
