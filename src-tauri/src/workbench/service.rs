//! Capabilities shared by commands, isolated page handlers and scheduled tasks.
//! Names, permissions, approval requirements and argument shapes are host-owned.
use super::manifest::{Manifest, Permission};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Key {
    pub provider_id: String,
    pub uuid: String,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(
    tag = "scope",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Conversation {
    Direct {
        account: Key,
        topic_id: Option<String>,
    },
    Group {
        group_id: String,
    },
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Call {
    Accounts,
    SwitchAccount {
        account: Key,
    },
    Sessions,
    SwitchTopic {
        account: Key,
        topic_id: String,
    },
    Messages {
        conversation: Conversation,
        limit: Option<usize>,
        offset: Option<usize>,
    },
    SendMessage {
        conversation: Conversation,
        text: String,
    },
    Groups,
    OpenGroup {
        group_id: String,
    },
    CreateGroup {
        name: String,
        members: Vec<Key>,
    },
    Notes,
    ReadNote {
        id: String,
    },
    SaveNote {
        id: Option<String>,
        title: String,
        text: String,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        pinned: bool,
    },
    Workflow {
        group_id: String,
    },
    SetWorkflow {
        group_id: String,
        mode: String,
        max_hops: u8,
        commander: Option<Key>,
    },
    Http {
        url: String,
        method: Option<String>,
        body: Option<String>,
        content_type: Option<String>,
    },
    ListFiles,
    ReadFile {
        name: String,
    },
    WriteFile {
        name: String,
        text: String,
    },
    RemoveFile {
        name: String,
    },
    DbGet {
        collection: String,
        key: String,
    },
    DbPut {
        collection: String,
        key: String,
        value: Value,
    },
    DbDelete {
        collection: String,
        key: String,
    },
    DbScan {
        collection: String,
        after: Option<String>,
        limit: Option<usize>,
    },
    Schedule {
        task: String,
        delay_seconds: u32,
    },
    CancelTask {
        task: String,
    },
}

impl Call {
    pub(super) fn approve(&self) -> bool {
        use Call::*;
        matches!(
            self,
            SwitchAccount { .. }
                | SwitchTopic { .. }
                | SendMessage { .. }
                | OpenGroup { .. }
                | CreateGroup { .. }
                | SaveNote { .. }
                | SetWorkflow { .. }
        )
    }

    pub(super) fn validate(&self, m: &Manifest) -> Result<(), String> {
        use Call::*;
        let permission = match self {
            Accounts => Permission::Accounts,
            SwitchAccount { .. } => Permission::Switch,
            Sessions => Permission::Sessions,
            SwitchTopic { .. } => Permission::Topic,
            Messages { .. } => Permission::Messages,
            SendMessage { .. } => Permission::Send,
            Groups => Permission::Groups,
            OpenGroup { .. } | CreateGroup { .. } => Permission::ManageGroups,
            Notes | ReadNote { .. } => Permission::Notes,
            SaveNote { .. } => Permission::SaveNote,
            Workflow { .. } => Permission::Workflow,
            SetWorkflow { .. } => Permission::SetWorkflow,
            Http { .. } => Permission::Http,
            ListFiles | ReadFile { .. } => Permission::ReadFiles,
            WriteFile { .. } | RemoveFile { .. } => Permission::WriteFiles,
            DbGet { .. } | DbPut { .. } | DbDelete { .. } | DbScan { .. } => Permission::Database,
            Schedule { .. } | CancelTask { .. } => Permission::Tasks,
        };
        if !m.permissions.contains(&permission) {
            return Err(format!(
                "缺少权限 {}",
                serde_json::to_value(permission).unwrap()
            ));
        }
        if serde_json::to_vec(self).map_err(|e| e.to_string())?.len() > 64 * 1024 {
            return Err("单次宿主请求不得超过 64 KiB".into());
        }
        Ok(())
    }
}

pub(super) type Backend = Box<dyn Fn(Call) -> Result<Value, String> + Send>;
