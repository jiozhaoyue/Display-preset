# PRD — 修复 Win11 托盘图标不可见

## 现象
安装版装完启动后,进程在运行(再次双击弹"已在运行"),但任务栏找不到托盘图标。

## 根因(已核实,基于 tray-icon 0.24.2 源码)
1. **创建失败被静默吞掉**:`Shell_NotifyIconW(NIM_ADD)` 失败时 crate 不报错(注释:等 TaskbarCreated 重挂)。若应用比 explorer 先启动(登录自启竞态),TaskbarCreated 广播已错过 → 图标永远缺失,`build()` 仍返回 Ok。
2. **set_visible 救不回**:它只是 NIM_MODIFY(NIS_HIDDEN),不重新 NIM_ADD。
3. **Win11 默认把新图标收进溢出区**,无公开 API 强制显示,需要用户引导。
4. 我们当前 build() 失败只写日志继续跑,用户侧完全不可见。

## 修复方案
- **F1 自愈重挂**:托盘线程 watchdog 用 `tray.rect()`(Shell_NotifyIconGetRect)探测图标是否注册;缺失时向托盘窗口 `PostMessageW(RegisterWindowMessageW("TaskbarCreated"))` 触发 crate 的 remove+register 路径(真 NIM_ADD)。前 60s 每 2s 重试,之后每 30s;成功记日志。
- **F2 可见性兜底**:`UiState.tray_missing` 状态;重试多次仍失败 → GUI 横幅(含 Win11 溢出区手动指引)+ 日志;build() 失败同样置位。
- **F3 单实例改为"唤起面板"**:第二个实例通过命名事件(NULL DACL,跨完整性级别)唤醒第一个实例显示面板并静默退出;事件不可用时回退 MessageBox,文案含溢出区指引。
- **F4 文档**:README FAQ 增加 Win11 溢出区说明(任务栏设置→其他系统托盘图标;或从溢出菜单拖出)。
- 版本 0.1.0 → 0.1.1;CI 绿后 tag v0.1.1 发布。

## 验收
1. 实机启动(提权+非提权),日志出现"托盘图标已注册/探测成功"证明 rect() 探测通过;任务栏角落截图可见图标。
2. 模拟竞态无法直接造,但代码路径:build 后即使 NIM_ADD 失败,watchdog 也会重挂(单测覆盖 watchdog 决策逻辑的纯函数部分)。
3. 第二个实例启动 → 第一个实例面板弹出,无对话框;`--check` 不受影响;31+ 测试全绿;clippy/fmt 干净。
4. CI 三平台绿,Release v0.1.1 产物齐全。
