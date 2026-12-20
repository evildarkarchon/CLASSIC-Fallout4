//! Custom Scan Folder validation adapter for `classic::scanner`.

use super::ffi;
use std::path::Path;

pub(crate) fn validate_custom_scan_folder(
    installation_root: &str,
    path: &str,
) -> ffi::CustomScanFolderValidationDto {
    match classic_scanlog_core::validate_custom_scan_folder(
        Path::new(installation_root),
        Path::new(path),
    ) {
        Ok(()) => ffi::CustomScanFolderValidationDto {
            is_valid: true,
            error_message: String::new(),
        },
        Err(error) => ffi::CustomScanFolderValidationDto {
            is_valid: false,
            error_message: error.to_string(),
        },
    }
}

#[cfg(test)]
#[path = "custom_scan_tests.rs"]
mod tests;
