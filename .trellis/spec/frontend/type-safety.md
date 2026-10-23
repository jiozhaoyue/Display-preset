# Type Safety

## Slint struct ↔ Rust

- 在 `ui/main.slint` 用 `export struct` 定义行模型：
  `DisplayRow`、`TouchRow`、`PresetRow`、`LogRow`。
- Rust 侧通过 `slint::include_modules!()` 获得同名生成类型。
- 字段命名：`.slint` 用 kebab-case，Rust 用 snake_case（`selected-mode` ↔ `selected_mode`）。
- `[string]` 字段在 Rust 是 `ModelRc<SharedString>`；用 `ModelRc::new(VecModel::from(vec))`。
- 列表属性 setter 接受 `ModelRc<Row>`；不要传 `Vec<Row>`。

## 边界

- 平台返回 `Result`；UI 不在平台失败时 panic。
- 字符串用 `SharedString`/`String`，避免在 Slint 里做复杂解析。
- 数值：模式刷新率在 Slint 显示时取整；Rust 保留 `f32`。
- 可选目标用 `-1` 表示“未选择”（ComboBox current-index）；不要用 0 冒充。

## 禁止

- `unwrap()` 用户输入、JSON、D-Bus/命令输出。
- 在 `.slint` 里存平台对象或路径。
