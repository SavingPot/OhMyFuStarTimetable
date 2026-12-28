# 2026-12-28：HTTP 901 不是 token 失效，是 jwglxt 会话过期

## 现象

- 用户反馈客户端出现 `HTTP 901`，怀疑工作台 token 这么快就失效了。

## 排查

- `work/token-probe.log` 显示官方 personToken 在 17:00、17:09 探测仍是
  `ok 200`（15:40、16:30 各出现过一次 `expired`，50 分钟后恢复，属于偶发抖动）。
- 用当前工作台 URL 重新打开会话后，POST 课表接口返回 200，课表 JSON 正常。
- 直接向 `jwglxt` 课表 POST 接口发请求：
  - 不带 cookie：返回 **HTTP 901**，空 body；
  - 带失效/伪造 `JSESSIONID`：返回 **HTTP 901**，空 body；
  - 新建有效会话：返回 200。
- 结论：`HTTP 901` 是教务系统对“未认证/过期 jwglxt 会话”的非标准状态码，
  不是工作台 token 失效。客户端把非成功状态码统一当成普通错误，没有清 cookie
  重新换票，应用就把原始 `HTTP 901` 直接显示给用户了。

## 代码位置

- Android `TimetableRepository.kt`
  - `query()`：`!response.isSuccessful` 直接抛 `IOException("HTTP ${code}")`，
    只有 401/403/404/登录页才抛 `TokenExpiredException`，901 因此不会触发
    `queryWithRetry` 重新 `openSession`；
  - `openSession()`：非成功状态码同样只认 401/403/404/登录页。
- 桌面端 `desktop/src-tauri/src/main.rs`
  - `query()`：`!status.is_success()` 一律返回 `QueryError::Other("HTTP ...")`，
    901 不会进入 `QueryError::Expired` 的重新换票分支；
  - `fetch_with_cookies()`：过期状态码集合缺 901。

## 修复

- 把 901 加入“会话失效”状态码集合，触发清理 cookie / 重建会话后重试：
  - Android：`query()` 与 `openSession()` 遇到 901 抛 `TokenExpiredException`；
  - 桌面：新增 `is_session_expired_status()`（401/403/404/901）用于
    `query()` 与 `fetch_with_cookies()`；
  - 桌面补充对应单测。
- 仅当重建会话后仍失败时，才按原有逻辑提示 token 失效/使用缓存。

## 验证

- 复现：对 jwglxt 课表 POST 依次带「无 cookie」「伪造 JSESSIONID」「新换票会话」，
  前两者均返回 HTTP 901 空 body，后者返回 200 + 课表 JSON。
- 桌面端：`cargo test` 8/8 通过（含新增 `http_901_counts_as_expired_session`）；
  `cargo build` 成功，已重启托盘进程使用新二进制。
- Android：`tools/build_app.sh` 构建成功，产物 `out/ohmyfustar-debug.apk`。
- 当前没有连接手机，APK 尚未真机安装验证；下次连接后可 `tools/build_app.sh --install`。
