use classic_scanlog_core::{PapyrusMonitor, PapyrusPollEvent, PapyrusStats};
use std::path::PathBuf;

use super::ffi;

/// Opaque wrapper around `PapyrusMonitor` for CXX FFI.
pub(crate) struct CxxPapyrusMonitor {
    inner: PapyrusMonitor,
}

/// Convert `PapyrusStats` to the CXX-shared DTO.
fn papyrus_stats_to_dto(stats: &PapyrusStats) -> ffi::PapyrusStatsDto {
    ffi::PapyrusStatsDto {
        dumps: u32::try_from(stats.dumps).unwrap_or(u32::MAX),
        stacks: u32::try_from(stats.stacks).unwrap_or(u32::MAX),
        warnings: u32::try_from(stats.warnings).unwrap_or(u32::MAX),
        errors: u32::try_from(stats.errors).unwrap_or(u32::MAX),
        lines_processed: u32::try_from(stats.lines_processed).unwrap_or(u32::MAX),
        dumps_stacks_ratio: stats.dumps_to_stacks_ratio(),
    }
}

fn zero_stats_dto() -> ffi::PapyrusStatsDto {
    papyrus_stats_to_dto(&PapyrusStats::new())
}

pub(crate) fn papyrus_monitor_new(log_path: &str) -> Box<CxxPapyrusMonitor> {
    Box::new(CxxPapyrusMonitor {
        inner: PapyrusMonitor::new(PathBuf::from(log_path)),
    })
}

pub(crate) fn papyrus_monitor_poll(monitor: &mut CxxPapyrusMonitor) -> ffi::PapyrusPollStepDto {
    match monitor.inner.poll_once() {
        None => ffi::PapyrusPollStepDto {
            kind: ffi::PapyrusPollEventKind::NoChange,
            stats: zero_stats_dto(),
            error_message: String::new(),
        },
        Some(PapyrusPollEvent::Waiting) => ffi::PapyrusPollStepDto {
            kind: ffi::PapyrusPollEventKind::Waiting,
            stats: zero_stats_dto(),
            error_message: String::new(),
        },
        Some(PapyrusPollEvent::Attached { stats }) => ffi::PapyrusPollStepDto {
            kind: ffi::PapyrusPollEventKind::Attached,
            stats: papyrus_stats_to_dto(&stats),
            error_message: String::new(),
        },
        Some(PapyrusPollEvent::Updated { stats }) => ffi::PapyrusPollStepDto {
            kind: ffi::PapyrusPollEventKind::Updated,
            stats: papyrus_stats_to_dto(&stats),
            error_message: String::new(),
        },
        Some(PapyrusPollEvent::Rotated { stats }) => ffi::PapyrusPollStepDto {
            kind: ffi::PapyrusPollEventKind::Rotated,
            stats: papyrus_stats_to_dto(&stats),
            error_message: String::new(),
        },
        Some(PapyrusPollEvent::ReadError(error_message)) => ffi::PapyrusPollStepDto {
            kind: ffi::PapyrusPollEventKind::ReadError,
            stats: papyrus_stats_to_dto(monitor.inner.stats()),
            error_message,
        },
    }
}

#[cfg(test)]
#[path = "papyrus_tests.rs"]
mod tests;
