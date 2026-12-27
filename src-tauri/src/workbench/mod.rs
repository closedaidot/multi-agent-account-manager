//! Workbench extensions are independent of account providers. Each QuickJS
//! context is owned by a desktop child or a bounded worker on mobile.
mod host;
mod manifest;
mod resources;
mod rpc;
mod scheduler;
mod service;
pub(crate) use service::{Call, Conversation, Key};

#[cfg(all(desktop, not(test)))]
mod process;
#[cfg(any(not(desktop), test))]
use crate::agent_plugins::sandbox::SandboxRuntime as ExtensionRuntime;
#[cfg(all(desktop, not(test)))]
pub(crate) use process::run_child;
#[cfg(all(desktop, not(test)))]
use process::{preflight, ExtensionRuntime};
#[cfg(any(not(desktop), test))]
fn preflight(script: &str) -> Result<(), String> {
    crate::agent_plugins::sandbox::compile_or_get_bytecode(script).map(|_| ())
}

use host::Host;
pub use host::Request;
use manifest::Event;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, SyncSender};
use tokio::sync::oneshot;

enum Job {
    Handle(Request, oneshot::Sender<Result<Value, String>>),
    Chat(Event, &'static str, String),
    Shutdown(std::sync::mpsc::Sender<()>),
}

pub struct Workbench(Option<SyncSender<Job>>);

fn provider_list() -> Vec<Value> {
    crate::providers::all_provider_infos()
        .into_iter()
        .filter(|p| p.enabled)
        .map(|p| json!({"id":p.id, "name":p.name}))
        .collect()
}

impl Workbench {
    #[cfg(test)]
    pub fn new(
        directory: PathBuf,
        allowed: bool,
        ui_changed: impl Fn(Value) + Send + 'static,
    ) -> Self {
        Self::with_backend(
            directory,
            allowed,
            ui_changed,
            Box::new(|_| Err("宿主服务不可用".into())),
        )
    }
    pub fn with_backend(
        directory: PathBuf,
        allowed: bool,
        ui_changed: impl Fn(Value) + Send + 'static,
        backend: service::Backend,
    ) -> Self {
        if !allowed {
            return Self(None);
        }
        let (tx, rx) = sync_channel(32);
        let worker = std::thread::Builder::new()
            .name("extension-host".into())
            .spawn(move || {
                let mut host = Host::open(directory);
                if let Ok(h) = &mut host {
                    h.backend = backend;
                }
                let mut previous = rpc::Values::new();
                loop {
                    use std::sync::mpsc::RecvTimeoutError;
                    match rx.recv_timeout(std::time::Duration::from_secs(1)) {
                        Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => (),
                        Ok(job) => match job {
                            Job::Handle(request, reply) => {
                                let result = match &mut host {
                                    Ok(h) => h.handle(request),
                                    Err(e) => Err(e.clone()),
                                };
                                let _ = reply.send(result);
                            }
                            Job::Chat(event, scope, text) => {
                                if let Ok(h) = &mut host {
                                    h.event(event, json!({"scope":scope, "text":text}));
                                }
                            }
                            Job::Shutdown(done) => {
                                drop(host);
                                let _ = done.send(());
                                break;
                            }
                        },
                    }
                    if let Ok(h) = &mut host {
                        h.tick();
                        if h.status != previous || !h.refresh.is_empty() {
                            let refresh = std::mem::take(&mut h.refresh);
                            ui_changed(json!({"status": h.status, "refresh": refresh}));
                            previous.clone_from(&h.status);
                        }
                    }
                }
            });
        Self(worker.ok().map(|_| tx))
    }

    pub async fn request(&self, request: Request) -> Result<Value, String> {
        let tx = self.0.as_ref().ok_or("此渠道不支持本地工作台扩展")?;
        let (reply, result) = oneshot::channel();
        tx.try_send(Job::Handle(request, reply))
            .map_err(|_| "扩展宿主忙，请稍后重试")?;
        result.await.map_err(|_| "扩展宿主已停止")?
    }

    // Never block chat delivery behind third-party code.
    pub fn sent(&self, scope: &'static str, text: &str) {
        self.chat(Event::OnDidSendMessage, scope, text);
    }

    pub fn received(&self, scope: &'static str, text: &str) {
        self.chat(Event::OnDidReceiveMessage, scope, text);
    }

    fn chat(&self, event: Event, scope: &'static str, text: &str) {
        if let Some(tx) = &self.0 {
            if text.len() <= 256 * 1024 {
                let _ = tx.try_send(Job::Chat(event, scope, text.to_owned()));
            }
        }
    }

    pub fn shutdown(&self) {
        if let Some(tx) = &self.0 {
            let (done, result) = std::sync::mpsc::channel();
            if tx.try_send(Job::Shutdown(done)).is_ok() {
                let _ = result.recv_timeout(std::time::Duration::from_secs(2));
            }
        }
    }
}

#[cfg(test)]
mod tests;
