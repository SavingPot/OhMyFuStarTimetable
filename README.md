# OhMyFuStar Timetable

福Star（福建师范大学）个人课表的 Android 客户端与桌面端。

- Android：Kotlin + Jetpack Compose，支持课表周/日视图、桌面小组件和课前提醒
- 桌面端：Tauri 2 + Rust，原生窗口 + 本地 Web UI，支持托盘常驻
- 共享登录库：[OhMyFuStarAuth](https://github.com/SavingPot/OhMyFuStarAuth)
- 最新发布：[Releases](https://github.com/SavingPot/OhMyFuStarTimetable/releases)

> 本项目仅用于导出**本人账号**的课表数据，与福建师范大学、福Star 官方无关。使用前请确认符合学校的信息系统使用规定。

## 功能特性

### Android 客户端

- 周视图 / 今日课程，支持上周、下周和跨周切换
- 点「第 N 周」快速选周；点日期标题进入当天课程列表
- 学期自动识别，也可在设置中手动指定 `xnm` / `xqm`
- 离线缓存与下一周预取，冷启动不联网即可显示
- 桌面小组件：显示今日全部课程，系统每 30 分钟自动更新
- 下一节课常驻通知：显示课程、时间、地点和倒计时
- 课前提醒：默认提前 45 / 23 分钟，可配置
- 深色模式，Android 12+ 跟随系统动态取色
- 登录方式：共享码、官方 SSO、Shizuku 一键抓取官方 token

### 桌面端

- 与手机端一致的周视图、今日课程、切周、学期识别和会话复用
- 托盘常驻、课前提醒、开机自启
- 快捷键：`←` / `→` 或 `H` / `L` 切周，`Tab` 切换周视图/今日，`T` 回到今天
- 支持导入 `work/` 中的换票 URL，也支持显示/扫描共享码和官方 SSO 登录
- 跟随系统深浅色主题

## 目录结构

```text
Timetable/
├── app/                 # Android 应用（Gradle 模块 :app）
├── desktop/             # 桌面端（Tauri + Rust）
├── tools/               # 构建、抓包、token 探测与导出脚本
├── notes/               # 侦察报告、调试记录
├── CODE_MAP.md          # 福Star H5 / 教务接口与客户端映射
├── build.gradle.kts
└── settings.gradle.kts  # includeBuild("../Auth") + include(":app")
```

构建依赖同级目录的共享登录库：

```text
<workspace>/
├── Auth/                # https://github.com/SavingPot/OhMyFuStarAuth
└── Timetable/           # 本仓库
```

本文命令默认在 `Timetable/` 仓库根目录执行。临时文件用 `$WORK` 表示：

- 与 `Auth/` 并列在同一工作区时：`WORK=../work`
- 独立克隆本仓库时：`WORK=work`

`tools/*.py` 会自动优先使用同级的 `../work`（若存在），否则使用仓库内的 `work/`；`work/`、`out/`、`sources/` 均已被 `.gitignore` 忽略。

## 安装与构建

### 下载 Release

从 [Releases](https://github.com/SavingPot/OhMyFuStarTimetable/releases) 下载对应平台的产物：

```text
OhMyFuStarTimetable-v1.0.9-debug.apk      # Android
OhMyFuStarDesktop-v1.0.9-amd64.deb        # Linux 桌面端（Debian/Ubuntu）
OhMyFuStarDesktop-v1.0.9-x86_64.rpm       # Linux 桌面端（Fedora/RHEL/openSUSE）
OhMyFuStarDesktop-v1.0.9-amd64.AppImage   # Linux 桌面端（通用）
```

- Android 包名：`dev.ohmyfustar.app`，最低 Android 8.0（API 26）
- 桌面端目前面向 Linux x86_64，依赖 WebKitGTK；Windows/macOS 暂未适配
- APK 目前只有 debug 签名；升级安装需使用相同签名版本
- 使用时需要设备处于校园网或已连接学校 VPN

Release 由 [`.github/workflows/release.yml`](.github/workflows/release.yml) 自动构建：推送 `v*` tag 触发，也可以在 Actions 中手动运行 `workflow_dispatch` 并指定 tag 增量更新已有 Release。

### 从源码构建 Android

前置条件：

- JDK 17
- Android SDK 35（platforms;android-35、build-tools;35.0.0）
- Gradle 8.9+
- 同级目录存在 `Auth/`：

```bash
git clone https://github.com/SavingPot/OhMyFuStarAuth.git ../Auth
```

构建与安装：

```bash
# 构建 debug APK
tools/build_app.sh

# 构建、安装到已连接手机并启动
tools/build_app.sh --install
```

产物默认输出到外层的 `../out/ohmyfustar-debug.apk`。

脚本会优先使用外层共享工具链目录 `../tools/`（JDK、Android SDK、Gradle）；没有时使用环境变量 `JAVA_HOME`、`ANDROID_HOME` 和 `PATH` 中的 `gradle`。

### 从源码构建桌面端

需要 Rust 工具链和 Tauri 在 Linux 上的系统依赖（如 WebKitGTK）。

```bash
# debug 构建，并刷新桌面菜单入口
desktop/build.sh

# release 构建
desktop/build.sh --release
```

运行：

```bash
desktop/src-tauri/target/debug/ohmyfustar-desktop
```

桌面端默认从 `Timetable/` 的上级目录读取 `$WORK`（`work/oauth37.txt`、`work/logcat.txt`、`work/capture/`）。项目不在默认位置时可用环境变量覆盖：

```bash
OHMYFUSTAR_DIR=/path/to/OhMyFuStar desktop/src-tauri/target/debug/ohmyfustar-desktop
```

配置文件位于 `~/.config/dev.ohmyfustar.desktop/config.json`；菜单入口模板在 `desktop/ohmyfustar.desktop`。

## 登录与凭证

课表数据使用教务系统 `jwglxt` 会话获取，入口是学校工作台的 `getOauthCodeNew` URL：

```text
GET https://org.app.fjnu.edu.cn/workbench/member/app/getOauthCodeNew
    ?token=<工作台 token>&sno=...&userId=...&orgId=2001&appId=37&state=2222&redirectUri=...
```

客户端支持三种登录方式：

1. **共享码**：在电脑/手机之间通过二维码同步已有会话。
   - 二维码内容可以是工作台 URL、`https://...`，或 SSO 后的 `cookie:` / `sso:` 会话。
   - 设置 →「显示共享码」/「扫描共享码」，桌面端也可以选择手机截图识别。
2. **福Star 官方 SSO**：打开学校统一身份认证页的官方二维码，用福Star App 扫码。
   - 登录成功后客户端会拦截 `tokenKey`，换取工作台 URL 并验证。
   - `tokenKey`（`user_token_...`）实测约 2 小时失效，只适合作为短期兜底。
3. **官方 personToken（推荐）**：通过 logcat 或 Shizuku 一键抓取官方 App 打开课表时的换票 URL。
   - 工作台 token 是 UUID 形式的 `personToken`，可长期使用。
   - 换票 URL 中包含 `userId`，客户端会保留并透传。

| 凭证 | 来源 | 特点 |
|---|---|---|
| 工作台换票 URL / `personToken` | 官方 App 打开「个人课表查询」 | 长期，推荐 |
| SSO `tokenKey` | 官方 SSO 扫码 | 约 2 小时 |
| `JSESSIONID` / 统一认证 cookie | 换票或 SSO 登录后缓存 | 会话级，失效后自动续期/重试 |

### 方式一：手机 Shizuku 一键抓取

Android 课表 App 1.0.8+ 在首次导入/设置页提供「一键抓取官方 token（Shizuku）」：

1. 手机先启动 Shizuku（Android 11+ 可在本机用无线调试启动）；
2. 点击按钮，首次按提示授予 Shizuku 权限；
3. App 会自动打开官方福Star并回切本 App；如果没有自动切换，手动打开福Star →「个人课表查询」；
4. App 在 90 秒内通过 Shizuku UserService 读取 logcat，捕获 `getOauthCodeNew?...appId=37...` URL；
5. 抓取成功后自动解析 `token/sno/userId`、验证 URL、保存并刷新课表。

失败时会明确提示原因：未抓到 URL、Shizuku 未运行、Shizuku 授权被拒绝或 URL 验证失败。

### 方式二：adb logcat 抓取

不需要代理和证书：

```bash
WORK=../work   # 独立克隆时用 WORK=work
mkdir -p "$WORK"

adb logcat -c
adb logcat -v time > "$WORK/logcat.txt"
# 手机上打开官方福Star →「个人课表查询」，停留几秒

grep -o 'https://org.app.fjnu.edu.cn/workbench/member/app/getOauthCodeNew?[^ "]*' \
  "$WORK/logcat.txt" | grep 'appId=37' | tail -1 > "$WORK/oauth37.txt"

python3 tools/token_probe.py    # 应输出 ok 200
```

`$WORK/oauth37.txt` 可被桌面端「设置 → 从项目导入」直接读取，也可以导入手机端。

### 方式三：生成二维码导入手机

```bash
# 需要安装 qrcode 模块
python3 tools/make_qr.py
```

二维码默认写到 `$WORK` 对应的 `out/token-qr.png`（`../out/` 存在时优先），并尝试用系统看图器打开。手机打开课表 App 扫码或粘贴 URL 即可。

调试时也可以直接通过 Intent 把 URL 传给 App：

```bash
adb shell am start -n dev.ohmyfustar.app/.MainActivity \
  --es oauth_url "$(cat ../work/oauth37.txt)"
```

### 工具脚本与查找顺序

| 脚本 | 用途 |
|---|---|
| `tools/build_app.sh` | 构建 Android debug APK，可加 `--install` |
| `tools/install_apk.sh` | 安装 APK，自动点 vivo 的「继续安装」 |
| `tools/make_qr.py` | 把最新换票 URL 生成二维码 |
| `tools/token_probe.py` | 探测工作台 token 是否仍有效，结果追加到 `token-probe.log` |
| `tools/fetch_kb.py` | 用换票 URL / `JSESSIONID` 查询课表，导出 JSON + ICS |
| `tools/capture.py` | mitmproxy addon，保存 fjnu / systoon 流量到 `capture/` |
| `tools/recon.py` | APK 静态侦察：manifest、dex 统计、关键词扫描 |
| `tools/frida-dump.js` | 运行时侦察：WebView URL、JS bridge、OkHttp 请求 |
| `tools/dev_connect_proxy.py` | 调试用 HTTP CONNECT 代理，配合 `adb reverse` |

`tools/fetch_kb.py` 查找换票 URL 的顺序：

1. 15 分钟内仍在写入的 `$WORK/logcat.txt`（取最后一条 `appId=37`）
2. 最新的 `$WORK/capture/*.meta.json`
3. 兜底的 `$WORK/oauth37.txt`

拿到 URL 后直接换取 `JSESSIONID`，全程不接触账号密码。

## 提取课表

```bash
# 首次或 token 过期后：手机打开一次「个人课表查询」
python3 tools/fetch_kb.py --week 16
# 默认输出到 out/timetable-<xnm>-<xqm>.json 和 .ics
```

也可以显式指定输出目录和认证参数：

```bash
python3 tools/fetch_kb.py --week 16 --outdir ../out
python3 tools/fetch_kb.py --oauth-url "https://org.app.fjnu.edu.cn/..."
python3 tools/fetch_kb.py --jsessionid "3FB0..."
```

认证优先级：`--jsessionid` > `--oauth-url` / 自动查找的 `appId=37` URL > 最新抓到的 `JSESSIONID`。

### 手动探测 token 寿命

```bash
python3 tools/token_probe.py
```

输出示例：

```text
2026-12-16T15:10:00+08:00  ok      200   2104ms  jwglxt/kbcx/xskbcxMobile_cxTimeTableIndex.html
```

- `ok`：token 还可换票，退出码 `0`
- `expired`：token 失效，退出码 `2`
- `error` / `unknown`：网络或异常，退出码 `1`

结果追加到 `$WORK/token-probe.log`。每次探测都会在教务系统侧新建 `JSESSIONID`，建议低频使用；高频探测可能让 token 被算作持续活跃。

## 重新抓包

需要确认新接口、查看新 H5 页面或 token 失效时使用。

前置条件：电脑可访问 `jwglxt.fjnu.edu.cn`（校园网/VPN），手机开启 USB 调试，电脑安装 mitmproxy。

```bash
WORK=../work
mkdir -p "$WORK"

# 1) 启动抓包（首次会生成 ~/.mitmproxy 下的 CA）
mitmdump -s tools/capture.py --listen-port 8080 -w "$WORK/flows.mitm"

# 2) 另开终端：建立反向代理并设置手机代理
adb reverse tcp:8080 tcp:8080
adb shell settings put global http_proxy 127.0.0.1:8080

# 3) 导出 CA 并推到手机（DER 格式）
openssl x509 -in ~/.mitmproxy/mitmproxy-ca-cert.pem -outform DER \
  -out "$WORK/mitmproxy-ca-cert.crt"
adb push "$WORK/mitmproxy-ca-cert.crt" /sdcard/Download/

# 4) 可选：同时抓 logcat
adb logcat -c
adb logcat -v time > "$WORK/logcat.txt"
```

手机端：

1. 安装 CA 证书：设置 → 密码与安全 → 系统安全 → 加密与凭据 → 安装证书 → CA 证书；
2. 浏览器打开 `http://mitm.it` 确认代理可用；
3. 打开福Star →「个人课表查询」，停留十几秒。

回到电脑验证并提取：

```bash
grep -a 'xskbcxMobile_cxXsgrkb' "$WORK/flows.mitm" | tail
python3 tools/fetch_kb.py --week <当前周次>
```

抓包结束后务必清理，否则手机可能断网或 HTTPS 报错：

```bash
adb shell settings delete global http_proxy
adb reverse --remove-all
adb shell rm -f /sdcard/Download/mitmproxy-ca-cert.crt
```

然后在手机「用户凭据」里删除 mitmproxy 证书。

> 课表是服务端下发的 H5 微应用，不在官方 APK 内。完整的接口、字段和 H5 源码映射见 [CODE_MAP.md](CODE_MAP.md)；早期侦察与调试流程见 [notes/](notes/)。

## 排错

- **无法访问 `jwglxt`**：确认手机处于校园网或已连接学校 VPN。
- **token 过期**：重新用 Shizuku 一键抓取、adb logcat 或官方 SSO 登录；SSO `tokenKey` 只有约 2 小时寿命。
- **Android 调试时手机不在校园网**：电脑起 `python3 tools/dev_connect_proxy.py 8888`，执行 `adb reverse tcp:8888 tcp:8888`，启动调试入口时加 `--ez proxy true`。
- **SSO 登录调试**：先把 WebView 里的二维码截图，再在福Star「扫一扫 → 相册」选择该截图确认。
- **桌面端找不到 `work/`**：用 `OHMYFUSTAR_DIR` 指定包含 `work/` 的目录，或在设置里直接粘贴换票 URL。
- **桌面端提醒不触发**：关闭窗口会隐藏到托盘而非退出，托盘常驻才能继续提醒。
- **安装 APK 失败**：确认与已安装版本签名一致（目前均为 debug 签名），或先卸载旧版本再安装。

## 开发文档

- [CODE_MAP.md](CODE_MAP.md)：福Star H5、教务接口、字段解析和客户端符号映射
- [notes/01-recon.md](notes/01-recon.md)：福Star APK 静态侦察结论
- [notes/02-timetable-api.md](notes/02-timetable-api.md)：课表接口逆向记录
- [notes/17-debug-workflow.md](notes/17-debug-workflow.md)：调试、安装与代理流程
- [notes/25-repo-split.md](notes/25-repo-split.md)：仓库拆分说明
- 共享登录库 API 与 Gradle 依赖方式见 [OhMyFuStarAuth](https://github.com/SavingPot/OhMyFuStarAuth)

## 技术概要

- 官方 APK 使用梆梆加固和 LEGO 混合框架；课表是服务端下发的 H5，不在 APK 内。
- 官方 App 打开课表时构造 `getOauthCodeNew?...&appId=37...`，换取 `jwglxt` 的 `JSESSIONID`。
- 课表数据接口：`POST https://jwglxt.fjnu.edu.cn/jwglxt/kbcx/xskbcxMobile_cxXsgrkb.html`
  - 参数：`xnm`、`xqm`、`kblx=1`、`doType=app`、`zs=<周次>`
  - 课程列表位于响应 JSON 的 `kbList`
- 客户端自动识别学期、缓存整学期数据，并按第 1 周周一推算周次。
- token、cookie 等凭证不应提交或外传；`work/`、`out/` 和本地配置文件均不在版本控制内。

## License

GPL-3.0-only，完整文本见 [LICENSE](LICENSE)。

## 免责声明

- 本项目是个人学习与自用工具，与福建师范大学、systoon（福Star 开发方）及官方 App 无任何关联，也未获其授权。
- 仅用于导出本人账号的课表数据。请遵守学校的信息系统使用规定，不要用于未授权访问、批量抓取或对外提供服务。
- token、cookie 等凭证由使用者自行保管；因泄露、滥用或违反校规造成的后果由使用者自行承担。
- 项目按“现状”提供，不保证与学校系统的持续兼容，也不对数据准确性或使用后果作任何担保。
- 如果学校或相关方认为本项目不妥，请联系删除。
