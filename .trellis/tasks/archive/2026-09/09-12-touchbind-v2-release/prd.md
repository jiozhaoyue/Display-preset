# PRD — TouchBind v0.2:发布就绪(导入导出/档案/测试/重构/打包/CI/GitHub)

基线:touchbind/ 已交付 v0.1 功能(PRD 见 archive/2026-09/09-12-touchbind-tray-app)。本阶段把项目变成可公开发布的仓库。

## 需求

### N1 去包袱(用户明确要求)
- **删除 PS1 时代兼容**:移除 `TouchTV-Binding.json` 导入代码(probe_legacy/import_legacy_file/merge_touch_prefs 的 legacy 部分、相关单测、main.rs 自动导入、GUI"导入旧档案"入口)。触控档案(touch_prefs)机制本身保留,只从自家 config.json 读取。
- 工作区根的 `TouchBind-TV.ps1`/`TouchTV-Binding.json` 不进 GitHub 仓库(仓库根 = touchbind/)。

### N2 应用数据导入导出 + 一键迁移
- 自有版本化格式:`touchbind-export-v1.json`(字段:version、app、exported_at、settings 全量含 orientation_prefs/touch_prefs/profiles)。
- GUI:设置区 [导出配置](rfd 保存对话框) / [导入配置](打开对话框;校验 version,成功后热生效:重载设置→保存→触发 Repair 应用触控档案+恢复方向)。
- CLI:`touchbind --export <file>` / `touchbind --import <file>`(导入后立即应用并输出结果;exit code 0/1)。→ 新机器一键迁移 = 一条命令或一次点击。

### N3 新增功能
- **场景档案(Profiles)**:把当前 方向记忆+触控档案 存成命名场景;应用场景 = 载入两组 prefs → 恢复各显示器记忆方向 → 触发修复;GUI 管理(保存/应用/删除)+ 托盘子菜单;存于 config.json。
- CLI `--json`:`--list --json` / `--check --json` 输出机器可读 JSON(测试/脚本友好)。
- 配置写入安全:config.json 保存时轮换 .bak 备份,损坏时自动回退。

### N4 自动化测试(cargo test,全纯逻辑、无硬件依赖)
- platform/common.rs(新,纯逻辑):接口路径解析(显示器路径→EDID 段、HID 路径→VID/PID)、Digimon 值名/数据格式化、路径规范化比较、横竖屏几何换算。全面单测。
- store:roundtrip、导出格式 version 校验、.bak 回退、profiles CRUD。
- state:topology_signature、compute_issues 各场景、command_from_menu_id、方向标注(竖屏面板 0/90/180/270)。
- repair:用 MockPlatform 覆盖——设备换实例(重写)、绑定正确(守卫跳过,不重启设备)、错绑(重写)、设备离线(告警不崩溃)。
- platform/mock.rs(新):内存实现的 Platform trait,供 repair/state 测试复用。
- 目标 ≥ 20 个测试,`cargo test` 全绿;`cargo clippy --all-targets -D warnings` 零告警;`cargo fmt --check` 通过。

### N5 代码健壮/解耦/复用
- FFI 层(platform/windows.rs)只留薄封装;可测逻辑全部下沉 platform/common.rs 与 store/state。
- MockPlatform 与真实平台共用 repair/state 代码路径(复用证明)。
- main/cli/app 不再直接碰注册表/FFI,全部经 Platform trait。

### N6 GitHub 公有仓库
- 仓库:`github.com/jiozhaoyue/touchbind`(名字可用性已验证),仓库根 = touchbind/。
- 清理:.zcode/(会话钩子副本)不提交;确保无 PS1/旧档案文件。
- README 重写(面向公众):简介+截图、功能、下载(Releases)、构建、CLI、平台矩阵、FAQ(管理员权限/竖屏面板/触控方向跟随)、License。
- LICENSE:MIT(版权行 jiozhaoyue)。
- 提交并推送;main 分支。

### N7 打包(Release 产物)
- Windows 便携 zip:`TouchBind-v{ver}-windows-x86_64.zip`(exe + README)。
- Windows 安装版:Inno Setup(`packaging/windows/touchbind.iss`,CI 用 choco 装 innosetup 编译;桌面/开始菜单快捷方式)。
- exe 嵌入图标:build.rs + winresource(assets/touchbind.ico 由 tools/gen_icon.py 生成;失败容忍降级,不阻塞构建)。
- Linux:AppImage(`packaging/linux/appimage.sh`,CI ubuntu 装打包依赖;.desktop + 图标装进 AppDir)+ tar.gz 便携。
- macOS:`.app` bundle 打包脚本(`packaging/macos/make-app.sh`)+ zip(未签名,README 注明 Gatekeeper 右键打开)。
- 全部产物挂 GitHub Release(tag v* 触发)。

### N8 跨平台 CI
- `.github/workflows/ci.yml`:三 OS 矩阵(windows-latest / ubuntu-22.04 / macos-latest)跑 fmt --check、clippy -D warnings、build、test;Ubuntu 装 egui/tray-icon 所需系统库;cargo 缓存。
- `.github/workflows/release.yml`:tag v* → 三平台构建 + 打包 + softprops/action-gh-release 上传产物。
- push 后首跑必须修到绿(迭代修 workflow 是预期工作)。

## 验收标准
1. PS1 兼容代码 0 残留(grep 无 import_legacy/probe_legacy)。
2. `cargo build --release`/`cargo test`/`clippy -D warnings`/`fmt --check` 全绿,测试 ≥ 20。
3. 导出→删配置→导入 回环实机通过(config.json 内容恢复,--check 正常)。
4. 场景档案 保存/应用/删除 实机可用(至少 CLI 或 GUI 之一验证 + 单测覆盖)。
5. github.com/jiozhaoyue/touchbind 公开可访问,代码已推送。
6. CI 三平台绿(链接 run)。
7. tag 推送后 Release 产物齐全(zip / setup.exe / AppImage / mac zip)。
