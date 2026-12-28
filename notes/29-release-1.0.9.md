# 2026-12-28：v1.0.9 发布记录

> 匿名化记录；不包含 token、学号、姓名等个人信息。

- 修复 `HTTP 901`：把 jwglxt 的 901 识别为会话失效，自动重建会话后重试
  （Android + 桌面端，详见 `28-http-901-session-retry.md`）。
- Android 版本：`1.0.8`（10008）→ `1.0.9`（10009）。
- 桌面端版本：`1.0.4` → `1.0.5`。
- README 下载文件名示例与 Release workflow 默认 tag 更新为 `v1.0.9`。
- 验证：Android `tools/build_app.sh`、桌面端 `cargo test` / `cargo build` 通过。
- 推送 `main` 和 tag `v1.0.9` 触发 GitHub Actions 构建并发布。
- Release 已生成：<https://github.com/SavingPot/OhMyFuStarTimetable/releases/tag/v1.0.9>，
  含 Android APK、Linux `.deb` / `.rpm` / `.AppImage`。
