//! In-memory platform implementation used by unit and CLI tests.

use std::sync::Mutex;

use super::{Platform, PlatformEvent};
use crate::core::capability::{Access, Capabilities};
use crate::core::error::{CoreError, Result};
use crate::core::model::{
    Display, DisplayId, Geometry, Mode, Rotation, TouchDevice, TouchDeviceId,
};

struct MockState {
    displays: Vec<Display>,
    touch: Vec<TouchDevice>,
    capabilities: Capabilities,
    fail_next_write: bool,
    events: Vec<PlatformEvent>,
}

pub struct MockPlatform {
    state: Mutex<MockState>,
}

impl MockPlatform {
    pub fn new(
        displays: Vec<Display>,
        touch: Vec<TouchDevice>,
        capabilities: Capabilities,
    ) -> Self {
        Self {
            state: Mutex::new(MockState {
                displays,
                touch,
                capabilities,
                fail_next_write: false,
                events: Vec::new(),
            }),
        }
    }

    pub fn fail_next_write(&self) {
        self.state.lock().expect("mock lock").fail_next_write = true;
    }

    fn guard_write(&self) -> Result<std::sync::MutexGuard<'_, MockState>> {
        let mut state = self.state.lock().expect("mock lock");
        if state.fail_next_write {
            state.fail_next_write = false;
            return Err(CoreError::Platform("injected write failure".into()));
        }
        Ok(state)
    }

    fn display_mut<'a>(state: &'a mut MockState, id: &DisplayId) -> Result<&'a mut Display> {
        state
            .displays
            .iter_mut()
            .find(|display| display.id.connector == id.connector)
            .ok_or_else(|| CoreError::NotFound(id.connector.clone()))
    }
}

impl Default for MockPlatform {
    fn default() -> Self {
        let display = Display {
            id: DisplayId {
                connector: "HDMI-1".into(),
                edid_vendor: Some("DEL".into()),
                edid_product: Some("S2722QC".into()),
                edid_serial: Some("59PKLD3".into()),
                interface_path: None,
            },
            name: "DELL S2722QC".into(),
            enabled: true,
            primary: true,
            rotation: Rotation::R0,
            scale: 1.0,
            geometry: Geometry { x: 0, y: 0 },
            current_mode: Some(Mode::new(1920, 1080, 60.0)),
            available_modes: vec![
                Mode::new(1920, 1080, 60.0),
                Mode::new(1920, 1080, 50.0),
                Mode::new(1280, 720, 60.0),
            ],
        };
        let touch = TouchDevice {
            id: TouchDeviceId {
                vendor_id: "04f3".into(),
                product_id: "2d4a".into(),
                name: "ELAN Touchscreen".into(),
                path: None,
            },
            bound_display: None,
            pending_verify: false,
        };
        let mut capabilities = Capabilities::unsupported();
        capabilities.displays = Access::ReadWrite;
        capabilities.modes = Access::ReadWrite;
        capabilities.rotation = Access::ReadWrite;
        capabilities.scale = Access::ReadWrite;
        capabilities.primary = Access::ReadWrite;
        capabilities.layout = Access::ReadWrite;
        capabilities.touch_binding = Access::ReadWrite;

        Self::new(vec![display], vec![touch], capabilities)
    }
}

impl Platform for MockPlatform {
    fn capabilities(&self) -> Capabilities {
        self.state.lock().expect("mock lock").capabilities.clone()
    }

    fn list_displays(&self) -> Result<Vec<Display>> {
        Ok(self.state.lock().expect("mock lock").displays.clone())
    }

    fn list_modes(&self, id: &DisplayId) -> Result<Vec<Mode>> {
        let state = self.state.lock().expect("mock lock");
        let display = state
            .displays
            .iter()
            .find(|display| display.id.connector == id.connector)
            .ok_or_else(|| CoreError::NotFound(id.connector.clone()))?;
        Ok(display.available_modes.clone())
    }

    fn set_mode(&self, id: &DisplayId, mode: &Mode) -> Result<()> {
        let mut state = self.guard_write()?;
        Self::display_mut(&mut state, id)?.current_mode = Some(mode.clone());
        Ok(())
    }

    fn set_rotation(&self, id: &DisplayId, rotation: Rotation) -> Result<()> {
        let mut state = self.guard_write()?;
        Self::display_mut(&mut state, id)?.rotation = rotation;
        Ok(())
    }

    fn set_scale(&self, id: &DisplayId, scale: f32) -> Result<()> {
        let mut state = self.guard_write()?;
        Self::display_mut(&mut state, id)?.scale = scale;
        Ok(())
    }

    fn list_scale_options(&self, id: &DisplayId) -> Result<Vec<f32>> {
        let state = self.state.lock().expect("mock lock");
        let exists = state
            .displays
            .iter()
            .any(|display| display.id.connector == id.connector);
        if !exists {
            return Err(CoreError::NotFound(id.connector.clone()));
        }
        Ok(vec![1.0, 1.25, 1.5])
    }

    fn set_primary(&self, id: &DisplayId) -> Result<()> {
        let mut state = self.guard_write()?;
        for display in &mut state.displays {
            display.primary = display.id.connector == id.connector;
        }
        Ok(())
    }

    fn apply_layout(&self, positions: &[(DisplayId, (i32, i32))]) -> Result<()> {
        let mut state = self.guard_write()?;
        for (id, (x, y)) in positions {
            Self::display_mut(&mut state, id)?.geometry = Geometry { x: *x, y: *y };
        }
        Ok(())
    }

    fn list_touch(&self) -> Result<Vec<TouchDevice>> {
        Ok(self.state.lock().expect("mock lock").touch.clone())
    }

    fn bind_touch(&self, device: &TouchDeviceId, display: &DisplayId) -> Result<()> {
        let mut state = self.guard_write()?;
        let touch = state
            .touch
            .iter_mut()
            .find(|touch| {
                touch.id.vendor_id == device.vendor_id
                    && touch.id.product_id == device.product_id
                    && touch.id.name == device.name
            })
            .ok_or_else(|| CoreError::NotFound(device.name.clone()))?;
        touch.bound_display = Some(display.clone());
        Ok(())
    }

    fn unbind_touch(&self, device: &TouchDeviceId) -> Result<()> {
        let mut state = self.guard_write()?;
        let touch = state
            .touch
            .iter_mut()
            .find(|touch| {
                touch.id.vendor_id == device.vendor_id
                    && touch.id.product_id == device.product_id
                    && touch.id.name == device.name
            })
            .ok_or_else(|| CoreError::NotFound(device.name.clone()))?;
        touch.bound_display = None;
        Ok(())
    }

    fn is_elevated(&self) -> bool {
        true
    }

    fn poll_events(&self) -> Vec<PlatformEvent> {
        std::mem::take(&mut self.state.lock().expect("mock lock").events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_fixture_displays() {
        let platform = MockPlatform::default();
        let displays = platform.list_displays().expect("displays");
        assert_eq!(displays.len(), 1);
        assert_eq!(displays[0].id.connector, "HDMI-1");
    }

    #[test]
    fn lists_fixture_scale_options() {
        let platform = MockPlatform::default();
        let display = platform.list_displays().expect("displays")[0].id.clone();
        assert_eq!(
            platform
                .list_scale_options(&display)
                .expect("scale options"),
            vec![1.0, 1.25, 1.5]
        );
    }

    #[test]
    fn binds_touch_to_display() {
        let platform = MockPlatform::default();
        let display = platform.list_displays().expect("displays")[0].id.clone();
        let device = platform.list_touch().expect("touch")[0].id.clone();

        platform.bind_touch(&device, &display).expect("bind");
        let touch = platform.list_touch().expect("touch");
        assert_eq!(touch[0].bound_display.as_ref(), Some(&display));
    }

    #[test]
    fn injected_failure_is_consumed_once() {
        let platform = MockPlatform::default();
        let display = platform.list_displays().expect("displays")[0].id.clone();
        platform.fail_next_write();
        assert!(platform.set_rotation(&display, Rotation::R90).is_err());
        assert!(platform.set_rotation(&display, Rotation::R90).is_ok());
    }
}
