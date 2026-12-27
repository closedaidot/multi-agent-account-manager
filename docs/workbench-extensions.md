# 叠号工作台扩展开发指南

工作台扩展可以把自己的页面放进叠号侧栏，更新顶部状态，在单聊、群聊和命令面板中提供操作。扩展作者只需修改扩展目录并打包。用户导入后，宿主根据清单挂载入口，无需重新编译叠号。要接入一个新的 AI 服务，请继续使用 [DAP 协议插件](agent-plugin-system-design.md)。两套插件使用独立的安装目录和生命周期。工作台扩展可以请求已安装的协议服务处理文本。

要用 React 或 Vue 开发完整页面，打开「插件中心 → 工作台扩展 → 试用示例 · 工作日志」。[独立页面、宿主 API、自动化与资源访问](workbench-platform.md)介绍这个示例的打包方式、接口和权限。

## 用一个扩展打通聊天、页面和草稿

打开「插件中心 → 工作台扩展 → 试用示例 · 片段架」，核对权限并安装。也可直接导入 [片段架安装包](../examples/snippet-shelf.dhx.json)。整个流程不调用在线服务。

1. 从单聊或群聊的消息操作区选择「扩展」或「⋯」，点击「收藏到片段架」。桌面顶部的「片段」计数会更新。
2. 在左侧栏点击「片」或按 Alt + Shift + S。可以搜索、添加、删除片段。点击排序按钮，命令会要求已打开的页面刷新。尚未提交的输入会保留。
3. 回到聊天，在输入框旁点击「⋯ → 插入收藏片段」，选取片段，预览后点击「应用到输入框」。草稿仍可编辑，发送由用户决定。
4. 停用扩展，页面、状态和聊天入口随之移除。重新启用后可继续使用本地收藏。

![片段架在桌面侧栏、主区域和顶部状态栏的实际效果。截图使用模拟账号。](screenshots/desktop-workbench-snippet-shelf.png)

[清单](../examples/snippet-shelf/package.json)定义入口和权限，[扩展代码](../examples/snippet-shelf/src/extension.ts)负责页面布局、排序、搜索和草稿逻辑。示例限制每条 500 字符、共 20 条，这两个限制由示例自行决定。

## 其他示例

1. 打开「插件中心 → 工作台扩展」，或按 Ctrl + K（macOS 用 ⌘ + K）搜索「管理工作台扩展」。
2. 点击「试用示例 · 消息统计」，核对权限、命令和摘要，确认安装。
3. 在单聊的消息操作区点击「扩展」，或在群聊的消息操作区点击「⋯」。选择「统计这条消息」。也可以直接在扩展列表选择「统计输入的文本」。
4. 在桌面端按 Alt + Shift + M 查看累计次数。修改「将空白字符计入总数」后保存，再处理同一条消息。
5. 点击「试用示例 · 写作台」并安装。运行「打开写作台」或按 Alt + Shift + W，输入多行文字，选择「合并为一段」并点击「整理空白」。点击「统计字数」，核对目标命令和草稿后确认调用。写作台会显示统计结果。点击「完成」查看最终文本。此流程无需登录账号。
6. 字数统计要求「消息统计」1.1 版。旧版用户可点击「更新示例 · 消息统计」。覆盖安装会重置统计次数和配置。单独安装写作台也可以整理文本。
7. 要验证 Agent 调用，导入 [消息翻译](../examples/chat-translator.dhx.json)，选中一条消息后点击「翻译这条消息」。检查提示词，选择已登录的协议账号，点击「确认并发送一次」。发送可能消耗该账号的额度。关闭确认页可以放弃未发送的请求。

受限发行渠道遵循现有的本地插件开关。工作台的导入入口仅接受本地 `.dhx.json` 扩展包。现有 Agent 市场和 `.dhpkg` 安装流程保持独立。

## 编写第一个扩展

运行 `npm ci`，复制 [写作台源码](../examples/writing-desk)、[消息统计源码](../examples/message-lab) 或 [消息翻译源码](../examples/chat-translator)。编辑扩展目录里的 `package.json` 和 `src/extension.ts`。仓库的 [类型声明](../extension-sdk/index.d.ts) 支持编辑器补全。

```json
{
  "name": "greeting",
  "version": "1.0.0",
  "main": "src/extension.ts",
  "diehao": {
    "schema": "diehao.extension/1",
    "id": "example.greeting",
    "name": "问候",
    "permissions": [],
    "contributes": {
      "commands": [
        { "command": "example.greeting.hello", "title": "打个招呼", "menu": "commandPalette" }
      ]
    }
  }
}
```

```ts
import * as app from "diehao";

export function activate(ctx: app.ExtensionContext) {
  app.commands.registerCommand(ctx.extensionId + ".hello", () => {
    app.window.showInformationMessage("你好！");
  });
}

export function deactivate() {
  // 在这里做必要的清理。宿主随后释放已登记的订阅。
}
```

在仓库根目录打包。最后一个参数可选，默认在扩展目录旁生成同名包。

```sh
npm run extension:pack -- examples/snippet-shelf
npm run extension:pack -- examples/message-lab
npm run extension:pack -- examples/chat-translator
npm run extension:pack -- examples/writing-desk
```

打包器从 TypeScript 入口开始类型检查，再通过 esbuild 把静态导入的本地模块和已安装的纯 JavaScript 依赖打成单个 CommonJS 文件。可以像[写作台](../examples/writing-desk/src/extension.ts)那样拆分文件。第三方库需要在扩展开发目录安装，打包前请检查来源和体积。选择可在 QuickJS 中运行的依赖。运行时只提供 `diehao` 模块，没有 Node.js 内置模块、动态包加载器或浏览器对象。

生成的 JSON 包含 `manifest` 和 `code`，有独立页面时还包含 `webApps`。导入时，宿主校验实际清单并只编译脚本。用户确认时，宿主重新核验同一包的 SHA-256。摘要用于检测文件变化，无法证明作者身份。

## 清单和生命周期

- ID 格式为 `作者.名称`。每段以小写英文字母开头，可使用小写字母、数字和短横线，每段最多 48 个字符。本地包不可使用 `official` 作者名。版本格式为三个以点分隔的非负整数。
- 命令 ID 为 `扩展ID.动作名`。动作名遵守上述单段规则。最多 32 个命令，每个命令须在激活完成前注册。首次调用会自动激活。
- `activationEvents` 可包含 `onStartupFinished`、`onDidSendMessage`、`onDidReceiveMessage`、`onDidChangeActiveAccount`。启动事件触发 `activate`。其余事件首次触发时先激活，再投递给对应监听器。未声明的事件不会投递。
- `contributes.configuration` 中每项包括 `key`、`title` 和 `default`。默认值为字符串、布尔或 32 位整数，最多 16 项。调用 `app.configuration.get("key")` 读取。保存配置后宿主销毁原上下文，根据激活条件重新启动。
- 各插件使用独立的 QuickJS 上下文。命令和事件订阅会自动登记，可以调用返回句柄的 `dispose()` 提前释放。也可以把自己的可释放对象加入 `ctx.subscriptions`。停用、重载、卸载、正常退出时宿主尝试执行 `deactivate` 并清理资源。超时或执行失败时会丢弃异常上下文。重新加载使用已安装的代码，修改源码后需要重新打包导入。
- 停用和重载保留扩展的本地配置与数据。卸载或以同 ID 的本地包覆盖安装会清除原扩展数据。工作台扩展没有跨设备同步。最近的事件输出仅保留在内存中，可从工作台列表查看。

| 扩展位置 | menu | 注册方式 | 输入 |
|---|---|---|---|
| 命令面板 | `commandPalette` | `commands.registerCommand` | 空输入 |
| 桌面侧边栏 | `sidebar` | `commands.registerCommand` | 空输入 |
| 消息操作 | `chatMessage` | `commands.registerCommand` | `{ text }` |
| 桌面侧栏页面 | `view` | `window.registerView` | `{ action, values }` |
| 独立网页 | `webApp` | `window.registerWebApp` | 当前页面通过 `window.diehao.request` 发送的 JSON |
| 顶部状态按钮 | `statusBar` | `commands.registerCommand` | 空输入 |
| 单聊和群聊输入框 | `composer` | `chat.registerDraftAction` | `{ draft }` |
| 文本工具 | `tool` | `tools.registerTool` | `{ input }` |

命令面板也会列出页面、状态按钮、侧边栏和文本工具命令。除消息和输入框命令外可声明 `keybinding`，例如 `Alt+Shift+M`。启用的扩展之间不能重复。快捷键仅在桌面应用获得焦点且用户未编辑文本、未打开弹窗时触发。文本工具默认供用户或同一扩展调用。可以通过 `exportTo` 开放给指定扩展。模型不会自动获得此工具。

## 页面、状态和草稿

给声明式页面 `view` 声明 `window.webview` 权限。例如，清单中的 `example.counter.open` 是 `view`，`example.counter.total` 是 `statusBar`。以下代码就可以同时添加侧栏页和状态按钮。

```ts
import * as app from "diehao";

export function activate(ctx: app.ExtensionContext) {
  const open = ctx.extensionId + ".open";
  const total = ctx.extensionId + ".total";
  let count = 0;
  const update = () => app.window.setStatusBarText(total, "计数 " + count);
  update();
  app.commands.registerCommand(total, () => {
    count = 0;
    update();
    app.window.refreshView(open);
    return "已重置";
  });
  app.window.registerView(open, ({ action }) => {
    if (action === "increment") count++;
    update();
    return [
      { type: "heading", text: "当前数值 " + count },
      { type: "button", key: "increment", label: "加一" },
      { type: "command", command: total, label: "重置" }
    ];
  });
}
```

- 首次打开和刷新时 `action` 为 `null`，`values` 为空。点击 `button` 后，回调得到按钮键和已提交的字段值，返回下一棵控件树。宿主核对上一次渲染的按钮和字段，拒绝重复提交和过期操作。页面没有等待确认的时限，也不会占用命令的交互名额。移动端可从扩展列表打开面板版页面。
- 页面支持只读内容，最多 256 个控件、8 层嵌套。使用 `element` 组装网格、表格和卡片。标签和样式属性见 [ViewTag 和 ViewStyle](../extension-sdk/index.d.ts)。样式值最多 96 个 ASCII 字符，支持数字、字母、空格及 `#%.,()-`，禁止 URL。分组需包含至少一个子项。
- 页面中的 `command` 按钮可启动同一扩展的常规命令、文本工具或状态命令。需要调用 Agent、其他扩展或交互面板时，在这些命令里发起请求。页面渲染回调本身不能挂起等待授权。
- 命令或事件中调用 `window.refreshView(id)` 可刷新本扩展已打开的页面。同一轮的多个刷新请求会合并，待命令完成后生效。渲染时禁止递归请求刷新。状态按钮默认显示清单标题，可调用 `window.setStatusBarText(id, text)` 更新，传入 `null` 恢复标题。需要启动时更新的扩展可声明 `onStartupFinished`。
- 输入框操作需要 `chat.readDraft` 权限。仅用户点选该操作后传入当前草稿正文，最多 64 KiB。返回字符串以预览新草稿，返回 `undefined` 放弃修改。用户确认时宿主重新核对当前会话、单聊话题和原草稿。这个草稿接口仅能提供替换建议。主动发送需要额外声明 `messages.send` 并逐次确认。

```ts
app.chat.registerDraftAction("example.writer.bullets", ({ draft }) =>
  draft.split("\n").filter(line => line.trim()).map(line => "- " + line.trim()).join("\n")
);
```

## 权限与数据

| 权限 | 提供的能力 |
|---|---|
| `chat.readDraft` | 读取用户点选输入框操作时的草稿正文，不含附件 |
| `chat.readSelectedMessage` | 仅将用户手动选中消息的正文交给对应消息命令 |
| `chat.readSentMessages` | 订阅 `app.chat.onDidSendMessage`，获得管理页通过单聊或群聊发送命令提交成功的文本和范围。提交成功不代表模型已回复 |
| `chat.readReceivedMessages` | 订阅 `app.chat.onDidReceiveMessage`，接收单聊或群聊助手消息进入完成状态时的非空正文和范围，不包含流式片段、账号或附件 |
| `accounts.readActiveProvider` | 订阅 `app.accounts.onDidChangeActiveAccount`，获得活动服务 ID 或 null |
| `agents.listProviders` | `app.agents.listProviders()` 返回激活时可用服务的名称和 ID |
| `agents.invoke` | 交互命令可依次请求多轮文本对话，每轮都要单独选择账号并确认提示词 |
| `window.webview` | 绘制工作台页面或交互面板，接收用户点击按钮时提交的表单值 |
| `commands.call` | 结合 `imports` 请求其他扩展明确开放的命令，逐次批准后传参并取得返回值 |
| `storage` | `ctx.storage.get(key, fallback)` 和 `ctx.storage.update(key, value)` 读写独立 JSON 数据，传入 undefined 删除键 |

[高级权限表](workbench-platform.md)列出了账号、会话、消息、群聊、笔记、工作流、独立页面、任务、HTTPS、文件和数据库接口。宿主不会向工作台脚本提供原始账号凭据、代理设置或任意 Tauri 命令。获得权限后，脚本可以访问指定公网 HTTPS 来源和自己的文件及 SQLite 数据。请勿在扩展配置或数据中保存密钥。

桌面端在独立子进程中预编译包，每个激活的扩展各占一个 QuickJS 子进程。进程异常退出时，可从列表重新加载该扩展。管道通信限制为每帧 2 MiB，每次往返最多等待 8 秒。主进程负责检查权限、管理本地数据和调用账号。移动端在应用进程内使用 QuickJS 上下文。桌面子进程与应用使用同一系统用户，未配置额外的操作系统权限沙箱。请只安装来自可信来源的包。

```ts
app.commands.registerCommand<app.SelectedMessage>("sample.translator.translate", async ({ text }) => {
  const reply = await app.agents.invoke({ prompt: "翻译为中文\\n" + text });
  app.window.showPanel("译文", reply.text);
});
```

## 连续交互与取消

在命令中依次 `await` 面板、跨扩展命令、Agent 或需要确认的宿主操作。每条命令最多 32 步交互。同一扩展只能有一个待处理请求。等候用户确认时，其他扩展仍能响应。激活、停用、页面、后台任务、事件回调和被其他扩展调用的命令都不能发起这四类交互。不要用 `Promise.all` 并行发起宿主请求。

每一步的确认标识只用一次，且绑定到当前扩展实例。每一步最多等待 5 分钟，Agent 网络请求上限为 180 秒。关闭面板、返回列表、停用或重载会中止后续执行并释放当前上下文。已发给服务端的请求无法撤回，已经保存的本地更改不会回滚。Agent 请求失败会终止本次执行。跨扩展命令失败可以用 `try/catch` 处理。

### 交互面板

给清单添加 `window.webview` 权限。下面的代码放在异步命令回调里。

```ts
const { action, values } = await app.window.showWebviewPanel({
  title: "编辑标题",
  controls: [
    { type: "input", key: "title", label: "标题", value: "草稿" },
    { type: "button", key: "save", label: "完成" }
  ]
});
if (action === "save") app.window.showPanel("结果", values.title);
```

宿主在禁用脚本、表单提交和弹窗的 iframe 内绘制控件。插件只能提交[控件描述](../extension-sdk/index.d.ts)，不能直接插入 HTML、样式表、脚本或外部链接。按钮决定返回的 `action`，所有输入框和下拉选项在 `values` 中按键名返回。再次调用可展示下一步。

- 支持 `heading`、`text`、`input`、`select`、`button`、布局容器 `element` 和可折叠的 `section`。多行输入设置 `multiline: true`。至少提供一个顶层按钮。
- 控件最多 64 个，分组最多 3 层。输入框、下拉列表和按钮的键名必须唯一，格式与命令动作名相同。下拉列表最多 32 项，初始值须在选项中。
- 宿主校验按钮、字段、选项和 UTF-8 字节数。每项输入最多 8 KiB，整张表单最多 32 KiB。面板只在当前命令中有效。

### 跨扩展命令

[写作台清单](../examples/writing-desk/package.json)声明 `commands.call` 权限和 `"imports": ["sample.message-lab.analyze"]`。[消息统计清单](../examples/message-lab/package.json)在对应命令上声明 `"exportTo": ["sample.writing-desk"]`。两边都必须列出完整 ID，各最多 32 个，不接受通配符。消息、输入框和页面无法导出。

```ts
const summary = await app.commands.executeCommand("sample.message-lab.analyze", { input: "测试" });
if (typeof summary === "string") app.window.showInformationMessage(summary);
```

用户可查看调用方、目标命令、目标包摘要和完整 JSON 参数。确认后宿主重新校验目标包和开放范围，再激活目标扩展。参数上限为 16 KiB。调用方只能拿到处理函数显式返回的 JSON 值，未返回值时为 null。目标扩展的面板和内部报错不会作为结果转发。目标扩展不存在、被停用、忙碌、已更换版本或拒绝开放时，请求会失败。扩展 ID 由本地包自行声明，导出命令应检查输入并只返回必要数据。

## 资源限制和测试

每个 QuickJS 上下文内存上限 32 MiB，单次 JS 执行预算 3 秒。最多安装 32 个、同时激活 8 个扩展。脚本连同运行时引导代码不得超过 128 KiB，普通扩展包不超过 256 KiB，带独立网页的包不超过 2 MiB。每个扩展的 `ctx.storage` 最多保存 256 个键、64 KiB 数据。所选消息和 Agent 回复上限为 256 KiB，Agent 提示词为 64 KiB，工具输入为 8 KiB。每次返回给宿主的 JSON 总计不超过 128 KiB。

事件为尽力投递。工作线程队列已满、扩展等待交互、扩展出错或消息超过大小限制时，事件可能跳过。不要依靠该机制进行完整聊天归档。

```sh
npm run build
npx tsc -p examples
cargo check --locked --tests --manifest-path src-tauri/Cargo.toml
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib workbench::tests
cargo test --locked --manifest-path src-tauri/Cargo.toml --test workbench_process
```
