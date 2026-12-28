# opencode-mobile-use 安装记录

## 1. 它是什么

- npm 包 `opencode-mobile-use`（最新 1.0.6，2026-08 发布，MIT）。
- 它 **不是 MCP server**，而是 OpenCode 插件（server 部分 + TUI 部分）：
  - server：注册 `phone_*` 工具（devices / screenshot / dump_ui / tap / swipe / type / key / open / install / logcat / shell / adb），并按需注入 `mobile-use`、`whatsapp`、`x`、`camera`、`spotify`、`phone-call`、`github` 技能与 `phone-vision` 子代理。
  - TUI：在侧边栏实时显示手机屏幕，附带 `/phone-connect`、`/phone-connect-remote`、`/phone-disconnect` 命令。
- 一切都是通过宿主机的 `adb` 操作手机，手机端不需要装 App（只需开 USB 调试；建议装 ADBKeyboard 以支持中文/全 Unicode 输入）。
- 配置项只有环境变量：`MOBILE_ADB_PATH` / `ADB_PATH`。

## 2. 本机环境核对

| 项 | 结果 |
| --- | --- |
| OpenCode | `~/.opencode/bin/opencode`，v2.6.1（`opencode2` 是同版本封装） |
| 插件配置目录 | `~/.config/opencode/`（`opencode.jsonc`、`cli.json`、`plugins/attention`） |
| 现有插件 | 只有本地 TUI 插件 `plugins/attention`（`opencode plugin list` 显示的 ID 为 `-`） |
| adb | `/usr/bin/adb` 存在 |
| node/npm | v26.13.0 / 已装，bun 未安装 |
| ffmpeg | 截图管线可选依赖，未强制 |

## 3. 潜在版本风险（安装前已知）

- `opencode-mobile-use@1.0.6` 的依赖写的是 `@opencode-ai/plugin@0.0.0-next-17292`，即 **V2 预览期** 的插件 API 包名。
- 本机 OpenCode 2.6.1 已改用 `@opencode/plugin@2.6.4`（dist-tags latest），二进制里只出现 `@opencode-ai/ai/`，没有 `@opencode-ai/plugin` 这个 specifier 字符串。
- 结论：插件加载时 `import { Plugin } from "@opencode-ai/plugin"` 大概率无法被宿主解析/兼容，需要用实际加载结果验证（`opencode api get /api/plugin` 里是否出现 `id: mobile.use`）。

## 4. 首次实际使用：会话被 `file:` 图片引用卡死（2026-12-19）

### 现象

- 会话 `安装 opencode-mobile-use MCP` 反复报
  `Error: Local file references must be read with ai.file(path) before sending`，
  TUI 里每隔约 10 秒重试一次，模型侧永远拿不到请求。
- `opencode.log` 中 `level=ERROR message="Failed to drain Session"`，堆栈到
  `LLM.compile`，错误类型 `Provider.InvalidRequest`。
- 该会话 `outcome=failed`，最后一次 `busy`/`idle` 时间相同，说明重试已停、历史被"毒化"：
  之后再发任何消息都会在编译阶段失败。

### 根因

- OpenCode 2.6 的 `@opencode/ai` 在 `LLM.compile` 里有一条硬校验
  （`dist/route/client.js`）：
  扫描消息里 `tool-result` 的 `file` 内容项与 `media` 的 url，只要 `uri` 匹配
  `/^\s*file:/i` 就直接抛
  `Local file references must be read with ai.file(path) before sending`。
- `@opencode/ai` 的 `Media.fromToolFile`（`dist/media.js`）只接受
  **data URL / 裸 base64 / http(s) URL**，不接受本地路径。
- 而 `opencode-mobile-use@1.0.6` 是 V2 预览期写的，`phone_screenshot`、
  `phone_dump_ui(annotate: true)` 和 demo 占位图都返回
  `{ type: "file", uri: pathToFileURL(file).href, mime: "image/png" }`，
  即 `file:///tmp/opencode-mobile-use/*.png`。
- 第一次截图成功后，这条 `file:` part 落到历史里；之后每次请求都会重新扫描历史，
  于是永久失败。不是模型/账号/网络问题。

### 修复

- 插件侧（`~/.config/opencode/plugins/mobile-use/index.ts`）：
  - 三处 `file` 内容的 `uri` 改成内联 `data:image/png;base64,...`；
  - 增加 `ctx.session.hook("context", ...)`，在每次请求前把历史里残留的 `file:`
    图片就地转成 `data:`（读不到文件时丢弃该 part），用于救回已经被毒化的会话。
- 验证：保存后插件热重载；再对旧会话发一条消息，若请求能进入模型即说明修复生效。
- 实际验证（离线，不占模型）：
  - 把插件目录复制到临时目录，用桩 `@opencode/plugin` 跑 `setup()`，拿到注册的
    14 个工具和 `context` hook（Node 26 直接跑 `.ts`）。
  - `phone_screenshot({ demo: true })` 返回的 `file.uri` 已是
    `data:image/png;base64,...`，解出来是合法 PNG。
  - 构造一条含 `file:///...png` 的 tool-result 消息交给 hook：uri 被替换成
    base64 data URL，解码后与磁盘文件字节一致；不存在的文件对应 part 被丢弃。
  - 结论：新截图 + 旧历史两条路径都不再触发 `file:` 校验。
- 线上验证：对已毒化的会话补发一条 `只回复 OK` 的消息，模型正常返回 `OK`，
  `idle` 状态 `succeeded`，日志无新 ERROR；说明 `context` hook 把历史里的
  `file:` 截图换成了 data URL 并成功发送。
