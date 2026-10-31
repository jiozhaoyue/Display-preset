# Desktop (Rust 原生应用) 开发规范

> 本层规范来自 touchbind 及其后续任务的可执行契约沉淀。

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Display APIs](./display-apis.md) | Windows 显示能力 FFI 契约:模式/排列/主屏/缩放(含未公开 CCD DPI 调用) | Active |
| [App Contracts](./app-contracts.md) | 配置向后兼容、命令通道三处闭环、全局热键线程契约 | Active |
| [Footprint](./footprint.md) | R15 体积/内存预算、release profile 与 Slint/rfd 特性契约、渲染器 A/B 结论 | Active |

## 速查(写代码前想一遍)

- 给 `Settings` 加字段 → `#[serde(default)]` + normalize 兜底 + 兼容测试(store.rs 契约)。
- 加 `Command` → 枚举 + dispatch + 入口 + 菜单 id 编码三处闭环(state.rs 契约)。
- 落地平台功能 → 同步 `Platform::capabilities()` 能力位,不留占位 `Unsupported`;自动修复走 `RepairAuto` 并受 `config.auto_repair` 门控。
- 加平台分支/交叉编译 → 生产路由禁止回退 MockPlatform,未知平台走 `UnsupportedPlatform`(app-contracts.md Scenario 5);build.rs 双层门控。
- 动 Windows FFI → 只进 platform/windows.rs,先读 display-apis.md 的红线(set_mode 不得丢旋转、DPI 读法、缩放 FFI 结构)。
- 输出显示器标识 → 友好名为主,gdi 次要。
- 动 Cargo profile / Slint / rfd 特性 → 先读 footprint.md 契约;体积数字变更统一记 `docs/footprint.md`,预算未达标如实报告。
