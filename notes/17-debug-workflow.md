# 调试与安装的标准流程

> 记录时间：2026-12-19。适用于本机（Linux）+ Android 14 测试机 + 福Star。
> 目的：把「官方 SSO 怎么调试」「APK 为什么装不上」「手机不在校园网怎么办」固定下来。

---

## 1. 调试官方 SSO 的标准流程（AI 必读）

官方 SSO 的登录二维码显示在 App 的 WebView 里，**不能让 AI 一直等用户拿另一台手机扫**，
标准做法是：截图 → 用福Star 相册扫码。

1. `adb shell am start -n dev.ohmyfustar.app/.SsoSpikeActivity`
   或从 App 设置里点「官方 SSO 登录」，让 WebView 停在二维码页；
2. 用 `phone_screenshot` 截图（设备端会自动保存到 `/tmp/opencode-mobile-use/`）；
3. 如果要在设备上留一份给相册用：
   ```
   adb shell screencap -p /sdcard/Pictures/sso_qr.png
   adb shell am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE \
     -d file:///sdcard/Pictures/sso_qr.png
   ```
4. 打开福Star → 右上角「扫一扫」→ 底部「相册」→ 选刚截的图；
5. 弹窗确认「个人课表查询确认登录」；
6. 立刻回到本 App，SSO 回调才会带着 `code`/`cookie` 回来。

注意：

- 截图要**新**：二维码有时效，旧截图会扫出过期码；
- 相册里同名前缀的旧截图先清理，避免选错；
- 扫码确认后不要停在福Star，尽快切回 App；
- WebView 已有 SSO 会话时可能「静默通过」，看不到二维码，此时不需要扫码，
  直接等回调即可（`user_info` 授权页不会出现）。

---

## 2. APK 安装：vivo 会拦一道「继续安装」

现象：`adb install -r` 显示 `Performing Streamed Install` 后**卡住**，
手机上是 `com.android.packageinstaller.PackageInstallerActivity`：

```
该应用来源于非 vivo 官方应用商店，未经 vivo 人工亲测
[继续安装]
```

实测（2026-12-19 11:27）：

- `adb install` 11:27:44 开始，停在确认页；
- 11:27:54 手动点「继续安装」后，`adb install` 才返回 `Success`；
- 换 `adb shell pm install` 也一样弹这个页面，**不是 build.sh 的问题**，
  是 vivo 的安装器在等用户确认；
- `su` 下执行 `pm install` 会报 `cmd: Can't find service: package`
  （KernelSU 的 root shell 在这个域里访问不到 package 服务），不能用来绕过。

结论：

- **不要**开很长的 timeout 干等，也不要以为「Success 了就是装好了」；
- 用 `tools/install_apk.sh`：它会在后台跑 `adb install`，轮询 UI，
  自动点「继续安装」，装完再返回；
- 如果 UI 里没有确认按钮（被系统改版），脚本会提示「需要手动确认」，
  这时再让用户点。

`tools/build_app.sh --install` 已改为调用这个脚本。

---

## 3. 手机访问不了校园网内网时的调试办法

部分校内系统（如 `jwglxt.fjnu.edu.cn`）只能在校园网内访问。
手机在热点/流量下无法换票时：

1. 电脑（能访问内网）上起一个最小 CONNECT 代理：
   ```
   python3 tools/dev_connect_proxy.py 8888
   ```
2. 把手机端口映射到电脑：
   ```
   adb reverse tcp:8888 tcp:8888
   ```
3. 调试入口带上代理开关：
   ```
   adb shell am start -n dev.ohmyfustar.app/.SsoSpikeActivity \
     --es sno <学号> --ez proxy true
   ```
4. 验证完清理：
   ```
   adb reverse --remove tcp:8888
   ```

原理：`adb reverse` 让手机上的 `127.0.0.1:8888` 连到电脑的 8888；
`SsoSpikeActivity` 的 OkHttp 配了这个代理，WebView 仍然直连（只用于拿 `code`）。
代理只转发 CONNECT，不终止 TLS，不记录内容。

注意：

- 这只是调试手段，正式使用要求手机在校园网/VPN 内；
- 代理进程不要长期挂着，验证完就停；

## 4. 实施记录（2026-12-19）

- 新增 `tools/install_apk.sh`：后台跑 `adb install`，用 `uiautomator dump` 找
  「继续安装 / 仍要安装 / 立即安装 / 安装」，自动点掉；超时会提示手动确认。
- `tools/build_app.sh --install` 改为调用它。
- 实测：`tools/install_apk.sh out/ohmyfustar-debug.apk 90` 全程 9.4 秒，
  自动确认后返回 `Success`，无需手动点击。
- `AGENTS.md` 增加「调试流程」三条，指向本文。
