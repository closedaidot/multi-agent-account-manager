//! The only adapter between extension service calls and the account manager.
//! Do not serialize a manager snapshot, a provider record or a chat directly.
use crate::{
    providers::ProviderId,
    session_manager::{ManagerSnapshot, SessionManager},
    storage::{AccountKey, GroupWorkflowMode, MAX_GROUP_RELAY_HOPS},
    workbench::{Call, Conversation, Key, Workbench},
};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{AppHandle, Manager};

fn member(k: Key) -> Result<AccountKey, String> {
    Ok(AccountKey {
        provider_id: ProviderId::parse(&k.provider_id).ok_or("无效的服务标识")?,
        uuid: k.uuid,
    })
}

pub async fn execute(
    app: &AppHandle,
    mgr: &Arc<SessionManager>,
    call: Call,
) -> Result<Value, String> {
    use Call::*;
    // Calls which cause side effects are only dispatched after the manager
    // redeems the pending approval for this exact typed payload.
    match call {
        SwitchAccount { account } => {
            let snapshot = mgr
                .switch_account(app, &account.provider_id, &account.uuid)
                .await?;
            mgr.emit_snapshot(app, &snapshot);
        }
        SwitchTopic { account, topic_id } => {
            mgr.switch_direct_chat_topic(app, &account.provider_id, &account.uuid, &topic_id)
                .await?;
        }
        SendMessage { conversation, text } => {
            if text.trim().is_empty() || text.chars().count() > 60000 {
                return Err("消息长度无效".into());
            }
            let (scope, snapshot) = match conversation {
                Conversation::Direct { account, topic_id } => {
                    if topic_id.is_some() {
                        return Err("只能向当前话题发送消息".into());
                    }
                    let snapshot = mgr
                        .send_direct_message(app, &account.provider_id, &account.uuid, &text, None)
                        .await?;
                    ("direct", snapshot)
                }
                Conversation::Group { group_id } => {
                    let snapshot = mgr
                        .send_group_message(
                            app,
                            group_id,
                            text.clone(),
                            None,
                            None,
                            None,
                            None,
                            None,
                        )
                        .await?;
                    ("group", snapshot)
                }
            };
            mgr.emit_snapshot(app, &snapshot);
            app.state::<Workbench>().sent(scope, &text);
        }
        OpenGroup { group_id } => {
            if group_id.trim().is_empty() {
                return Err("群聊 ID 为空".into());
            }
            let snapshot = mgr.select_group_chat(app, Some(group_id)).await?;
            mgr.emit_snapshot(app, &snapshot);
        }
        CreateGroup { name, members } => {
            let members = members
                .into_iter()
                .map(member)
                .collect::<Result<Vec<_>, _>>()?;
            let snap = mgr.create_group_chat(app, name, members).await?;
            mgr.emit_snapshot(app, &snap);
            return Ok(json!(snap.active_group_id));
        }
        SetWorkflow {
            group_id,
            mode,
            max_hops,
            commander,
        } => {
            let mode: GroupWorkflowMode =
                serde_json::from_value(json!(mode)).map_err(|_| "无效的工作流")?;
            if !(1..=MAX_GROUP_RELAY_HOPS).contains(&max_hops) {
                return Err("接力轮数超出范围".into());
            }
            let snapshot = mgr
                .update_group_workflow(
                    group_id,
                    mode,
                    max_hops,
                    commander.map(member).transpose()?,
                    None,
                    None,
                    None,
                )
                .await?;
            mgr.emit_snapshot(app, &snapshot);
        }
        SaveNote {
            id,
            title,
            text,
            tags,
            pinned,
        } => {
            let snapshot = mgr.get_snapshot().await;
            if let Some(key) = &id {
                if key.trim().is_empty() || !snapshot.notes.iter().any(|n| n.id == *key) {
                    return Err("笔记不存在".into());
                }
            } else if snapshot.notes.len() >= 500 {
                return Err("笔记已满".into());
            }
            let key = id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            mgr.upsert_note(app, Some(&key), &title, &text, tags, pinned, None)
                .await?;
            return Ok(json!(key));
        }
        read => return project(&mgr.get_snapshot().await, read),
    }
    Ok(Value::Null)
}

// Project individual fields so adding a field to the manager model never
// implicitly gives extensions access to it.
fn project(snapshot: &ManagerSnapshot, call: Call) -> Result<Value, String> {
    use Call::*;
    let result = match call {
        Accounts => Value::Array(
            snapshot
                .accounts
                .iter()
                .map(|a| {
                    let active = snapshot
                        .active_account
                        .as_ref()
                        .is_some_and(|k| k.uuid == a.uuid && k.provider_id == a.provider_id);
                    json!({
                        "providerId": a.provider_id, "uuid": a.uuid,
                        "alias": a.alias, "active": active
                    })
                })
                .collect(),
        ),
        Sessions => Value::Array(
            snapshot
                .cue_direct_chats
                .iter()
                .map(|c| {
                    let archived = c
                        .archived_topics
                        .iter()
                        .map(|t| json!({"id": t.id, "title": t.title}))
                        .collect::<Vec<_>>();
                    json!({
                        "account": {
                            "providerId": c.provider_id.as_ref().map_or("cue", ProviderId::as_str),
                            "uuid": c.account_uuid
                        },
                        "activeTopicId": c.active_topic_id,
                        "title": c.active_topic_title,
                        "archived": archived
                    })
                })
                .collect(),
        ),
        Messages {
            conversation,
            limit,
            offset,
        } => {
            let messages = match conversation {
                Conversation::Direct { account, topic_id } => {
                    let chat = snapshot
                        .cue_direct_chats
                        .iter()
                        .find(|c| {
                            c.provider_id.as_ref().map_or("cue", ProviderId::as_str)
                                == account.provider_id
                                && c.account_uuid == account.uuid
                        })
                        .ok_or("会话不存在")?;
                    match topic_id {
                        Some(id) if Some(&id) != chat.active_topic_id.as_ref() => {
                            let topic = chat
                                .archived_topics
                                .iter()
                                .find(|t| t.id == id)
                                .ok_or("话题不存在")?;
                            &topic.messages
                        }
                        _ => &chat.messages,
                    }
                }
                Conversation::Group { group_id } => {
                    let group = snapshot
                        .group_chats
                        .iter()
                        .find(|g| g.id == group_id)
                        .ok_or("群聊不存在")?;
                    &group.messages
                }
            };
            let page = messages
                .iter()
                .rev()
                .skip(offset.unwrap_or(0))
                .take(limit.unwrap_or(10).clamp(1, 50))
                .map(|msg| {
                    json!({
                        "id": msg.id, "role": msg.role,
                        "text": msg.content, "createdAtMs": msg.created_at_ms
                    })
                })
                .collect();
            Value::Array(page)
        }
        Groups => Value::Array(
            snapshot
                .group_chats
                .iter()
                .map(|g| {
                    json!({
                        "id": g.id, "name": g.name, "members": g.members,
                        "active": snapshot.active_group_id.as_ref() == Some(&g.id)
                    })
                })
                .collect(),
        ),
        Workflow { group_id } => {
            let g = snapshot
                .group_chats
                .iter()
                .find(|g| g.id == group_id)
                .ok_or("群聊不存在")?;
            json!({
                "groupId": g.id, "mode": g.workflow_mode,
                "maxHops": g.max_relay_hops, "commander": g.commander
            })
        }
        Notes => Value::Array(
            snapshot
                .notes
                .iter()
                .map(|n| {
                    json!({
                        "id": n.id, "title": n.title,
                        "pinned": n.pinned, "updatedAtMs": n.updated_at_ms
                    })
                })
                .collect(),
        ),
        ReadNote { id } => {
            let n = snapshot
                .notes
                .iter()
                .find(|n| n.id == id)
                .ok_or("笔记不存在")?;
            json!({
                "id": n.id, "title": n.title, "text": n.content, "tags": n.tags,
                "pinned": n.pinned, "updatedAtMs": n.updated_at_ms
            })
        }
        _ => return Err("不支持的宿主操作".into()),
    };
    Ok(result)
}
