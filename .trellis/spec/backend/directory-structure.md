# Directory Structure

## 模块边界

```
src/
  main.rs         入口:CLI 分流、单实例、Slint 事件循环
  cli.rs          参数解析、JSON 输出、退出码
  app.rs          AppService:命令/事件通道、worker、预设应用、回滚计划
  core/           纯领域逻辑(无 FFI、无子进程)
    model.rs      Display/Touch/Mode/Rotation/DisplayTarget
    identity.rs   EDID/接口路径/connector 匹配
    capability.rs Access + Capabilities
    plan.rs       Snapshot → Apply → Verify → Rollback
    preset.rs     display-preset/v1
    touch.rs      绑定状态机 + 修复计划
    error.rs      CoreError + 退出码
  platform/       平台抽象与后端
    mod.rs        Platform trait、run_command、单实例包装
    common.rs     跨平台纯工具(路径/Digimon/EDID)
    mock.rs       测试平台
    windows.rs    CCD/GDI + Digimon
    windows_runtime.rs 单实例/提权
    linux/
      mod.rs      会话探测
      x11.rs      xrandr/xinput
      kde.rs      kscreen-doctor + KWin D-Bus
      gnome.rs    Mutter DisplayConfig + GSettings
      sway.rs     swaymsg
      hyprland.rs hyprctl
      *_parse.rs  纯解析器(可在 Windows 单测)
  ui/             Slint 视图模型、事件泵、回调
  store.rs        config.json / presets.json
  watcher.rs      2 秒轮询拓扑签名
  autostart.rs    计划任务 / XDG autostart
  hotkeys.rs      Windows RegisterHotKey
ui/main.slint     UI 与内联组件
```

## 放置规则

- 新增平台 → `src/platform/<os>/<desktop>.rs`，实现 `Platform`，不要改 `core/`。
- 新增纯解析 → `platform/<os>/<name>_parse.rs`，不引用 `std::process`。
- 新增用户可见文案 → 中文；错误文案要可操作。
- `legacy/` 只读，不得修改。
