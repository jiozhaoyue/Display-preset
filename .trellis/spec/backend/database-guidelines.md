# Data & Persistence

本项目**没有数据库**。持久化只有 JSON 文件。

## 配置目录

`directories::BaseDirs::config_dir()/display-rig/`

- Windows：`%APPDATA%\display-rig\`
- Linux：`$XDG_CONFIG_HOME/display-rig/`（通常 `~/.config/display-rig/`）

## 文件

- `config.json`：`auto_repair`、`autostart`。
- `presets.json`：`[{ "schema": "display-preset/v1", ... }]`。
- 写入规则：临时文件 → 轮换 `.json.bak` → `rename`。
- 读取规则：主文件损坏时回退 `.bak`，仍失败则返回错误。

## 预设 schema

- 版本：`display-preset/v1`。
- 显示器匹配优先级：EDID 三元组 → 接口路径 → connector。
- 未知字段保留（`extra`），保证向前兼容。
- 触摸目标按 `vendor_id/product_id/name` 匹配；不要存临时 event 编号。

## 规则

- 不直接手改用户配置；所有写入走 `Store`。
- 预设名称不可为空；同名保存覆盖。
- 导入时合并同名预设，不静默丢弃。
