//! 触控绑定状态机与自动修复计划。
//!
//! 关键约束:**绑定正确时绝不重放**。周期性重放会重启 HID 设备并造成断连;
//! 只有明确不一致(或从未绑定且有目标)时才产生修复动作。

use crate::core::identity::{match_quality, MatchQuality};
use crate::core::model::{DisplayId, TouchDevice, TouchDeviceId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingStatus {
    /// 绑定目标与期望一致。
    BoundOk,
    /// 装置刚重启/映射尚未刷新;等待下一轮,不立即重放。
    PendingVerify,
    /// 当前绑定与期望不一致。
    Mismatch,
    /// 没有任何绑定。
    Unbound,
    /// 平台不支持触控绑定。
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepairAction {
    Bind {
        device: TouchDeviceId,
        display: DisplayId,
    },
}

pub fn status(
    device: &TouchDevice,
    expected: Option<&DisplayId>,
    supported: bool,
) -> BindingStatus {
    if !supported {
        return BindingStatus::Unsupported;
    }

    match (expected, device.bound_display.as_ref()) {
        (None, None) => BindingStatus::Unbound,
        // 有绑定但没有期望目标:用户/预设未声明该设备,不做自动修复。
        (None, Some(_)) => BindingStatus::Mismatch,
        (Some(_), None) if device.pending_verify => BindingStatus::PendingVerify,
        (Some(_), None) => BindingStatus::Unbound,
        (Some(expected), Some(bound)) => {
            if match_quality(expected, bound) == MatchQuality::None {
                BindingStatus::Mismatch
            } else {
                BindingStatus::BoundOk
            }
        }
    }
}

/// 根据期望映射生成修复动作。
///
/// `PendingVerify` 不产生动作:设备可能仍在重启,立即重放会形成断连循环。
pub fn plan_repairs(
    devices: &[TouchDevice],
    expected: &[(TouchDeviceId, DisplayId)],
    supported: bool,
) -> Vec<RepairAction> {
    if !supported {
        return Vec::new();
    }

    devices
        .iter()
        .filter_map(|device| {
            let target = expected
                .iter()
                .find(|(id, _)| id == &device.id)
                .map(|(_, display)| display);

            match status(device, target, supported) {
                BindingStatus::Mismatch | BindingStatus::Unbound => {
                    target.map(|display| RepairAction::Bind {
                        device: device.id.clone(),
                        display: display.clone(),
                    })
                }
                BindingStatus::BoundOk
                | BindingStatus::PendingVerify
                | BindingStatus::Unsupported => None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::TouchDeviceId;

    fn display(connector: &str) -> DisplayId {
        DisplayId {
            connector: connector.into(),
            edid_vendor: Some("DEL".into()),
            edid_product: Some(format!("PANEL-{connector}")),
            edid_serial: Some(format!("SERIAL-{connector}")),
            interface_path: None,
        }
    }

    fn device(bound: Option<DisplayId>) -> TouchDevice {
        TouchDevice {
            id: TouchDeviceId {
                vendor_id: "04f3".into(),
                product_id: "2d4a".into(),
                name: "ELAN Touchscreen".into(),
                path: Some("xinput:15".into()),
            },
            bound_display: bound,
            pending_verify: false,
        }
    }

    #[test]
    fn bound_ok_has_no_repair_action() {
        let target = display("HDMI-1");
        let devices = vec![device(Some(target.clone()))];
        let repairs = plan_repairs(&devices, &[(devices[0].id.clone(), target)], true);
        assert!(repairs.is_empty(), "绑定正确时不得重放");
    }

    #[test]
    fn mismatch_and_unbound_are_repaired() {
        let target = display("HDMI-1");
        let mismatched = device(Some(display("DP-1")));
        let unbound = device(None);

        let devices = [mismatched.clone(), unbound.clone()];
        let repairs = plan_repairs(
            &devices,
            &[
                (devices[0].id.clone(), target.clone()),
                (devices[1].id.clone(), target),
            ],
            true,
        );
        assert_eq!(repairs.len(), 2);
        assert!(matches!(repairs[0], RepairAction::Bind { .. }));
    }

    #[test]
    fn pending_verify_is_not_replayed() {
        let target = display("HDMI-1");
        let mut pending = device(None);
        pending.pending_verify = true;
        let devices = [pending];
        let repairs = plan_repairs(&devices, &[(devices[0].id.clone(), target)], true);
        assert!(repairs.is_empty(), "设备可能仍在重启,不应立即重放");
    }

    #[test]
    fn unsupported_platform_has_no_actions() {
        let target = display("HDMI-1");
        let unbound = device(None);
        let devices = [unbound];
        let repairs = plan_repairs(&devices, &[(devices[0].id.clone(), target)], false);
        assert!(repairs.is_empty());
    }
}
