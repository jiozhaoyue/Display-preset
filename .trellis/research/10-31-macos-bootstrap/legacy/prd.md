# macOS 引导:编译通过+只读降级

> 父任务:`.trellis/tasks/10-23-multiplatform-rewrite`(Display Rig 多平台重构)。
> 排序约束:在父任务 M12(轻量化)合入后启动,共享 Cargo 依赖裁剪基础,避免依赖特性冲突返工。

## Goal

保证 Display Rig 在 macOS 上**可编译、可启动、如实降级**:不做任何显示/触控写操作,能力矩阵全部如实呈现;CI 增加 macOS 构建门。这是 PRD 开放问题的已决策结论(2026-10-31):v1.1 先落地"编译通过 + 只读",完整 macOS 显示管理仍不在范围。

## Requirements

- **R1 编译门**:macOS 上 `cargo build --release` 与 `cargo test` 成功;Windows/Linux 专属依赖全部 `cfg(target_os = ...)` 门控,不拖入 macOS 编译。
- **R2 运行时如实降级**:`Platform` 实现落 `unsupported` 语义——能力矩阵除可通用只读探测外全部 `Unsupported`;每个写操作返回结构化错误(退出码 3),**不得出现假功能或 panic**。
- **R3 UI 如实**:macOS 上 UI 能力摘要与各面板按 `Access::Unsupported` 禁用并说明;托盘/热键/自启不支持项明确提示,不崩溃。
- **R4 CI 门**:GitHub Actions 增加 `macos-latest` job:fmt/clippy/test/build;不发布 dmg/安装产物(可发 tar.gz 或不发,由实现定并在 docs 注明)。
- **R5 体积守恒**:macOS 引导不得使 Windows/Linux 产物退化;R15 预算持续成立。

## 非目标

- macOS 显示模式/旋转/缩放/主屏/排列写操作(CoreGraphics 集成留待后续决策)。
- macOS 触控绑定。
- macOS 全局热键、开机自启、单实例的完整实现(允许如实 Unsupported;单实例若已由跨平台机制覆盖则顺手保留)。

## Acceptance Criteria

- [ ] GitHub Actions `macos-latest` 构建绿(build + test),Windows/Linux CI 不回退
  ——job 已配置于 `.github/workflows/ci.yml`(fmt/clippy/test/build + CLI 冒烟 + 未签名 tar.gz);本地无远程仓,真跑待推送后确认。
- [ ] macOS 产物(或 CI runner 内)`--version`、`--capabilities --json` 正常输出,能力矩阵如实,退出码符合 `docs/cli.md`
  ——能力矩阵与退出码 3 语义已由 `platform/unsupported.rs` 单测钉住(全平台编译运行);runner 冒烟已列入 CI,待推送验证。
- [ ] UI 在 macOS 启动不 panic,只读项与不支持项按能力矩阵呈现
  ——UI 控件已全部按能力矩阵禁用(含设置页自启/自动修复复选框、热键提示);无 macOS 真机,启动冒烟待 CI/真机确认。
- [x] `docs/known-limitations.md` 增补 macOS 条目(能做什么/不能做什么)
- [x] Windows 与 Linux 的 fmt/clippy/test 保持全绿(回归门)
  ——2026-10-31:Windows 73 unit + 4 integration 全绿;WSL Linux fmt/clippy/test 全绿(58 unit + 4 integration);`cargo check --target aarch64-apple-darwin` 通过。

## 约束

- Rust stable;Slint 1.18.x 与父任务一致;不新增 Web 依赖(R15/非 Web 红线继续有效)。
- 无 macOS 真机时,以 CI runner 冒烟(`--version`/`--capabilities --json`)为最低验收,真机项记入 `docs/known-limitations.md`。
