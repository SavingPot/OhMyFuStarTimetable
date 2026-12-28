# AGENTS.md

## Git 规则

- 不要自动 commit。必须经过用户同意才能执行 `git commit`。

## 文档规则

- 每一步调查、修改或验证，都要先把查到的信息写入 `notes/` 下的文档（新建或追加），再进入下一步。
- 文档中不要记录 token、学号、姓名等个人信息；原始抓包只放在 `work/`。
- **写文档必须匿名化**：姓名、学号、手机号、邮箱、设备序列号、账号标识等一律用占位符或泛称（如“测试账号 A / 学生账号 / 某老师”），禁止写入真实个人信息；提交到 GitHub 前必须检查 `notes/`、README、代码注释和提交信息。

## 调试流程

- 官方 SSO：先把 WebView 里的二维码截图，再让用户在福Star「扫一扫 → 相册」选图确认；
  不要干等用户拿另一台手机扫。详见 `notes/17-debug-workflow.md`。
- 安装 APK：用 `tools/install_apk.sh`，它会自动点 vivo 的「继续安装」；
  不要直接用 `adb install` 长时间阻塞等待。
- 手机访问不了校园网内网：电脑起 `tools/dev_connect_proxy.py`，执行
  `adb reverse tcp:8888 tcp:8888`，调试入口加 `--ez proxy true`。

## 校园网共享

- 手机不在校园网、但需要访问 `jwglxt` 时，用 `adb reverse` +
  全局代理共享电脑的校园网。
- 这是调试手段，不要在代码里硬编码依赖；正式使用要求手机在校园网内。
