# 仓库拆分记录（Timetable）

> 日期：2026-12-28
> 说明：匿名化记录；不包含 token、学号、姓名等个人信息。

## 结果

- 原根目录拆分为并列仓库：`Auth/`、`Timetable/`、`Checkin/`，外层 `OhMyFuStar/` 只作为共享工作目录（`tools/`、`work/`、`out/` 不进入仓库）。
- `Timetable/` 包含 `app/`（Android 课表）与 `desktop/`（Tauri 桌面端）。
- 桌面端读取共享 `work/` 的默认路径改为从 `CARGO_MANIFEST_DIR` 向上定位工作目录，仍支持 `OHMYFUSTAR_DIR` 覆盖。
- Gradle 通过 `includeBuild("../Auth")` 使用共享登录库，依赖坐标 `dev.ohmyfustar:auth:1.0.0`。

## 验证

- `Auth`：`testDebugUnitTest assembleDebug` 通过。
- `Timetable`：`tools/build_app.sh` 构建成功，产物 `../out/ohmyfustar-debug.apk`。
- 桌面端：`cargo test` 7/7 通过（含路径调整后的编译）。
- `includeBuild` 组合构建通过；PII 扫描无命中。

## 历史

- 新仓库使用干净历史，不包含旧根仓库的提交历史，因此不携带旧的本地客户端内容。
