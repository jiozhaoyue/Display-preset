# Logging Guidelines

## 级别

- `info!`：成功的写操作、预设应用、自动修复。
- `warn!`：可恢复的平台差异（命令缺失、热键被占用、触控 pending）。
- `error!`：需要用户处理的失败（权限、回滚失败）。
- `debug!`：解析细节；默认不输出。

## 规则

- 日志消息用中文，便于用户直接阅读。
- 不记录密码、token、完整设备序列号以外的隐私。
- 外部命令失败时记录命令名、退出码、stderr 摘要；不要记录整段 stdout。
- worker 通过 `Event::Log` 把用户可见日志发给 UI；同时 `log::info!` 落 stderr。
- 当前使用 `env_logger`；文件日志尚未实现，新增时放在 `store` 配置目录。
- 不要在 UI 线程做阻塞日志 IO。
