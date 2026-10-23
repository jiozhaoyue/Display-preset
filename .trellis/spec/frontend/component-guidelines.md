# Component Guidelines

## 优先使用标准控件

从 `std-widgets.slint` 导入：

`Button`、`CheckBox`、`ComboBox`、`LineEdit`、`ScrollView`、`TabWidget`。

- 不要自研按钮/下拉/列表/对话框。
- 下拉用 `ComboBox`；注意 `selected` 回调参数是 **字符串**，不是索引。
- 页签用 `TabWidget` + `Tab { title: ... }`。
- 列表用 `ScrollView` + `VerticalLayout` + `for`，保持可读性。

## 唯一允许的自绘

`LayoutCanvas`：按显示器真实坐标绘制矩形并支持拖拽。
拖拽结束发出 `moved(index, x, y)`，由 Rust 组装完整布局后交给 worker。

## 状态徽标

- 触控状态：`未绑定` / `已绑定` / `待生效` / `不支持`。
- 只读项显示能力说明，不要给可点击但必然失败的控件。
- 颜色：主色 `#2f6feb`，卡片 `#1d222a`，背景 `#14171c`，次要文字 `#98a2b3`。
