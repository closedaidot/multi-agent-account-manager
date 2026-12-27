//! The manager can answer a suspended command, but cannot change its request
//! or synthesize a response from another extension or Agent.
use super::manifest::{label, token, Manifest, Menu, Permission};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MAX_STEPS: usize = 32;
pub(super) type Values = BTreeMap<String, String>;

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Rpc {
    Service {
        call: super::service::Call,
    },
    Agent {
        prompt: String,
    },
    Command {
        command: String,
        args: Value,
    },
    View {
        title: String,
        controls: Vec<Control>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Control {
    Heading {
        text: String,
    },
    Text {
        text: String,
    },
    Input {
        key: String,
        label: String,
        #[serde(default)]
        value: String,
        #[serde(default)]
        multiline: bool,
    },
    Select {
        key: String,
        label: String,
        options: Vec<String>,
        value: String,
    },
    Button {
        key: String,
        label: String,
    },
    Command {
        command: String,
        label: String,
    },
    Element {
        tag: String,
        #[serde(default)]
        style: BTreeMap<String, String>,
        controls: Vec<Control>,
    },
    Section {
        label: String,
        controls: Vec<Control>,
    },
}

// No attributes, URLs, position, arbitrary CSS, or executable markup.
fn presentation(tag: &str, style: &BTreeMap<String, String>) -> bool {
    matches!(
        tag,
        "div"
            | "article"
            | "section"
            | "header"
            | "footer"
            | "aside"
            | "ul"
            | "ol"
            | "li"
            | "blockquote"
            | "pre"
            | "table"
            | "thead"
            | "tbody"
            | "tr"
            | "th"
            | "td"
    ) && style.iter().all(|(name, value)| {
        matches!(
            name.as_str(),
            "display"
                | "flex"
                | "flex-direction"
                | "flex-wrap"
                | "gap"
                | "align-items"
                | "justify-content"
                | "grid-template-columns"
                | "grid-column"
                | "padding"
                | "margin"
                | "border"
                | "border-radius"
                | "color"
                | "background-color"
                | "font-size"
                | "font-weight"
                | "text-align"
                | "line-height"
                | "width"
                | "max-width"
        ) && value.len() <= 96
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" #%.,()-".contains(&b))
            && !value.to_ascii_lowercase().contains("url")
    })
}

pub(super) fn validate_page(controls: &[Control], manifest: &Manifest) -> Result<(), String> {
    validate_controls(controls, 0, &mut 256, &mut BTreeSet::new(), Some(manifest))
}

fn validate_controls<'a>(
    controls: &'a [Control],
    depth: usize,
    remaining: &mut usize,
    keys: &mut BTreeSet<&'a str>,
    page: Option<&Manifest>,
) -> Result<(), String> {
    if depth > if page.is_some() { 8 } else { 3 }
        || controls.is_empty()
        || controls.len() > *remaining
    {
        return Err("控件超限或存在空分组（页面 256 个、8 层，弹窗 64 个、3 层）".into());
    }
    *remaining -= controls.len();
    for control in controls {
        let valid = match control {
            Control::Heading { text } => label(text),
            Control::Text { text } => text.len() <= 32 * 1024,
            Control::Input {
                key,
                label: name,
                value,
                ..
            } => token(key) && keys.insert(key) && label(name) && value.len() <= 8192,
            Control::Select {
                key,
                label: name,
                options,
                value,
            } => {
                token(key)
                    && keys.insert(key)
                    && label(name)
                    && options.len() <= 32
                    && options.iter().all(|o| label(o))
                    && options.contains(value)
            }
            Control::Button { key, label: name } => token(key) && keys.insert(key) && label(name),
            Control::Command {
                command,
                label: name,
            } => {
                label(name)
                    && page.is_some_and(|m| {
                        m.contributes.commands.iter().any(|c| {
                            c.command == *command
                                && !matches!(
                                    c.menu,
                                    Menu::ChatMessage | Menu::Composer | Menu::View | Menu::WebApp
                                )
                        })
                    })
            }
            Control::Element {
                tag,
                style,
                controls,
            } => {
                validate_controls(controls, depth + 1, remaining, keys, page)?;
                presentation(tag, style)
            }
            Control::Section {
                label: name,
                controls,
            } => {
                validate_controls(controls, depth + 1, remaining, keys, page)?;
                label(name)
            }
        };
        if !valid {
            return Err("面板控件无效或键名重复".into());
        }
    }
    Ok(())
}

fn verify_fields(
    controls: &[Control],
    action: &str,
    values: &Values,
    fields: &mut usize,
) -> Result<bool, String> {
    let mut found = false;
    for c in controls {
        match c {
            Control::Button { key, .. } => found |= key == action,
            Control::Input { key, .. } => {
                *fields += 1;
                if !values.get(key).is_some_and(|s| s.len() <= 8192) {
                    return Err("面板输入缺失或超过 8 KiB".into());
                }
            }
            Control::Select { key, options, .. } => {
                *fields += 1;
                if !values.get(key).is_some_and(|s| options.contains(s)) {
                    return Err("面板选项无效".into());
                }
            }
            Control::Section { controls, .. } | Control::Element { controls, .. } => {
                found |= verify_fields(controls, action, values, fields)?
            }
            _ => {}
        }
    }
    Ok(found)
}

impl Rpc {
    pub fn validate(&self, manifest: &Manifest) -> Result<(), String> {
        let permitted = |p| manifest.permissions.contains(&p);
        match self {
            Self::Service { call } => {
                call.validate(manifest)?;
                if !call.approve() {
                    return Err("无效审批请求".into());
                }
            }
            Self::Agent { prompt } => {
                if !permitted(Permission::Invoke)
                    || prompt.trim().is_empty()
                    || prompt.len() > 64 * 1024
                {
                    return Err("未授权调用 Agent，或提示词为空、超过 64 KiB".into());
                }
            }
            Self::Command { command, args } => {
                if !permitted(Permission::Call)
                    || !manifest.imports.contains(command)
                    || serde_json::to_vec(args).map_err(|e| e.to_string())?.len() > 16 * 1024
                {
                    return Err("跨扩展命令未授权或参数超过 16 KiB".into());
                }
            }
            Self::View { title, controls } => {
                if !permitted(Permission::Webview)
                    || !label(title)
                    || !controls.iter().any(|c| matches!(c, Control::Button { .. }))
                {
                    return Err("面板需要 window.webview 权限、标题和顶层按钮".into());
                }
                let mut count = 64;
                validate_controls(controls, 0, &mut count, &mut BTreeSet::new(), None)?;
            }
        }
        Ok(())
    }

    pub fn check_view(&self, action: &str, values: &Values) -> Result<(), String> {
        let Self::View { controls, .. } = self else {
            return Err("请求类型不匹配".into());
        };
        check_fields(controls, action, values)
    }
}

pub(super) fn check_fields(
    controls: &[Control],
    action: &str,
    values: &Values,
) -> Result<(), String> {
    let mut fields = 0;
    if !verify_fields(controls, action, values, &mut fields)?
        || fields != values.len()
        || values.values().map(String::len).sum::<usize>() > 32 * 1024
    {
        return Err("面板操作无效或输入总计超过 32 KiB".into());
    }
    Ok(())
}
