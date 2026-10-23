//! Command-line surface. Full command set lands in M9.

use crate::core::error::{CoreError, Result};
use crate::platform::{mock::MockPlatform, Platform};

pub fn version_line() -> String {
    format!("display-rig {}", env!("CARGO_PKG_VERSION"))
}

pub fn capabilities_json() -> Result<String> {
    let capabilities = MockPlatform::default().capabilities();
    serde_json::to_string_pretty(&capabilities)
        .map_err(|error| CoreError::Invalid(format!("cannot serialize capabilities: {error}")))
}

pub fn list_displays_json() -> Result<String> {
    let displays = crate::platform::platform().list_displays()?;
    serde_json::to_string_pretty(&displays)
        .map_err(|error| CoreError::Invalid(format!("cannot serialize displays: {error}")))
}

pub fn list_touch_json() -> Result<String> {
    let devices = crate::platform::platform().list_touch()?;
    serde_json::to_string_pretty(&devices)
        .map_err(|error| CoreError::Invalid(format!("cannot serialize touch devices: {error}")))
}
