# GitHub Actions 自动 Release 记录

> 日期：2026-12-28
> 说明：匿名化记录；不包含 token、学号、姓名等个人信息。

## 问题

- 桌面端源码在 `desktop/`，但 `tauri.conf.json` 的 `bundle.active=false`，且 Release 只手动上传了 Android APK。
- 桌面端目前按 Linux 桌面环境编写（`.desktop`、`~/.config/autostart`、Wayland `app_id`），暂不适配 Windows/macOS。
- `desktop/ohmyfustar.desktop` 模板里仍残留本机绝对路径。

## 方案

- 开启 Tauri bundle，Linux 产出 `.deb`、`.rpm` 与 `.AppImage`。
- 新增 `.github/workflows/release.yml`：
  - tag push `v*` 或 `workflow_dispatch` 触发；
  - Android job 检出 Timetable + 同级 Auth，构建 APK；
  - Desktop job 在 `ubuntu-22.04` 安装 Tauri 依赖（含 `rpm`）并构建 Linux 安装包；
  - Release job 汇总产物并上传到对应 Release，`workflow_dispatch` 可补传已有 tag。
- 桌面端 `.desktop` 模板去除硬编码路径，构建脚本同时替换 `Exec` 与 `Icon`。
- 用 `workflow_dispatch` 对 `v1.0.8` 补传 Linux 桌面端产物（含 rpm）并刷新 APK 附件。
