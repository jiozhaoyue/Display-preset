# Itm tv 工作区

"ltm tv" 触控副屏的绑定与维护工具集:

- **`touchbind/`** — Rust 原生托盘应用(主项目,已公开发布):
  **<https://github.com/jiozhaoyue/touchbind>**
  触控设备→显示器绑定/解绑、屏幕方向管理与方向记忆、触控档案自动修复、
  场景档案、配置导入导出、深色中文 GUI + 系统托盘 + CLI、三平台 CI 与安装包;
  v0.2 起同时是全面多显示器管理工具:分辨率/刷新率/缩放/排列/主屏/自定义命名
  (15 秒黑屏保护、布局图拖拽、多全局热键、窗口置顶)。
  见 [`touchbind/README.md`](touchbind/README.md)。
- **`TouchBind-TV.ps1` / `TouchTV-Binding.json`** — 历史原型(仅本工作区留存,不进公开仓库)。
  v0.2 起应用已移除对其的依赖与兼容代码;如需迁移旧数据可手工把其中
  触控→显示器的对应关系补进 TouchBind 的配置/场景档案。

快速开始(开发):

```bash
cd touchbind
cargo build --release
./target/release/touchbind.exe        # GUI(自动请求管理员)
./target/release/touchbind.exe --check  # 脚本用只读校验
```
