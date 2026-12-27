use super::manifest::*;
use super::rpc::{self, Control, Rpc, Values, MAX_STEPS};
use super::{
    resources,
    scheduler::Scheduler,
    service::{Backend, Call},
    ExtensionRuntime,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

const MAX_INSTALLED: usize = 32;
const MAX_ACTIVE: usize = 8;

#[derive(Serialize, Deserialize, Clone)]
struct Installed {
    package: Package,
    digest: String,
    enabled: bool,
    #[serde(default)]
    paused: BTreeSet<String>,
    settings: Data,
    storage: Data,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Panel {
    title: Option<String>,
    text: String,
    #[serde(default)]
    draft: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Outcome {
    storage: Data,
    controls: Option<Vec<Control>>,
    #[serde(default)]
    status: Values,
    #[serde(default)]
    refresh: BTreeSet<String>,
    output: Option<Panel>,
    rpc: Option<Rpc>,
    #[serde(default)]
    reply: Value,
}

struct Page {
    token: String,
    controls: Vec<Control>,
}

struct Pending {
    token: String,
    rpc: Option<Rpc>,
    target_digest: Option<String>,
    steps: usize,
    since: std::time::Instant,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Request {
    Start,
    List,
    Preview {
        raw: String,
    },
    Install {
        raw: String,
        digest: String,
    },
    Toggle {
        id: String,
        enabled: bool,
    },
    Reload {
        id: String,
    },
    Uninstall {
        id: String,
    },
    Configure {
        id: String,
        settings: Data,
    },
    Run {
        command: String,
        #[serde(default)]
        message: Option<String>,
        #[serde(default)]
        input: Option<String>,
    },
    RenderView {
        command: String,
        token: Option<String>,
        action: Option<String>,
        #[serde(default)]
        values: Values,
    },
    WebApp {
        command: String,
    },
    WebRequest {
        command: String,
        token: String,
        data: Value,
    },
    ApproveService {
        id: String,
        token: String,
    },
    RunTask {
        id: String,
        task: String,
    },
    PauseTask {
        id: String,
        task: String,
        paused: bool,
    },
    SubmitView {
        id: String,
        token: String,
        action: String,
        values: Values,
    },
    ApproveCommand {
        id: String,
        token: String,
    },
    Approve {
        id: String,
        token: String,
        provider: String,
        uuid: String,
    },
    Cancel {
        id: String,
        token: String,
    },
    // These messages are private to the trusted Tauri handler.
    #[serde(skip)]
    Take {
        id: String,
        token: String,
    },
    #[serde(skip)]
    Resume {
        id: String,
        token: String,
        text: String,
    },
    AccountChanged {
        provider: Option<String>,
    },
}

pub struct Host {
    dir: PathBuf,
    installed: BTreeMap<String, Installed>,
    active: BTreeMap<String, ExtensionRuntime>,
    errors: BTreeMap<String, String>,
    last_event: BTreeMap<String, Panel>,
    pending: BTreeMap<String, Pending>,
    pages: BTreeMap<String, Page>,
    pub(super) status: Values,
    pub(super) refresh: BTreeSet<String>,
    started: bool,
    pub(super) backend: Backend,
    pub(super) scheduler: Scheduler,
    web_tokens: BTreeMap<String, String>,
}

fn owned_by(command: &str, id: &str) -> bool {
    command
        .rsplit_once('.')
        .is_some_and(|(owner, _)| owner == id)
}

impl Host {
    pub fn open(dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut installed = BTreeMap::new();
        for item in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let read = || -> Option<Installed> {
                if path.symlink_metadata().ok()?.is_symlink()
                    || path.metadata().ok()?.len() > 3 * 1024 * 1024
                {
                    return None;
                }
                let record: Installed = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
                let m = &record.package.manifest;
                record.package.validate().ok()?;
                m.settings(&record.settings).ok()?;
                if path != dir.join(format!("{}.json", m.id)) {
                    return None;
                }
                Some(record)
            };
            if let Some(record) = read() {
                installed.insert(record.package.manifest.id.clone(), record);
            } else {
                eprintln!("无法加载扩展记录 {:?}", path.file_name());
            }
        }
        let mut scheduler = Scheduler::default();
        for r in installed.values().filter(|r| r.enabled) {
            scheduler.arm(&r.package.manifest, &r.paused);
        }
        Ok(Self {
            scheduler,
            backend: Box::new(|_| Err("当前环境没有管理器接口".into())),
            web_tokens: BTreeMap::new(),
            dir,
            installed,
            active: BTreeMap::new(),
            errors: BTreeMap::new(),
            last_event: BTreeMap::new(),
            pending: BTreeMap::new(),
            pages: BTreeMap::new(),
            status: Values::new(),
            refresh: BTreeSet::new(),
            started: false,
        })
    }

    fn save(&mut self, record: Installed) -> Result<(), String> {
        let id = record.package.manifest.id.clone();
        let bytes = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
        if bytes.len() > 3 * 1024 * 1024 {
            return Err("扩展记录过大".into());
        }
        crate::agent_plugins::write_bytes_atomic(&self.dir.join(format!("{id}.json")), &bytes)?;
        self.installed.insert(id, record);
        Ok(())
    }

    fn get(&self, id: &str) -> Result<&Installed, String> {
        self.installed
            .get(id)
            .ok_or_else(|| "扩展未安装".to_string())
    }

    fn check_bindings(&self, manifest: &Manifest) -> Result<(), String> {
        for record in self
            .installed
            .values()
            .filter(|r| r.enabled && r.package.manifest.id != manifest.id)
        {
            for cmd in &record.package.manifest.contributes.commands {
                if cmd.keybinding.is_some()
                    && manifest
                        .contributes
                        .commands
                        .iter()
                        .any(|c| c.keybinding == cmd.keybinding)
                {
                    return Err(format!("快捷键已由 {} 占用", record.package.manifest.name));
                }
            }
        }
        Ok(())
    }

    fn service(&mut self, id: &str, call: Call) -> Result<Value, String> {
        use Call::*;
        let record = self.get(id)?;
        if !record.enabled {
            return Err("扩展已停用".into());
        }
        let m = &record.package.manifest;
        call.validate(m)?;
        match call {
            Schedule {
                task,
                delay_seconds,
            } => self.scheduler.schedule(id, &task, Some(delay_seconds)),
            CancelTask { task } => self.scheduler.schedule(id, &task, None),
            Http { .. }
            | ListFiles
            | ReadFile { .. }
            | WriteFile { .. }
            | RemoveFile { .. }
            | DbGet { .. }
            | DbPut { .. }
            | DbDelete { .. }
            | DbScan { .. } => resources::run(&self.dir, m, call),
            // Manager errors may contain provider diagnostics or local paths.
            _ => (self.backend)(call).map_err(|_| "宿主操作失败，请检查参数和应用状态".into()),
        }
    }

    // Only this loop can resume a service call. The originating operation is
    // retained across yields so an event can never become an interactive run.
    fn evaluate(
        &mut self,
        id: &str,
        mut args: Value,
        interactive: bool,
    ) -> Result<Outcome, String> {
        let can_call =
            interactive || matches!(args["op"].as_str(), Some("task" | "event" | "app" | "view"));
        let mut used_network = false;
        let started = std::time::Instant::now();
        for step in 0..=MAX_STEPS {
            let result = self
                .active
                .get(id)
                .ok_or("扩展未激活")?
                .dispatch_extension(args)?;
            let mut out: Outcome =
                serde_json::from_value(result).map_err(|e| format!("扩展输出无效：{e}"))?;
            let Some(Rpc::Service { call }) = &out.rpc else {
                return Ok(out);
            };
            if !can_call {
                return Err("此回调不能调用宿主服务".into());
            }
            if call.approve() && interactive {
                return Ok(out);
            }
            if step >= MAX_STEPS || started.elapsed().as_secs() >= 8 {
                return Err("单轮宿主调用超过预算".into());
            }
            let Some(Rpc::Service { call }) = out.rpc.take() else {
                unreachable!()
            };
            let result = if call.approve() {
                Err("修改应用数据需从交互命令发起并经用户确认".into())
            } else if matches!(call, Call::Http { .. })
                && std::mem::replace(&mut used_network, true)
            {
                Err("单轮最多一次 HTTPS 请求".into())
            } else {
                self.service(id, call)
            };
            args = match result {
                Ok(value)
                    if serde_json::to_vec(&value).map_err(|e| e.to_string())?.len()
                        <= 256 * 1024 =>
                {
                    json!({"op":"resume","value":value})
                }
                Ok(_) => json!({"op":"resume","error":"结果超过 256 KiB，请缩小查询范围"}),
                Err(e) => json!({"op":"resume","error":e}),
            }
        }
        Err("宿主调用次数超限".into())
    }

    fn dispatch(&mut self, id: &str, args: Value) -> Result<Outcome, String> {
        let page = args["op"] == "view";
        let may_refresh = args["op"] == "task"
            || args["op"] == "app"
            || args["op"] == "event"
            || args["op"] == "export"
            || args["op"] == "run"
            || args["op"] == "resume";
        let interactive = args["op"] == "run" || args["op"] == "resume";
        let out = self.evaluate(id, args, interactive)?;
        let record = self.get(id)?;
        if let Some(rpc) = &out.rpc {
            if !interactive {
                return Err("只有交互命令可以请求宿主，导出命令不可嵌套调用".into());
            }
            rpc.validate(&record.package.manifest)?;
        }
        let manifest = &record.package.manifest;
        match (&out.controls, page) {
            (Some(controls), true) => rpc::validate_page(controls, manifest)?,
            (None, false) => (),
            _ => return Err("页面应返回控件列表".into()),
        }
        // A render callback may not recursively invalidate itself or other pages.
        if !out.refresh.is_empty()
            && (!may_refresh
                || out.rpc.is_some()
                || out.refresh.iter().any(|key| {
                    !manifest
                        .contributes
                        .commands
                        .iter()
                        .any(|c| c.command == *key && matches!(c.menu, Menu::View | Menu::WebApp))
                }))
        {
            return Err("只能从命令或事件刷新本扩展已声明的页面".into());
        }
        if out.status.iter().any(|(key, text)| {
            !label(text)
                || !manifest
                    .contributes
                    .commands
                    .iter()
                    .any(|c| c.menu == Menu::StatusBar && c.command == *key)
        }) {
            return Err("状态项未声明或文本无效".into());
        }
        if out.storage != record.storage {
            if !record
                .package
                .manifest
                .permissions
                .contains(&Permission::Storage)
            {
                return Err("未授权扩展存储".into());
            }
            if out.storage.len() > 256
                || out.storage.keys().any(|k| k.is_empty() || k.len() > 128)
                || serde_json::to_vec(&out.storage)
                    .map_err(|e| e.to_string())?
                    .len()
                    > 64 * 1024
            {
                return Err("扩展存储超过配额".into());
            }
            let mut updated = record.clone();
            updated.storage = out.storage.clone();
            self.save(updated)?;
        }
        self.status.retain(|key, _| !owned_by(key, id));
        self.status.extend(out.status.clone());
        self.refresh.extend(
            out.refresh
                .iter()
                .filter(|key| self.pages.contains_key(*key) || self.web_tokens.contains_key(*key))
                .cloned(),
        );
        Ok(out)
    }

    fn call(&mut self, id: &str, args: Value) -> Result<Option<Panel>, String> {
        Ok(self.dispatch(id, args)?.output)
    }

    fn target(&self, caller: &str, command: &str) -> Result<&Installed, String> {
        let (id, _) = command.rsplit_once('.').ok_or("命令格式错误")?;
        let target = self.get(id)?;
        if caller == id || !target.enabled || self.pending.contains_key(id) {
            return Err("目标扩展停用或忙碌".into());
        }
        if !target
            .package
            .manifest
            .contributes
            .commands
            .iter()
            .any(|c| {
                c.command == command && c.export_to.contains(caller) && c.menu != Menu::ChatMessage
            })
        {
            return Err("目标扩展未向本扩展开放该命令".into());
        }
        Ok(target)
    }

    fn exported(
        &mut self,
        caller: &str,
        command: &str,
        args: Value,
        digest: &str,
    ) -> Result<Value, String> {
        let target = self.target(caller, command)?;
        if target.digest != digest {
            return Err("目标扩展已更新".into());
        }
        let id = target.package.manifest.id.clone();
        let result = self
            .activate(&id)
            .and_then(|_| self.dispatch(&id, json!({"op":"export","command":command,"args":args})));
        // Never return private diagnostics or UI output to the calling extension.
        self.report(&id, result)
            .map(|out| out.reply)
            .map_err(|_| "目标命令执行失败".into())
    }

    fn interact(&mut self, id: &str, mut args: Value, mut steps: usize) -> Result<Value, String> {
        let welcome = self.activate(id);
        let welcome = self.report(id, welcome)?;
        loop {
            let result = self.dispatch(id, args);
            let out = self.report(id, result)?;
            let Some(rpc) = out.rpc else {
                return Ok(json!({"id":id, "panel":out.output.or(welcome)}));
            };
            if steps >= MAX_STEPS {
                self.stop(id);
                return Err(format!("单条命令最多发起 {MAX_STEPS} 次宿主请求"));
            }
            steps += 1;
            // Re-check both sides on confirmation. A replacement package may
            // have the same unsigned ID but must not inherit a pending approval.
            let target_digest = if let Rpc::Command { command, .. } = &rpc {
                match self.target(id, command) {
                    Ok(target) => Some(target.digest.clone()),
                    Err(error) => {
                        args = json!({"op":"resume", "error":error});
                        continue;
                    }
                }
            } else {
                None
            };
            let token = uuid::Uuid::new_v4().to_string();
            let mut approval = serde_json::to_value(&rpc).map_err(|e| e.to_string())?;
            approval["token"] = json!(token);
            if let Some(digest) = &target_digest {
                approval["digest"] = json!(digest);
            }
            self.pending.insert(
                id.to_owned(),
                Pending {
                    token,
                    rpc: Some(rpc),
                    target_digest,
                    steps,
                    since: std::time::Instant::now(),
                },
            );
            return Ok(json!({"id":id, "panel":null, "approval":approval}));
        }
    }

    fn pending(&self, id: &str, token: &str) -> Result<&Pending, String> {
        self.pending
            .get(id)
            .filter(|p| p.token == token)
            .ok_or_else(|| "请求已取消或过期".into())
    }

    fn activate(&mut self, id: &str) -> Result<Option<Panel>, String> {
        let record = self.get(id)?;
        if !record.enabled {
            return Err("扩展已停用".into());
        }
        if self.active.contains_key(id) {
            return Ok(None);
        }
        if self.active.len() >= MAX_ACTIVE {
            return Err("已达 8 个常驻扩展上限，请先停用其他扩展".into());
        }
        let manifest = &record.package.manifest;
        let providers = if manifest.permissions.contains(&Permission::Providers) {
            super::provider_list()
        } else {
            Vec::new()
        };
        let args = json!({"op":"activate", "manifest":manifest, "settings":manifest.settings(&record.settings)?,
            "storage":record.storage, "providers":providers});
        let vm = ExtensionRuntime::new(&record.package.script())?;
        self.active.insert(id.to_owned(), vm);
        self.call(id, args)
    }

    fn clear_ui(&mut self, id: &str) {
        self.refresh.retain(|key| !owned_by(key, id));
        self.web_tokens.retain(|key, _| !owned_by(key, id));
        self.pages.retain(|key, _| !owned_by(key, id));
        self.status.retain(|key, _| !owned_by(key, id));
    }

    fn stop(&mut self, id: &str) {
        self.last_event.remove(id);
        self.pending.remove(id);
        if self.active.contains_key(id) {
            // Release the entire context even when deactivate or a disposer fails.
            let _ = self.call(id, json!({"op":"deactivate"}));
            self.active.remove(id);
        }
        self.clear_ui(id);
        self.errors.remove(id);
    }

    fn report<T>(&mut self, id: &str, result: Result<T, String>) -> Result<T, String> {
        if let Err(err) = &result {
            self.clear_ui(id);
            self.active.remove(id);
            self.errors
                .insert(id.to_owned(), err.chars().take(512).collect());
        } else {
            self.errors.remove(id);
        }
        result
    }

    pub(super) fn tick(&mut self) {
        if !self.started {
            return;
        }
        self.expire();
        for (id, task) in self.scheduler.due(std::time::Instant::now()) {
            if !self.pending.contains_key(&id) && !self.errors.contains_key(&id) {
                let _ = self.run_task(&id, &task, "timer", Value::Null);
                break;
            }
        }
    }

    fn run_task(
        &mut self,
        id: &str,
        task: &str,
        trigger: &str,
        payload: Value,
    ) -> Result<(), String> {
        if !self.get(id)?.enabled || self.pending.contains_key(id) {
            return Err("扩展停用或忙碌".into());
        }
        self.scheduler.begin(id, task, trigger == "timer")?;
        let args = json!({"op":"task","task":task,"args":{"trigger":trigger,"payload":payload}});
        let result = self.activate(id).and_then(|_| self.call(id, args));
        self.scheduler
            .finish(id, task, result.as_ref().err().cloned());
        if let Some(panel) = self.report(id, result)? {
            self.last_event.insert(id.into(), panel);
        }
        Ok(())
    }

    fn event_tasks(&mut self, id: &str, event: Event, payload: &Value) {
        if self.errors.contains_key(id) {
            return;
        }
        let Ok(record) = self.get(id) else { return };
        let tasks = self.scheduler.matching(&record.package.manifest, event);
        let trigger = serde_json::to_value(event).unwrap();
        for task in tasks {
            if self
                .run_task(id, &task, trigger.as_str().unwrap(), payload.clone())
                .is_err()
            {
                break;
            }
        }
    }

    pub fn event(&mut self, event: Event, payload: Value) {
        let ids: Vec<_> = self
            .installed
            .iter()
            .filter(|(id, r)| {
                r.enabled
                    && !self.pending.contains_key(*id)
                    && !self.errors.contains_key(*id)
                    && r.package.manifest.activation_events.contains(&event)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let result = self.activate(&id).and_then(|welcome| {
                if event == Event::OnStartupFinished {
                    return Ok(welcome);
                }
                self.call(&id, json!({"op":"event","event":event,"payload":payload}))
                    .map(|panel| panel.or(welcome))
            });
            if let Ok(Some(panel)) = self.report(&id, result) {
                self.last_event.insert(id.clone(), panel);
            }
            self.event_tasks(&id, event, &payload);
        }
    }

    // A mounted page is a snapshot, never a suspended command. While it is
    // open the extension can still handle events and other commands.
    fn render_view(
        &mut self,
        command: String,
        token: Option<String>,
        action: Option<String>,
        values: Values,
    ) -> Result<Value, String> {
        let id = command.rsplit_once('.').ok_or("命令格式错误")?.0;
        let record = self.get(id)?;
        if !record.enabled
            || self.pending.contains_key(id)
            || !record
                .package
                .manifest
                .contributes
                .commands
                .iter()
                .any(|c| c.command == command && c.menu == Menu::View)
        {
            return Err("页面未声明、停用或忙碌".into());
        }
        match (&token, &action) {
            (None, None) if values.is_empty() => (),
            (Some(token), Some(action)) => {
                let previous = self
                    .pages
                    .get(&command)
                    .filter(|p| p.token == *token)
                    .ok_or("页面已过期，请刷新")?;
                rpc::check_fields(&previous.controls, action, &values)?;
            }
            _ => return Err("无效页面操作".into()),
        }
        let result = self.activate(id).and_then(|_| {
            self.dispatch(
                id,
                json!({
                    "op":"view","command":command,"args":{"action":action,"values":values}
                }),
            )
        });
        let controls = self.report(id, result)?.controls.ok_or("页面未返回控件")?;
        let token = uuid::Uuid::new_v4().to_string();
        let page = json!({"token":token,"controls":controls});
        self.pages.insert(command, Page { token, controls });
        Ok(page)
    }

    fn run(
        &mut self,
        command: String,
        message: Option<String>,
        input: Option<String>,
    ) -> Result<Value, String> {
        let id = command.rsplit_once('.').ok_or("命令格式错误")?.0.to_owned();
        if self.pending.contains_key(&id) {
            return Err("该扩展有未完成的请求，请先重新加载扩展".into());
        }
        let m = &self.get(&id)?.package.manifest;
        let cmd = m
            .contributes
            .commands
            .iter()
            .find(|c| c.command == command)
            .ok_or("未声明该命令")?;
        if matches!(cmd.menu, Menu::View | Menu::WebApp) {
            return Err("请通过页面入口打开".into());
        }
        let args = if cmd.menu == Menu::ChatMessage {
            if !m.permissions.contains(&Permission::Selected) {
                return Err("没有所选消息读取权限".into());
            }
            let text = message.ok_or("需要先选择消息")?;
            if text.len() > 256 * 1024 {
                return Err("所选消息超过 256 KiB".into());
            }
            json!({"text":text})
        } else {
            if message.is_some() {
                return Err("只有消息菜单可以读取消息".into());
            }
            if cmd.menu == Menu::Composer {
                if !m.permissions.contains(&Permission::Draft) {
                    return Err("没有草稿读取权限".into());
                }
                let draft = input.ok_or("需要打开聊天输入框")?;
                if draft.len() > 64 * 1024 {
                    return Err("草稿超过 64 KiB".into());
                }
                json!({"draft":draft})
            } else {
                let text = input.unwrap_or_default();
                if text.len() > 8192 {
                    return Err("命令输入超过 8 KiB".into());
                }
                json!({"input":text})
            }
        };
        self.interact(&id, json!({"op":"run","command":command,"args":args}), 0)
    }

    fn expire(&mut self) {
        let expired: Vec<_> = self
            .pending
            .iter()
            .filter(|(_, p)| p.since.elapsed().as_secs() > 300)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.stop(&id);
        }
    }

    pub fn handle(&mut self, request: Request) -> Result<Value, String> {
        self.expire();
        match request {
            Request::Start if !self.started => {
                self.started = true;
                self.event(Event::OnStartupFinished, Value::Null);
            }
            Request::Start | Request::List => (),
            Request::Preview { raw } => {
                let (pkg, digest) = Package::parse(&raw)?;
                return Ok(json!({"manifest":pkg.manifest,"digest":digest}));
            }
            Request::Install { raw, digest } => {
                let (pkg, actual) = Package::parse(&raw)?;
                if digest != actual {
                    return Err("扩展包已变化，请重新确认权限".into());
                }
                let id = pkg.manifest.id.clone();
                if self.installed.len() >= MAX_INSTALLED && !self.installed.contains_key(&id) {
                    return Err("最多安装 32 个扩展".into());
                }
                self.check_bindings(&pkg.manifest)?;
                // A local package has no publisher identity. Do not silently pass old data to new code.
                let record = Installed {
                    package: pkg,
                    digest,
                    enabled: true,
                    paused: BTreeSet::new(),
                    settings: Data::new(),
                    storage: Data::new(),
                };
                self.stop(&id);
                resources::purge(&self.dir, &id)?;
                self.save(record)?;
                self.start_if_requested(&id);
            }
            Request::Toggle { id, enabled } => {
                if enabled {
                    self.check_bindings(&self.get(&id)?.package.manifest)?;
                }
                self.stop(&id);
                let mut record = self.get(&id)?.clone();
                record.enabled = enabled;
                self.save(record)?;
                self.start_if_requested(&id);
            }
            Request::Configure { id, settings } => {
                let settings = self.get(&id)?.package.manifest.settings(&settings)?;
                self.stop(&id);
                let mut record = self.get(&id)?.clone();
                record.settings = settings;
                self.save(record)?;
                self.start_if_requested(&id);
            }
            Request::Reload { id } => {
                self.stop(&id);
                let result = self.activate(&id);
                if let Ok(Some(panel)) = self.report(&id, result) {
                    self.last_event.insert(id, panel);
                }
            }
            Request::Uninstall { id } => {
                self.get(&id)?;
                self.stop(&id);
                self.scheduler.remove(&id);
                resources::purge(&self.dir, &id)?;
                fs::remove_file(self.dir.join(format!("{id}.json"))).map_err(|e| e.to_string())?;
                self.installed.remove(&id);
            }
            Request::RunTask { id, task } => self.run_task(&id, &task, "manual", Value::Null)?,
            Request::PauseTask { id, task, paused } => {
                let mut r = self.get(&id)?.clone();
                if !r.enabled
                    || !r
                        .package
                        .manifest
                        .contributes
                        .tasks
                        .iter()
                        .any(|t| t.id == task)
                {
                    return Err("无效任务".into());
                }
                if paused {
                    r.paused.insert(task.clone());
                } else {
                    r.paused.remove(&task);
                }
                self.save(r)?;
                self.scheduler.pause(&id, &task, paused)?;
            }
            Request::WebApp { command } => {
                let id = command.rsplit_once('.').ok_or("页面 ID 无效")?.0;
                let r = self.get(id)?;
                if !r.enabled {
                    return Err("页面已停用".into());
                }
                let app = r.package.web_apps.get(&command).ok_or("未声明此页面")?;
                let token = uuid::Uuid::new_v4().to_string();
                let page = json!({"token":token,"js":app.js,"css":app.css});
                self.web_tokens.insert(command, token);
                return Ok(page);
            }
            Request::WebRequest {
                command,
                token,
                data,
            } => {
                let id = command.rsplit_once('.').ok_or("页面 ID 无效")?.0;
                if self.web_tokens.get(&command) != Some(&token)
                    || self.pending.contains_key(id)
                    || serde_json::to_vec(&data).map_err(|e| e.to_string())?.len() > 64 * 1024
                {
                    return Err("页面失效、忙碌或消息超过 64 KiB".into());
                }
                let result = self.activate(id).and_then(|_| {
                    self.dispatch(id, json!({"op":"app","command":command,"args":data}))
                });
                return self.report(id, result).map(|o| o.reply);
            }
            Request::ApproveService { id, token } => {
                let pending = self.pending(&id, &token)?;
                if !matches!(&pending.rpc, Some(Rpc::Service { .. })) {
                    return Err("请求类型不匹配".into());
                }
                let pending = self.pending.remove(&id).ok_or("请求已过期")?;
                let Some(Rpc::Service { call }) = pending.rpc else {
                    unreachable!()
                };
                let args = match self.service(&id, call) {
                    Ok(value) => json!({"op":"resume","value":value}),
                    Err(e) => json!({"op":"resume","error":e}),
                };
                return self.interact(&id, args, pending.steps);
            }
            Request::Run {
                command,
                message,
                input,
            } => return self.run(command, message, input),
            Request::Approve { .. } => return Err("需要由管理页面确认".into()),
            Request::RenderView {
                command,
                token,
                action,
                values,
            } => return self.render_view(command, token, action, values),
            Request::SubmitView {
                id,
                token,
                action,
                values,
            } => {
                let pending = self.pending(&id, &token)?;
                pending
                    .rpc
                    .as_ref()
                    .ok_or("请求已处理")?
                    .check_view(&action, &values)?;
                let steps = pending.steps;
                self.pending.remove(&id);
                return self.interact(
                    &id,
                    json!({"op":"resume","value":{"action":action,"values":values}}),
                    steps,
                );
            }
            Request::ApproveCommand { id, token } => {
                let pending = self.pending(&id, &token)?;
                let Some(Rpc::Command { command, args }) = &pending.rpc else {
                    return Err("请求类型不匹配".into());
                };
                let (command, args, digest, steps) = (
                    command.clone(),
                    args.clone(),
                    pending.target_digest.clone().ok_or("缺少目标摘要")?,
                    pending.steps,
                );
                self.pending.remove(&id);
                let next = match self.exported(&id, &command, args, &digest) {
                    Ok(value) => json!({"op":"resume","value":value}),
                    Err(error) => json!({"op":"resume","error":error}),
                };
                return self.interact(&id, next, steps);
            }
            Request::Take { id, token } => {
                let pending = self
                    .pending
                    .get_mut(&id)
                    .filter(|p| p.token == token)
                    .ok_or("请求已过期")?;
                let Some(Rpc::Agent { prompt }) = &pending.rpc else {
                    return Err("请求类型不匹配或已处理".into());
                };
                let prompt = prompt.clone();
                pending.rpc = None;
                pending.since = std::time::Instant::now();
                return Ok(Value::String(prompt));
            }
            Request::Cancel { id, token } => {
                if self.pending.get(&id).is_some_and(|p| p.token == token) {
                    self.stop(&id);
                }
                return Ok(Value::Null);
            }
            Request::Resume { id, token, text } => {
                if !self
                    .pending
                    .get(&id)
                    .is_some_and(|p| p.token == token && p.rpc.is_none())
                {
                    return Err("请求已取消或过期".into());
                }
                let steps = self.pending.remove(&id).ok_or("请求已过期")?.steps;
                if text.len() > 256 * 1024 {
                    self.stop(&id);
                    return Err("Agent 回复超过 256 KiB".into());
                }
                return self.interact(&id, json!({"op":"resume","value":{"text":text}}), steps);
            }
            Request::AccountChanged { provider } => {
                self.event(
                    Event::OnDidChangeActiveAccount,
                    json!({"providerId":provider}),
                );
                return Ok(Value::Null);
            }
        }
        let items: Vec<_> = self
            .installed
            .iter()
            .map(|(id, r)| {
                json!({
                    "manifest":r.package.manifest, "digest":r.digest, "enabled":r.enabled,
                    "active":self.active.contains_key(id), "error":self.errors.get(id),
                    "lastEvent":self.last_event.get(id), "tasks":self.scheduler.list(id),
                    "settings":r.package.manifest.settings(&r.settings).unwrap_or_default()
                })
            })
            .collect();
        Ok(json!({"items":items,"status":self.status}))
    }

    fn start_if_requested(&mut self, id: &str) {
        self.scheduler.remove(id);
        if let Some(r) = self.installed.get(id).filter(|r| r.enabled) {
            self.scheduler.arm(&r.package.manifest, &r.paused);
        }
        if self.installed.get(id).is_some_and(|r| {
            r.enabled
                && r.package
                    .manifest
                    .activation_events
                    .contains(&Event::OnStartupFinished)
        }) {
            let result = self.activate(id);
            if let Ok(Some(panel)) = self.report(id, result) {
                self.last_event.insert(id.to_string(), panel);
            }
            self.event_tasks(id, Event::OnStartupFinished, &Value::Null);
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        for id in self.active.keys().cloned().collect::<Vec<_>>() {
            self.stop(&id);
        }
    }
}
