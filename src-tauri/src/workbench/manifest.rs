use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

use super::preflight;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WebApp {
    pub js: String,
    #[serde(default)]
    pub css: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub title: String,
    pub interval_seconds: Option<u32>,
    #[serde(default)]
    pub events: BTreeSet<Event>,
}

pub type Data = BTreeMap<String, Value>;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub manifest: Manifest,
    pub code: String,
    #[serde(default, rename = "webApps")]
    pub web_apps: BTreeMap<String, WebApp>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub schema: String,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub permissions: BTreeSet<Permission>,
    #[serde(default)]
    pub activation_events: BTreeSet<Event>,
    #[serde(default)]
    pub imports: BTreeSet<String>,
    #[serde(default)]
    pub http_origins: BTreeSet<String>,
    pub contributes: Contributions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum Permission {
    #[serde(rename = "chat.readSelectedMessage")]
    Selected,
    #[serde(rename = "chat.readDraft")]
    Draft,
    #[serde(rename = "chat.readSentMessages")]
    Sent,
    #[serde(rename = "chat.readReceivedMessages")]
    Received,
    #[serde(rename = "accounts.readActiveProvider")]
    Account,
    #[serde(rename = "agents.invoke")]
    Invoke,
    #[serde(rename = "agents.listProviders")]
    Providers,
    #[serde(rename = "commands.call")]
    Call,
    #[serde(rename = "window.webview")]
    Webview,
    #[serde(rename = "storage")]
    Storage,
    #[serde(rename = "accounts.read")]
    Accounts,
    #[serde(rename = "accounts.switch")]
    Switch,
    #[serde(rename = "sessions.read")]
    Sessions,
    #[serde(rename = "sessions.switch")]
    Topic,
    #[serde(rename = "messages.read")]
    Messages,
    #[serde(rename = "messages.send")]
    Send,
    #[serde(rename = "groups.read")]
    Groups,
    #[serde(rename = "groups.manage")]
    ManageGroups,
    #[serde(rename = "notes.read")]
    Notes,
    #[serde(rename = "notes.write")]
    SaveNote,
    #[serde(rename = "workflows.read")]
    Workflow,
    #[serde(rename = "workflows.write")]
    SetWorkflow,
    #[serde(rename = "net.http")]
    Http,
    #[serde(rename = "files.read")]
    ReadFiles,
    #[serde(rename = "files.write")]
    WriteFiles,
    #[serde(rename = "database")]
    Database,
    #[serde(rename = "tasks.background")]
    Tasks,
    #[serde(rename = "window.webApp")]
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Event {
    OnStartupFinished,
    OnDidSendMessage,
    OnDidReceiveMessage,
    OnDidChangeActiveAccount,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Contributions {
    #[serde(default)]
    pub commands: Vec<Command>,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub configuration: Vec<Setting>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Menu {
    CommandPalette,
    ChatMessage,
    Sidebar,
    View,
    WebApp,
    Composer,
    StatusBar,
    Tool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub command: String,
    pub title: String,
    pub menu: Menu,
    #[serde(default)]
    pub keybinding: Option<String>,
    #[serde(default, rename = "exportTo")]
    pub export_to: BTreeSet<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub key: String,
    pub title: String,
    pub default: Value,
}

pub(super) fn token(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

pub(super) fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 60 && !s.chars().any(char::is_control)
}

impl Setting {
    pub fn accepts(&self, value: &Value) -> bool {
        match &self.default {
            Value::String(_) => value.as_str().is_some_and(|s| s.len() <= 1024),
            Value::Bool(_) => value.is_boolean(),
            Value::Number(_) => value.as_i64().is_some_and(|n| i32::try_from(n).is_ok()),
            _ => false,
        }
    }
}

fn extension_id(id: &str) -> bool {
    id.split_once('.')
        .is_some_and(|(a, b)| token(a) && token(b) && a != "official")
}

impl Manifest {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != "diehao.extension/1"
            || !extension_id(&self.id)
            || !label(&self.name)
            || self.description.len() > 1024
            || self.version.split('.').count() != 3
            || !self
                .version
                .split('.')
                .all(|v| v.parse::<u32>().is_ok_and(|n| n.to_string() == v))
        {
            return Err("扩展格式错误，请检查 schema、作者.名称、版本及描述".into());
        }
        if self.activation_events.contains(&Event::OnDidSendMessage)
            && !self.permissions.contains(&Permission::Sent)
            || self.activation_events.contains(&Event::OnDidReceiveMessage)
                && !self.permissions.contains(&Permission::Received)
            || self
                .activation_events
                .contains(&Event::OnDidChangeActiveAccount)
                && !self.permissions.contains(&Permission::Account)
        {
            return Err("扩展没有声明事件所需的权限".into());
        }
        if self.imports.len() > 32
            || self.imports.is_empty() == self.permissions.contains(&Permission::Call)
            || self.imports.iter().any(|name| {
                !name
                    .rsplit_once('.')
                    .is_some_and(|(id, cmd)| extension_id(id) && id != self.id && token(cmd))
            })
        {
            return Err("跨扩展命令需要 commands.call 权限和 1 至 32 个有效的 imports 命令".into());
        }
        let contributions = &self.contributes;
        if self.http_origins.is_empty() == self.permissions.contains(&Permission::Http)
            || self.http_origins.len() > 12
            || self
                .http_origins
                .iter()
                .any(|o| !super::resources::valid_origin(o))
        {
            return Err(
                "net.http 需要 1 至 12 个明确的 HTTPS 来源，例如 https://example.org".into(),
            );
        }
        let mut task_ids = BTreeSet::new();
        if contributions.tasks.len() > 8
            || contributions.tasks.is_empty() == self.permissions.contains(&Permission::Tasks)
            || contributions.tasks.iter().any(|task| {
                !token(&task.id)
                    || !label(&task.title)
                    || !task_ids.insert(&task.id)
                    || task
                        .interval_seconds
                        .is_some_and(|n| !(10..=604800).contains(&n))
                    || !task.events.is_subset(&self.activation_events)
            })
        {
            return Err("后台任务需要 tasks.background 权限、唯一 ID、10 秒至 7 天的可选周期和已授权事件，最多 8 项".into());
        }
        if contributions.commands.len() > 32
            || contributions.configuration.len() > 16
            || contributions.commands.is_empty()
                && contributions.tasks.is_empty()
                && self.activation_events.is_empty()
        {
            return Err("需要声明命令或激活事件，最多 32 个命令和 16 项设置".into());
        }
        let mut keys = BTreeSet::new();
        let mut bindings = BTreeSet::new();
        for c in &contributions.commands {
            if !c
                .command
                .strip_prefix(&format!("{}.", self.id))
                .is_some_and(token)
                || !keys.insert(&c.command)
                || !label(&c.title)
            {
                return Err(format!("命令无效或重复，命令 ID 应为 {}.小写名称", self.id));
            }
            if c.menu == Menu::ChatMessage && !self.permissions.contains(&Permission::Selected) {
                return Err("消息菜单需要 chat.readSelectedMessage 权限".into());
            }
            if c.menu == Menu::WebApp && !self.permissions.contains(&Permission::App) {
                return Err("独立页面需要 window.webApp 权限".into());
            }
            if c.menu == Menu::View && !self.permissions.contains(&Permission::Webview) {
                return Err("工作台页面需要 window.webview 权限".into());
            }
            if c.menu == Menu::Composer && !self.permissions.contains(&Permission::Draft) {
                return Err("输入框菜单需要 chat.readDraft 权限".into());
            }
            if c.export_to.len() > 32
                || !c.export_to.is_empty()
                    && matches!(
                        c.menu,
                        Menu::ChatMessage | Menu::Composer | Menu::View | Menu::WebApp
                    )
                || c.export_to
                    .iter()
                    .any(|id| !extension_id(id) || id == &self.id)
            {
                return Err("exportTo 需要明确指定其他扩展 ID，消息、输入框和页面不可导出".into());
            }
            if let Some(binding) = &c.keybinding {
                if matches!(c.menu, Menu::ChatMessage | Menu::Composer)
                    || !bindings.insert(binding)
                    || !binding
                        .strip_prefix("Alt+Shift+")
                        .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_uppercase())
                {
                    return Err(
                        "快捷键应为 Alt+Shift+大写字母，不可重复或绑定消息、输入框菜单".into(),
                    );
                }
            }
        }
        for field in &contributions.configuration {
            if !token(&field.key)
                || !keys.insert(&field.key)
                || !label(&field.title)
                || !field.accepts(&field.default)
            {
                return Err("配置项无效或重复".into());
            }
        }
        Ok(())
    }

    pub fn settings(&self, values: &Data) -> Result<Data, String> {
        let mut result = Data::new();
        for field in &self.contributes.configuration {
            let value = values.get(&field.key).unwrap_or(&field.default);
            if !field.accepts(value) {
                return Err(format!("配置项 {} 格式错误", field.key));
            }
            result.insert(field.key.clone(), value.clone());
        }
        if values.keys().any(|k| !result.contains_key(k)) {
            return Err("未知配置项".into());
        }
        Ok(result)
    }
}

impl Package {
    pub fn validate(&self) -> Result<(), String> {
        self.manifest.validate()?;
        let mut names = self
            .manifest
            .contributes
            .commands
            .iter()
            .filter(|c| c.menu == Menu::WebApp)
            .map(|c| &c.command)
            .collect::<Vec<_>>();
        names.sort();
        if names.len() > 4
            || names != self.web_apps.keys().collect::<Vec<_>>()
            || self
                .web_apps
                .values()
                .any(|a| a.js.trim().is_empty() || a.js.len() + a.css.len() > 1536 * 1024)
        {
            return Err("页面资源与清单不一致，最多 4 个页面，单页不得超过 1.5 MiB".into());
        }
        Ok(())
    }
    pub fn parse(raw: &str) -> Result<(Self, String), String> {
        if raw.len() > 2 * 1024 * 1024 {
            return Err("扩展包超过 2 MiB".into());
        }
        let pkg: Self = serde_json::from_str(raw).map_err(|e| format!("扩展包格式错误：{e}"))?;
        pkg.validate()?;
        if pkg.web_apps.is_empty() && raw.len() > 256 * 1024 {
            return Err("普通扩展包超过 256 KiB".into());
        }
        // Preflight compiles only. Never run top-level extension code before consent.
        preflight(&pkg.script())?;
        Ok((pkg, format!("{:x}", Sha256::digest(raw.as_bytes()))))
    }

    pub fn script(&self) -> String {
        format!(
            "{}\n(function(require, module, exports) {{\n{}\n}});",
            // Keep the original 120 KiB guest budget as the SDK grows.
            include_str!("bootstrap.js")
                .lines()
                .map(str::trim_start)
                .filter(|line| !line.is_empty() && !line.starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n"),
            self.code
        )
    }
}
