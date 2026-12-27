# 独立页面、宿主 API、自动化与资源访问

## 试用工作日志

在支持本地扩展的叠号版本中，打开「插件中心 → 工作台扩展 → 试用示例 · 工作日志」，也可以导入 [studio.dhx.json](../examples/studio.dhx.json)。这个示例可以离线运行，无须登录 AI 账号。

1. 核对安装页上的页面、任务、文件、数据库和笔记权限。安装后打开侧栏「日志」，写几行文字，点击「保存日志」。React 页面把内容交给扩展，扩展写入私有 SQLite。
2. 切换到其他页面，保持叠号运行。等待一分钟，或在扩展列表点「立即运行」。任务把最新日志写入 `snapshot.txt`，每次替换上一次快照。
3. 打开侧栏「归档」。Vue 页面读取快照。保持这个页面打开，下一次备份完成时页面会自动重读文件。
4. 通过命令面板运行「将日志保存到笔记」，核对正文，再决定是否执行。此命令新建一篇叠号笔记。卸载扩展时会删除扩展的日志和快照，已确认写入的叠号笔记会保留。

![工作日志的 React 编辑页。截图来自 Chromium 测试环境，账号为模拟数据。](screenshots/desktop-workbench-studio.png)

在仓库根目录重新构建示例，生成 `examples/studio.dhx.json`。

```sh
npm ci
npm ci --prefix examples/studio
npm run extension:pack -- examples/studio
```

可以从[清单](../examples/studio/package.json)、[后台逻辑](../examples/studio/src/extension.ts)、[React 页面](../examples/studio/ui/board.jsx)和 [Vue 页面](../examples/studio/ui/archive.js)开始修改。自建扩展时请同时更换清单、命令、页面入口和注册代码中的扩展 ID。覆盖安装同 ID 的本地包会清除已有扩展数据。

## 独立页面

一个包有两类入口。`main` 指向在 QuickJS 中运行的 TypeScript。`package.json` 顶层的 `webApps` 把完整命令 ID 映射到浏览器入口。每个入口在 `diehao.contributes.commands` 声明一次，使用 `menu: "webApp"` 和 `window.webApp` 权限。

```json
{
  "name": "reader",
  "version": "1.0.0",
  "main": "src/extension.ts",
  "webApps": { "sample.reader.home": "ui/home.js" },
  "diehao": {
    "schema": "diehao.extension/1",
    "id": "sample.reader",
    "name": "笔记目录",
    "permissions": ["window.webApp", "notes.read"],
    "contributes": {
      "commands": [
        { "command": "sample.reader.home", "title": "目录", "menu": "webApp" }
      ]
    }
  }
}
```

在 `src/extension.ts` 注册请求处理函数。校验请求并只向页面返回需要的字段。这里的 `notes.read` 允许读取笔记正文，示例仅传递标题。

```ts
import * as app from "diehao";

export function activate() {
  app.window.registerWebApp("sample.reader.home", async data => {
    if (data !== "titles") return [];
    return (await app.notes.list()).map(note => note.title);
  });
}
```

在 `ui/home.js` 渲染到 `#root`。浏览器入口可以使用自己安装的框架、组件库和 CSS。`window.diehao` 只连接本页的扩展回调。

```js
const root = document.getElementById("root");
async function render() {
  try {
    const titles = await window.diehao.request("titles");
    const list = document.createElement("ul");
    for (const title of titles) {
      const item = document.createElement("li");
      item.textContent = title;
      list.append(item);
    }
    root.replaceChildren(list);
  } catch (error) {
    root.textContent = String(error);
  }
}
window.diehao.onRefresh(render);
render();
```

- 打包器通过 esbuild 单独构建每个页面，支持 JS、TS、JSX、TSX、CSS，以及内嵌 SVG、PNG 和 WOFF2。可用 React JSX、Vue 的 `h` 或预编译产物。使用 `.vue` 单文件组件时，请先用自己的构建流程编译为浏览器 JS。宿主不允许动态编译模板或从 CDN 加载依赖。
- 每个扩展最多 4 页，每页 JS 与 CSS 总计不超过 1.5 MiB，整个包不超过 2 MiB。打包器对 QuickJS 入口做类型检查，浏览器代码可在自己的 tsconfig 中单独引入[页面类型](../extension-sdk/web-app.d.ts)。
- 宿主在沙箱 iframe 内运行页面脚本。页面使用不透明来源，无法直接读取宿主 DOM。内容安全策略限制网络连接、脚本来源、嵌套页面和表单提交。不要在页面引入 Tauri API 或 `diehao` 模块。
- `request(data)` 传递 JSON，请求上限 64 KiB，同时最多等待 8 个请求。`getState()` 和 `setState(data)` 用于同一页面重新挂载时恢复临时输入，状态也限 64 KiB。切换页面或退出应用前需要保留的数据应主动写入扩展存储。
- 扩展调用 `app.window.refreshView(id)` 会通知打开页面的 `onRefresh` 回调，注册时返回取消订阅函数。用户点页面顶部「刷新」会重新挂载页面并更换通信令牌。

## 宿主 API 与授权

扩展入口使用 `import * as app from "diehao"`。完整签名见 [SDK](../extension-sdk/index.d.ts)。安装时列出扩展声明的权限。通过安装授权后，读取接口可在命令、页面回调、事件和任务中调用。下表最后一列中的操作必须从用户启动的交互命令发起，宿主展示目标及参数，确认一次仅执行一次。页面和后台任务不能自行确认。

| 功能 | 读取权限和方法 | 需要逐次确认的权限和方法 |
| --- | --- | --- |
| 账号 | `accounts.read` → `accounts.list()` 返回服务 ID、账号 UUID、别名和当前选择 | `accounts.switch` → `accounts.switchTo(account)` |
| 会话 | `sessions.read` → `sessions.list()` 返回单聊当前话题和归档标题 | `sessions.switch` → `sessions.switchTopic(account, topicId)` |
| 消息 | `messages.read` → `messages.list(conversation, { offset, limit })` | `messages.send` → `messages.send(conversation, text)` |
| 群聊 | `groups.read` → `groups.list()` 返回名称、成员和当前选择 | `groups.manage` → `groups.open(groupId)` 或 `groups.create(name, members)` |
| 笔记 | `notes.read` → `notes.list()` 读取摘要，`notes.read(id)` 读取正文 | `notes.write` → `notes.save(note)`，省略 ID 新建，传入已有 ID 覆盖 |
| 工作流 | `workflows.read` → `workflows.get(groupId)` | `workflows.write` → `workflows.update({ groupId, mode, maxHops, commander })` |

账号标识为 `{ providerId, uuid }`。单聊使用 `{ scope: "direct", account }`，查询归档消息可加 `topicId`。发送仅支持当前话题，请省略 `topicId`。群聊使用 `{ scope: "group", groupId }`。消息按从新到旧的顺序返回，默认 10 条，最多 50 条，范围限宿主当前已加载的消息。工作流模式为 `parallel`、`review`、`a2a_relay` 或 `commander`，接力轮数 `maxHops` 为 1 至 15。

请依次 `await` 调用宿主。单次服务请求的 JSON 上限为 64 KiB，读取结果上限为 256 KiB，扩展返回宿主的单次输出总计不超过 128 KiB。大列表请分页或只返回必要字段。建议在回调内处理失败，避免未捕获异常使扩展停止自动运行。

## 后台任务与事件

在 `diehao` 中合并以下字段。这个例子每分钟记录一次运行时间，也在发送消息后触发。无需保持扩展页面打开。

```json
{
  "permissions": ["tasks.background", "chat.readSentMessages", "database"],
  "activationEvents": ["onDidSendMessage"],
  "contributes": {
    "tasks": [
      { "id": "checkpoint", "title": "记录运行时间", "intervalSeconds": 60, "events": ["onDidSendMessage"] }
    ]
  }
}
```

```ts
import * as app from "diehao";

export function activate() {
  app.tasks.registerTask("checkpoint", async ({ trigger, payload }) => {
    await app.database.put("runs", "latest", { trigger, at: Date.now() });
    return "已记录 " + trigger;
  });
}
```

- 每个扩展最多 8 个任务。任务 ID 在扩展内唯一，以小写字母开头，最多 48 位，可含小写字母、数字和短横线。`intervalSeconds` 可选，范围 10 秒至 7 天。仅需手动或动态调度时可省略周期和事件。
- `trigger` 为 `manual`、`timer` 或事件名。`payload` 为对应事件的数据，手动和定时触发时为 `null`。事件也要在 `activationEvents` 声明。`onStartupFinished` 无额外读取权限，`onDidSendMessage`、`onDidReceiveMessage`、`onDidChangeActiveAccount` 分别需要 `chat.readSentMessages`、`chat.readReceivedMessages`、`accounts.readActiveProvider`。
- 在命令或任务回调中调用 `await app.tasks.schedule("checkpoint", 30)` 可重设下次定时执行时间，延迟范围 1 秒至 7 天。执行后按清单周期继续。`await app.tasks.cancel("checkpoint")` 取消当前定时安排，保留事件触发和手动执行。动态安排仅在本次运行中有效。
- 用户可在扩展列表立即运行、暂停、恢复和刷新任务状态。暂停阻止定时、事件和手动执行，重启后仍然有效。重启或重新启用按清单重建周期，运行次数和最近错误仅在内存中记录。
- 调度依赖叠号进程。退出、系统挂起或扩展停用期间不会执行。任务串行运行，错过多个周期时合并为一次。等待交互、队列繁忙或扩展报错时可能错过事件。发生未处理错误后，请查看扩展列表并重载或手动重试。

## 网络、文件与数据库

这些操作由 Rust 宿主检查权限，安装授权后可在后台调用。审查来源时要同时留意读取权限。拥有 `net.http` 和消息读取权限的扩展可能将消息发送到列出的服务。私有存储按扩展 ID 隔离，未提供密钥保险库。

| 权限 | 方法 | 范围 |
| --- | --- | --- |
| `net.http` | `http.request({ url, method, body, contentType })` | 清单中的公网 HTTPS 来源，返回 `{ status, text }` |
| `files.read` | `files.list()`、`files.readText(name)` | 本扩展目录中的 UTF-8 文件 |
| `files.write` | `files.writeText(name, text)`、`files.remove(name)` | 写入、覆盖或删除本扩展文件，最多 128 个 |
| `database` | `database.get`、`put`、`remove`、`scan` | 独立 SQLite 数据库的 JSON 集合，总配额 16 MiB，不开放原始 SQL |

声明 `net.http` 时，还需在 `diehao` 下声明例如 `"httpOrigins": ["https://api.example.org"]`。允许 1 至 12 个精确来源，不能包含路径、尾斜杠、通配符或 IP。请求使用 GET 或 POST。POST 支持 `application/json`、`text/plain`、`application/x-www-form-urlencoded`，默认 JSON。宿主检查 DNS 解析结果并连接到经检查的公网地址。请求不继承代理或 Cookie，不跟随重定向，超时 5 秒，UTF-8 响应上限 64 KiB。每轮最多请求一次，等待期间可能延迟其他扩展任务。

```ts
// 在已获 net.http、files.write、database 权限的异步命令中执行。
// 请替换为实际声明的来源。
const response = await app.http.request({ url: "https://api.example.org/status" });
if (response.status === 200) {
  await app.files.writeText("status.txt", response.text);
  await app.database.put("checks", String(Date.now()), { status: response.status });
}
const first = await app.database.scan("checks", { limit: 20 });
if (first.length) {
  const after = first[first.length - 1].key;
  const next = await app.database.scan("checks", { after, limit: 20 });
}
```

文件名长 1 至 96 位，用 ASCII 字母或数字开头，可含点、短横线和下划线，不得以点结尾。禁止目录和符号链接。写入内容和参数合计须满足单次请求大小限制。数据库集合名遵循任务 ID 规则，键长 1 至 128 字节。`scan` 按键升序，`after` 不含该键，每页默认 25 条、最多 100 条，达到约 96 KiB 时会提早截断。继续查询时使用最后一条记录的键，直到返回空数组。

旧版声明式页面、草稿、聊天工具和跨扩展命令的用法见[工作台扩展开发指南](workbench-extensions.md)。
