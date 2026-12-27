use super::*;
use std::fs;

const DEMO: &str = include_str!("../../../examples/message-lab.dhx.json");

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        Self(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()))
    }
    fn open(&self) -> Host {
        Host::open(self.0.clone()).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn install(h: &mut Host, raw: &str) -> Value {
    let preview = h.handle(Request::Preview { raw: raw.into() }).unwrap();
    h.handle(Request::Install {
        raw: raw.into(),
        digest: preview["digest"].as_str().unwrap().to_owned(),
    })
    .unwrap()
}

fn run(h: &mut Host, command: &str, message: Option<&str>) -> Result<String, String> {
    let response = h.handle(Request::Run {
        command: command.into(),
        message: message.map(str::to_owned),
        input: None,
    })?;
    Ok(response["panel"]["text"].as_str().unwrap().to_string())
}

#[test]
fn sample_commands_settings_and_storage_survive_restart() {
    let f = Fixture::new();
    let mut h = f.open();
    let id = "sample.message-lab";
    let snap = install(&mut h, DEMO);
    assert_eq!(snap["items"][0]["active"], false);
    assert!(run(
        &mut h,
        "sample.message-lab.summary",
        Some("not for palette")
    )
    .is_err());
    assert!(run(&mut h, "sample.message-lab.count", None).is_err());
    let text = run(&mut h, "sample.message-lab.count", Some("你 好🌱")).unwrap();
    assert!(text.contains("3 个字符"));
    assert_eq!(h.handle(Request::List).unwrap()["items"][0]["active"], true);
    h.handle(Request::Configure {
        id: id.into(),
        settings: serde_json::from_value(json!({"spaces":true})).unwrap(),
    })
    .unwrap();
    drop(h);
    let mut h = f.open();
    let text = run(&mut h, "sample.message-lab.count", Some("你 好🌱")).unwrap();
    assert!(text.contains("4 个字符") && text.contains("2 次"));
    h.handle(Request::Toggle {
        id: id.into(),
        enabled: false,
    })
    .unwrap();
    assert!(run(&mut h, "sample.message-lab.summary", None).is_err());
    h.handle(Request::Uninstall { id: id.into() }).unwrap();
    assert_eq!(f.open().handle(Request::List).unwrap()["items"], json!([]));
}

#[test]
fn reject_unapproved_or_inconsistent_packages() {
    let f = Fixture::new();
    let mut h = f.open();
    let digest = h.handle(Request::Preview { raw: DEMO.into() }).unwrap()["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(h
        .handle(Request::Install {
            raw: format!("{DEMO} "),
            digest
        })
        .is_err());
    let original: Value = serde_json::from_str(DEMO).unwrap();
    for (key, val) in [
        ("permissions", json!([])),
        ("permissions", json!(["not-a-permission"])),
        ("activationEvents", json!(["onDidSendMessage"])),
        ("id", json!("../other")),
        ("id", json!("foo.bar")),
        ("schema", json!("diehao.extension/2")),
    ] {
        let mut pkg = original.clone();
        pkg["manifest"][key] = val;
        assert!(
            h.handle(Request::Preview {
                raw: pkg.to_string()
            })
            .is_err(),
            "{key}"
        );
    }
    install(&mut h, DEMO);
    let raw = DEMO.replace("sample.message-lab", "another.extension");
    let (_, digest) = manifest::Package::parse(&raw).unwrap();
    assert!(h.handle(Request::Install { raw, digest }).is_err());
    assert_eq!(
        h.handle(Request::List).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

fn fixture(code: &str) -> String {
    json!({"manifest":{"schema":"diehao.extension/1","id":"test.life","name":"Test","version":"1.0.0",
        "permissions":["chat.readSentMessages","storage"],
        "activationEvents":["onDidSendMessage"],
        "contributes":{"commands":[{"command":"test.life.get","title":"Get","menu":"commandPalette"}]}},
        "code":code}).to_string()
}

#[test]
fn async_events_activation_cleanup_and_isolation() {
    let f = Fixture::new();
    let mut h = f.open();
    let raw = fixture(
        r#"
      const api = require("diehao");
      let state, count = 0;
      exports.activate = async ctx => {
        state = ctx.storage;
        const sub = api.chat.onDidSendMessage(() => { count += 50; });
        sub.dispose();
        api.chat.onDidSendMessage(async e => { await Promise.resolve(); count++; });
        let blocked = false;
        try { globalThis.eval("1+1"); } catch { blocked = true; }
        api.commands.registerCommand("test.life.get", () => [count, state.get("closed",0), typeof fetch, typeof process, blocked]);
      };
      exports.deactivate = () => state.update("closed",state.get("closed",0)+1);
    "#,
    );
    install(&mut h, &raw);
    h.event(Event::OnDidSendMessage, json!({"text":"hello"}));
    h.event(Event::OnDidSendMessage, json!({"text":"again"}));
    assert_eq!(
        run(&mut h, "test.life.get", None).unwrap(),
        r#"[2,0,"undefined","undefined",true]"#
    );
    h.handle(Request::Reload {
        id: "test.life".into(),
    })
    .unwrap();
    assert!(run(&mut h, "test.life.get", None)
        .unwrap()
        .starts_with("[0,1,"));
    h.handle(Request::Toggle {
        id: "test.life".into(),
        enabled: false,
    })
    .unwrap();
    h.event(Event::OnDidSendMessage, json!({"text":"disabled"}));
    h.handle(Request::Toggle {
        id: "test.life".into(),
        enabled: true,
    })
    .unwrap();
    assert!(run(&mut h, "test.life.get", None)
        .unwrap()
        .starts_with("[0,2,"));
}

#[test]
fn activation_failure_and_storage_limit_do_not_break_other_extensions() {
    let f = Fixture::new();
    let mut h = f.open();
    install(&mut h, DEMO);
    for code in [
        "throw Error('top level');",
        "exports.activate=()=>Promise.reject(Error('fail'))",
        "exports.activate=()=>new Promise(()=>{})",
        "exports.activate=()=>{}",
        "exports.activate=ctx=>require('diehao').commands.registerCommand('test.life.get',()=>ctx.storage.update('data','x'.repeat(66000)))",
    ] {
        install(&mut h,&fixture(code));
        assert!(run(&mut h,"test.life.get",None).is_err());
        assert!(run(&mut h,"sample.message-lab.summary",None).is_ok());
    }
}

#[test]
fn agent_call_requires_permission_consent_and_same_live_instance() {
    let f = Fixture::new();
    let mut h = f.open();
    let raw = fixture(
        r#"
        const dh = require("diehao");
        exports.activate = () => dh.commands.registerCommand("test.life.get", async () => {
          const reply = await dh.agents.invoke({prompt:"hello"});
          return "result: " + reply.text;
        });
    "#,
    );
    install(&mut h, &raw);
    assert!(run(&mut h, "test.life.get", None).is_err());
    let mut pkg: Value = serde_json::from_str(&raw).unwrap();
    pkg["manifest"]["permissions"] = json!(["agents.invoke", "chat.readSentMessages"]);
    install(&mut h, &pkg.to_string());
    let id = "test.life".to_owned();
    let cmd = || Request::Run {
        command: "test.life.get".into(),
        message: None,
        input: None,
    };
    let pending = h.handle(cmd()).unwrap();
    let token = pending["approval"]["token"].as_str().unwrap().to_owned();
    let take = || Request::Take {
        id: id.clone(),
        token: token.clone(),
    };
    let resume = || Request::Resume {
        id: id.clone(),
        token: token.clone(),
        text: "world".into(),
    };
    assert!(h.handle(cmd()).is_err());
    assert!(h.handle(resume()).is_err());
    assert!(h
        .handle(Request::Take {
            id: id.clone(),
            token: "wrong".into()
        })
        .is_err());
    assert_eq!(h.handle(take()).unwrap(), "hello");
    assert!(h.handle(take()).is_err());
    assert_eq!(
        h.handle(resume()).unwrap()["panel"]["text"],
        "result: world"
    );
    assert!(h.handle(resume()).is_err());
    let next = h.handle(cmd()).unwrap();
    h.handle(Request::Reload { id: id.clone() }).unwrap();
    assert!(h
        .handle(Request::Take {
            id,
            token: next["approval"]["token"].as_str().unwrap().into()
        })
        .is_err());
    for op in ["take", "resume"] {
        let mut obj = json!({"op":op,"id":"test.life","token":"token"});
        if op == "resume" {
            obj["text"] = json!("fake");
        }
        assert!(serde_json::from_value::<Request>(obj).is_err());
    }
}

#[tokio::test]
async fn worker_routes_only_opted_in_events_and_enforces_channel_policy() {
    let f = Fixture::new();
    let disabled = Workbench::new(f.0.clone(), false, |_| {});
    assert!(disabled.request(Request::List).await.is_err());
    let worker = Workbench::new(f.0.clone(), true, |_| {});
    let mut pkg: Value = serde_json::from_str(&fixture(
        r#"
      const dh = require('diehao');
      exports.activate = ctx => {
        dh.window.showInformationMessage("started");
        dh.chat.onDidSendMessage(e => dh.window.showInformationMessage(e.scope));
        dh.accounts.onDidChangeActiveAccount(e => dh.window.showInformationMessage(e.providerId));
        dh.commands.registerCommand("test.life.get", () => "OK");
      };
    "#,
    ))
    .unwrap();
    pkg["manifest"]["permissions"] =
        json!(["chat.readSentMessages", "accounts.readActiveProvider"]);
    pkg["manifest"]["activationEvents"] = json!([
        "onStartupFinished",
        "onDidSendMessage",
        "onDidChangeActiveAccount"
    ]);
    let raw = pkg.to_string();
    let preview = worker
        .request(Request::Preview { raw: raw.clone() })
        .await
        .unwrap();
    let snapshot = worker
        .request(Request::Install {
            raw,
            digest: preview["digest"].as_str().unwrap().into(),
        })
        .await
        .unwrap();
    assert_eq!(snapshot["items"][0]["lastEvent"]["text"], "started");
    worker.sent("group", "text");
    assert_eq!(
        worker.request(Request::List).await.unwrap()["items"][0]["lastEvent"]["text"],
        "group"
    );
    worker
        .request(Request::AccountChanged {
            provider: Some("muse".into()),
        })
        .await
        .unwrap();
    assert_eq!(
        worker.request(Request::List).await.unwrap()["items"][0]["lastEvent"]["text"],
        "muse"
    );
    worker.shutdown();
}

const DESK: &str = include_str!("../../../examples/writing-desk.dhx.json");

fn send(h: &mut Host, req: Value) -> Result<Value, String> {
    h.handle(serde_json::from_value(req).unwrap())
}

fn open_desk(h: &mut Host) -> Value {
    send(h, json!({"op":"run","command":"sample.writing-desk.open"})).unwrap()
}

fn submit(panel: &Value, action: &str, draft: &str) -> Value {
    json!({"op":"submitView","id":panel["id"],"token":panel["approval"]["token"],
        "action":action,"values":{"draft":draft,"format":"保留换行"}})
}

fn allow_command(panel: &Value) -> Value {
    json!({"op":"approveCommand","id":panel["id"],"token":panel["approval"]["token"]})
}

#[test]
fn interactive_views_validate_fields_and_use_single_use_tokens() {
    let f = Fixture::new();
    let mut h = f.open();
    install(&mut h, DESK);
    let panel = open_desk(&mut h);
    assert_eq!(panel["approval"]["kind"], "view");
    assert!(send(&mut h, allow_command(&panel)).is_err());
    let submit_once = submit(&panel, "format-text", "  hello  ");
    for (key, value) in [
        ("other", ""),
        ("format", "other option"),
        ("draft", &"a".repeat(8193)),
    ] {
        let mut invalid = submit_once.clone();
        invalid["values"][key] = json!(value);
        assert!(send(&mut h, invalid).is_err());
    }
    assert!(send(&mut h, submit(&panel, "missing", "")).is_err());
    let edited = send(&mut h, submit_once.clone()).unwrap();
    assert!(send(&mut h, submit_once).is_err());
    assert_eq!(edited["approval"]["controls"][0]["value"], "hello");
    let output = send(&mut h, submit(&edited, "finish", "<script>")).unwrap();
    assert_eq!(output["panel"]["text"], "<script>");
    assert!(output["approval"].is_null());
}

#[test]
fn exported_commands_require_both_grants_and_confirmation_of_the_same_package() {
    let f = Fixture::new();
    let mut h = f.open();
    install(&mut h, DESK);
    let request_stats = |h: &mut Host| {
        let panel = open_desk(h);
        send(h, submit(&panel, "stats", "你好!")).unwrap()
    };
    let close = |h: &mut Host, panel: &Value| {
        send(h, submit(panel, "finish", "done")).unwrap();
    };
    let no_target = request_stats(&mut h);
    assert_eq!(no_target["approval"]["kind"], "view");
    close(&mut h, &no_target);
    let unshared = DEMO.replace("sample.writing-desk", "sample.other");
    install(&mut h, &unshared);
    let denied = request_stats(&mut h);
    assert_eq!(denied["approval"]["kind"], "view");
    close(&mut h, &denied);
    install(&mut h, DEMO);
    let req = request_stats(&mut h);
    assert_eq!(req["approval"]["kind"], "command");
    assert_eq!(req["approval"]["args"], json!({"input":"你好!"}));
    assert_eq!(
        h.handle(Request::List).unwrap()["items"][0]["active"],
        false
    );
    assert!(h
        .handle(Request::Take {
            id: "sample.writing-desk".into(),
            token: req["approval"]["token"].as_str().unwrap().into()
        })
        .is_err());
    install(&mut h, &format!("{DEMO} "));
    let changed = send(&mut h, allow_command(&req)).unwrap();
    assert!(changed["approval"]["controls"][5]["text"]
        .as_str()
        .unwrap()
        .contains("不可用"));
    close(&mut h, &changed);
    let req = request_stats(&mut h);
    let result = send(&mut h, allow_command(&req)).unwrap();
    assert!(result["approval"]["controls"][5]["text"]
        .as_str()
        .unwrap()
        .contains("3 个字符"));
    assert!(send(&mut h, allow_command(&req)).is_err());
    close(&mut h, &result);
    assert!(run(&mut h, "sample.message-lab.summary", None)
        .unwrap()
        .contains("1 次"));
    h.handle(Request::Toggle {
        id: "sample.message-lab".into(),
        enabled: false,
    })
    .unwrap();
    let disabled = request_stats(&mut h);
    assert_eq!(disabled["approval"]["kind"], "view");
    close(&mut h, &disabled);
}

#[test]
fn validate_imports_exports_and_rpc_payloads_in_rust() {
    let f = Fixture::new();
    let mut h = f.open();
    for bad in [
        DESK.replace("\"commands.call\"", "\"storage\""),
        DESK.replace("sample.message-lab.analyze", "sample.writing-desk.open"),
        DESK.replace("sample.message-lab.analyze", "sample.message-lab.*"),
        DEMO.replace("sample.writing-desk", "sample.message-lab"),
        DEMO.replace("\"tool\"", "\"chatMessage\""),
    ] {
        assert!(h.handle(Request::Preview { raw: bad }).is_err());
    }
    // A script can alter its JS manifest. Rust must independently validate host requests.
    let mut pkg: Value = serde_json::from_str(DESK).unwrap();
    pkg["manifest"]["permissions"] = json!([]);
    pkg["manifest"]["imports"] = json!([]);
    let manifest: manifest::Manifest = serde_json::from_value(pkg["manifest"].clone()).unwrap();
    for rpc in [
        json!({"kind":"view","title":"Test","controls":[{"type":"button","key":"ok","label":"ok"}]}),
        json!({"kind":"command","command":"sample.message-lab.analyze","args":{}}),
        json!({"kind":"agent","prompt":"secret"}),
    ] {
        assert!(serde_json::from_value::<rpc::Rpc>(rpc)
            .unwrap()
            .validate(&manifest)
            .is_err());
    }
    let (pkg, _) = manifest::Package::parse(DESK).unwrap();
    for controls in [
        json!([{"type":"button","key":"go","label":"ok"},{"type":"input","key":"go","label":"input"}]),
        json!([{"type":"text","text":"no action"}]),
        json!([{"type":"button","key":"a","label":"ok","html":"<img>"}]),
        json!([{"type":"button","key":"go","label":"ok"},{"type":"html","text":"<script>"}]),
    ] {
        let rpc = json!({"kind":"view","title":"title","controls":controls});
        assert!(serde_json::from_value::<rpc::Rpc>(rpc)
            .map(|r| r.validate(&pkg.manifest).is_err())
            .unwrap_or(true));
    }
}

#[test]
fn every_agent_step_requires_a_new_approval() {
    let f = Fixture::new();
    let mut h = f.open();
    let raw = fixture(
        r#"
        const dh = require("diehao");
        exports.activate = () => dh.commands.registerCommand("test.life.get", async () => {
            const first = await dh.agents.invoke({prompt:"first"});
            const second = await dh.agents.invoke({prompt:first.text});
            return second.text;
        });
    "#,
    )
    .replace("\"storage\"", "\"agents.invoke\"");
    install(&mut h, &raw);
    let mut pending = send(&mut h, json!({"op":"run","command":"test.life.get"})).unwrap();
    let mut tokens = std::collections::BTreeSet::new();
    for (expected, reply) in [("first", "second"), ("second", "third")] {
        let token = pending["approval"]["token"].as_str().unwrap().to_owned();
        assert!(tokens.insert(token.clone()));
        let take = || Request::Take {
            id: "test.life".into(),
            token: token.clone(),
        };
        let resume = || Request::Resume {
            id: "test.life".into(),
            token: token.clone(),
            text: reply.into(),
        };
        assert_eq!(h.handle(take()).unwrap(), expected);
        assert!(h.handle(take()).is_err());
        pending = h.handle(resume()).unwrap();
        assert!(h.handle(resume()).is_err());
    }
    assert_eq!(pending["panel"]["text"], "third");
}

#[test]
fn completed_reply_event_has_separate_consent() {
    let f = Fixture::new();
    let mut h = f.open();
    let raw = fixture(
        r#"
        const dh = require("diehao");
        exports.activate = () => {
            let last = "";
            dh.chat.onDidReceiveMessage(e => { last = e.scope + "/" + e.text; });
            dh.commands.registerCommand("test.life.get", () => last);
        };
    "#,
    )
    .replace("onDidSendMessage", "onDidReceiveMessage");
    assert!(h.handle(Request::Preview { raw: raw.clone() }).is_err());
    install(
        &mut h,
        &raw.replace("chat.readSentMessages", "chat.readReceivedMessages"),
    );
    h.event(
        Event::OnDidSendMessage,
        json!({"scope":"group","text":"outgoing"}),
    );
    assert_eq!(run(&mut h, "test.life.get", None).unwrap(), "");
    h.event(
        Event::OnDidReceiveMessage,
        json!({"scope":"direct","text":"hello"}),
    );
    assert_eq!(run(&mut h, "test.life.get", None).unwrap(), "direct/hello");
}

#[test]
fn remote_handlers_cannot_chain_interactive_calls_or_leak_errors() {
    let f = Fixture::new();
    let mut h = f.open();
    let mut target: Value = serde_json::from_str(DEMO).unwrap();
    target["manifest"]["permissions"] = json!(["agents.invoke"]);
    let command = target["manifest"]["contributes"]["commands"][3].clone();
    target["manifest"]["contributes"]["commands"] = json!([command]);
    target["code"] = json!(
        r#"
        const dh = require("diehao");
        exports.activate = () => dh.tools.registerTool("sample.message-lab.analyze", () => {
          return dh.agents.invoke({prompt:"private target data"});
        });
    "#
    );
    install(&mut h, &target.to_string());
    install(&mut h, DESK);
    let panel = open_desk(&mut h);
    let req = send(&mut h, submit(&panel, "stats", "hi")).unwrap();
    let result = send(&mut h, allow_command(&req)).unwrap();
    assert_eq!(result["approval"]["kind"], "view");
    assert!(!result.to_string().contains("private target data"));
    assert!(!h.handle(Request::List).unwrap()["items"][0]["error"].is_null());
}

#[test]
fn missing_command_retry_loop_has_a_budget_and_releases_the_caller() {
    let f = Fixture::new();
    let mut h = f.open();
    let mut pkg: Value = serde_json::from_str(DESK).unwrap();
    pkg["code"] = json!(
        r#"
      const dh = require("diehao");
      exports.activate = () => dh.commands.registerCommand("sample.writing-desk.open", async () => {
        while (true) {
          try { await dh.commands.executeCommand("sample.message-lab.analyze", {input:"test"}); }
          catch {}
        }
      });
    "#
    );
    install(&mut h, &pkg.to_string());
    let err = send(
        &mut h,
        json!({"op":"run","command":"sample.writing-desk.open"}),
    )
    .unwrap_err();
    assert!(err.contains("32"));
    assert_eq!(
        h.handle(Request::List).unwrap()["items"][0]["active"],
        false
    );
}

const SHELF: &str = include_str!("../../../examples/snippet-shelf.dhx.json");
const OPEN: &str = "sample.snippet-shelf.open";
const INSERT: &str = "sample.snippet-shelf.insert";
const RECENT: &str = "sample.snippet-shelf.recent";

#[test]
fn mounted_pages_coexist_with_commands_and_validate_each_interaction() {
    let f = Fixture::new();
    let mut h = f.open();
    assert_eq!(install(&mut h, SHELF)["status"][RECENT], "片段 0");
    let initial = json!({"op":"renderView", "command": OPEN});
    let page = send(&mut h, initial.clone()).unwrap();
    assert!(run(&mut h, OPEN, None).is_err());
    assert!(run(&mut h, INSERT, None).is_err());
    assert!(send(&mut h, json!({"op":"renderView", "command": RECENT})).is_err());
    assert_eq!(
        run(&mut h, "sample.snippet-shelf.save", Some("A")).unwrap(),
        "已收藏到片段架"
    );
    let add = json!({"op":"renderView","command":OPEN,"token":page["token"],"action":"add","values":{"query":"","content":"B"}});
    for (field, value) in [
        ("action", json!("remove-1")),
        ("token", json!("stale")),
        ("values", json!({"query":""})),
        ("values", json!({"query":"","content":"hi","extra":"!"})),
    ] {
        let mut invalid = add.clone();
        invalid[field] = value;
        assert!(send(&mut h, invalid).is_err());
    }
    let next = send(&mut h, add.clone()).unwrap();
    assert!(send(&mut h, add).is_err());
    assert_eq!(
        next["controls"][2]["controls"][0]["controls"][0]["text"],
        "B"
    );
    assert_eq!(h.handle(Request::List).unwrap()["status"][RECENT], "片段 2");
    let remove = json!({"op":"renderView","command":OPEN,"token":next["token"],"action":"remove-1","values":{"query":"","content":""}});
    let last = send(&mut h, remove).unwrap();
    assert_eq!(run(&mut h, RECENT, None).unwrap(), "B");
    let replay = json!({"op":"renderView","command":OPEN,"token":last["token"],"action":"remove-2","values":{"query":"","content":""}});
    let id = "sample.snippet-shelf";
    send(&mut h, json!({"op":"reload","id":id})).unwrap();
    assert!(send(&mut h, replay).is_err());
    assert_eq!(run(&mut h, RECENT, None).unwrap(), "B");
    let disabled = send(&mut h, json!({"op":"toggle","id":id,"enabled":false})).unwrap();
    assert_eq!(disabled["status"], json!({}));
    assert!(send(&mut h, initial).is_err());
}

#[test]
fn composer_proposes_changes_only_after_explicit_selection() {
    let f = Fixture::new();
    let mut h = f.open();
    install(&mut h, SHELF);
    run(&mut h, "sample.snippet-shelf.save", Some("你好")).unwrap();
    let edit = send(&mut h, json!({"op":"run","command":INSERT,"input":"草稿"})).unwrap();
    assert_eq!(edit["approval"]["kind"], "view");
    assert!(send(&mut h, json!({"op":"renderView","command":OPEN})).is_err());
    let result = send(
        &mut h,
        json!({"op":"submitView","id":edit["id"],"token":edit["approval"]["token"],
        "action":"preview","values":{"snippet":"1. 你好"}}),
    )
    .unwrap();
    assert_eq!(result["panel"]["draft"], true);
    assert_eq!(result["panel"]["text"], "草稿\n你好");
    for permission in ["chat.readDraft", "window.webview"] {
        let mut pkg: Value = serde_json::from_str(SHELF).unwrap();
        pkg["manifest"]["permissions"]
            .as_array_mut()
            .unwrap()
            .retain(|p| p != permission);
        assert!(send(&mut h, json!({"op":"preview","raw":pkg.to_string()})).is_err());
    }
    for idx in [0, 2] {
        let mut pkg: Value = serde_json::from_str(SHELF).unwrap();
        pkg["manifest"]["contributes"]["commands"][idx]["exportTo"] = json!(["another.extension"]);
        assert!(send(&mut h, json!({"op":"preview","raw":pkg.to_string()})).is_err());
    }
}

#[test]
fn page_layout_and_status_updates_cannot_escape_the_extension() {
    let f = Fixture::new();
    let mut h = f.open();
    for bad in [
        json!({"type":"element","tag":"script","controls":[{"type":"text","text":"x"}]}),
        json!({"type":"element","tag":"div","style":{"position":"fixed"},"controls":[{"type":"text","text":"x"}]}),
        json!({"type":"element","tag":"div","style":{"color":"url(foo)"},"controls":[{"type":"text","text":"x"}]}),
        json!({"type":"command","command":"other.sample.run","label":"Go"}),
        json!({"type":"command","command":INSERT,"label":"Go"}),
    ] {
        let mut pkg: Value = serde_json::from_str(SHELF).unwrap();
        pkg["manifest"]["contributes"]["commands"]
            .as_array_mut()
            .unwrap()
            .truncate(1);
        pkg["code"] = json!(format!("exports.activate = () => require('diehao').window.registerView('{OPEN}', () => [{bad}]);"));
        install(&mut h, &pkg.to_string());
        assert!(send(&mut h, json!({"op":"renderView","command":OPEN})).is_err());
    }
    let mut pkg: Value = serde_json::from_str(SHELF).unwrap();
    pkg["code"] = json!(pkg["code"].as_str().unwrap().replace(
        "setStatusBarText(recent,",
        "setStatusBarText('other.sample.status',"
    ));
    let snap = install(&mut h, &pkg.to_string());
    assert_eq!(snap["status"], json!({}));
    assert!(snap["items"][0]["error"]
        .as_str()
        .unwrap()
        .contains("状态项"));
}

#[test]
fn refresh_requests_are_scoped_and_cannot_cause_render_loops() {
    let f = Fixture::new();
    let mut h = f.open();
    install(&mut h, SHELF);
    let open = json!({"op":"renderView","command":OPEN});
    send(&mut h, open.clone()).unwrap();
    run(&mut h, "sample.snippet-shelf.order", None).unwrap();
    assert_eq!(h.refresh.iter().collect::<Vec<_>>(), vec![OPEN]);
    for (id, from_view) in [("other.extension.page", false), (OPEN, true)] {
        let mut pkg: Value = serde_json::from_str(SHELF).unwrap();
        pkg["manifest"]["contributes"]["commands"]
            .as_array_mut()
            .unwrap()
            .truncate(1);
        pkg["manifest"]["permissions"] = json!(["window.webview", "chat.readSentMessages"]);
        pkg["manifest"]["activationEvents"] = json!(["onDidSendMessage"]);
        pkg["code"] = json!(format!(
            r#"
            const dh = require("diehao");
            exports.activate = () => {{
              dh.chat.onDidSendMessage(() => dh.window.refreshView("{id}"));
              dh.window.registerView("{OPEN}", () => {{
                if ({from_view}) dh.window.refreshView("{OPEN}");
                return [{{type:"text",text:"ok"}}];
              }});
            }};
        "#
        ));
        install(&mut h, &pkg.to_string());
        assert_eq!(send(&mut h, open.clone()).is_err(), from_view);
        if !from_view {
            h.event(
                Event::OnDidSendMessage,
                json!({"scope":"group","text":"hello"}),
            );
        }
        assert!(h.refresh.is_empty());
        assert!(h.handle(Request::List).unwrap()["items"][0]["error"].is_string());
    }
}

fn service_fixture(permissions: Value, body: &str) -> Value {
    let mut p: Value = serde_json::from_str(&fixture("")).unwrap();
    p["manifest"]["permissions"] = permissions;
    p["manifest"]["activationEvents"] = json!([]);
    p["code"] = json!(format!(
        r#"const d=require('diehao');
        exports.activate=()=>d.commands.registerCommand('test.life.get',async ({{input}})=>{{{body}}});"#
    ));
    p
}

#[test]
fn service_calls_are_scoped_and_writes_require_the_exact_approved_payload() {
    let f = Fixture::new();
    let mut host = f.open();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    host.backend = Box::new(move |c| {
        log.lock().unwrap().push(json!(&c));
        Ok(match c {
            Call::Notes => json!([{"id":"one"}]),
            Call::SaveNote { .. } => json!("saved"),
            _ => panic!("unexpected call"),
        })
    });
    let pkg = service_fixture(
        json!(["notes.read", "notes.write"]),
        r#"
        let denied=false;
        try {await d.accounts.list()} catch {denied=true}
        if (!denied) throw Error("unexpected grant");
        const [note]=await d.notes.list();
        return await d.notes.save({id:note.id,title:"Draft",text:"review me",updatedAtMs:123});
    "#,
    );
    install(&mut host, &pkg.to_string());
    let response = send(&mut host, json!({"op":"run","command":"test.life.get"})).unwrap();
    assert_eq!(response["approval"]["kind"], "service");
    assert_eq!(response["approval"]["call"]["text"], "review me");
    assert_eq!(seen.lock().unwrap().len(), 1);
    let approve =
        json!({"op":"approveService","id":"test.life","token":response["approval"]["token"]});
    let mut forged = approve.clone();
    forged["call"] = json!({"op":"saveNote","text":"forged"});
    assert!(serde_json::from_value::<Request>(forged).is_err());
    assert_eq!(
        send(&mut host, approve.clone()).unwrap()["panel"]["text"],
        "saved"
    );
    assert!(send(&mut host, approve).is_err());
    assert_eq!(seen.lock().unwrap()[1], response["approval"]["call"]);
    let response = send(&mut host, json!({"op":"run","command":"test.life.get"})).unwrap();
    send(&mut host, json!({"op":"reload","id":"test.life"})).unwrap();
    assert!(send(
        &mut host,
        json!({"op":"approveService","id":"test.life","token":response["approval"]["token"]})
    )
    .is_err());
    assert_eq!(seen.lock().unwrap().len(), 3);
}

#[test]
fn bootstrap_leaves_room_for_a_120_kib_extension() {
    let mut pkg: super::manifest::Package = serde_json::from_str(DEMO).unwrap();
    pkg.code = " ".repeat(120 * 1024);
    assert!(pkg.script().len() <= 128 * 1024);
}

#[test]
fn manager_diagnostics_are_not_exposed_to_extensions() {
    let f = Fixture::new();
    let mut host = f.open();
    host.backend = Box::new(|_| Err("private provider diagnostics".into()));
    let pkg = service_fixture(
        json!(["accounts.read"]),
        r#"try { await d.accounts.list() } catch(e) { return e.message }"#,
    );
    install(&mut host, &pkg.to_string());
    let error = run(&mut host, "test.life.get", None).unwrap();
    assert!(error.contains("宿主操作失败"));
    assert!(!error.contains("private provider diagnostics"));
}

#[test]
fn sdk_routes_each_manager_api_to_a_typed_service() {
    let f = Fixture::new();
    let mut host = f.open();
    host.backend = Box::new(|call| Ok(json!(call)["op"].clone()));
    let p = service_fixture(
        json!([
            "accounts.read",
            "accounts.switch",
            "sessions.read",
            "sessions.switch",
            "messages.read",
            "messages.send",
            "groups.read",
            "groups.manage",
            "workflows.read",
            "workflows.write",
            "notes.read"
        ]),
        r#"
        const key={providerId:"cue",uuid:"test",alias:"Demo",active:true};
        const c={scope:"direct",account:key};
        return [await d.accounts.list(),await d.sessions.list(),await d.messages.list(c),
          await d.groups.list(),await d.workflows.get("g"),await d.notes.read("n"),
          await d.accounts.switchTo(key),await d.sessions.switchTopic(key,"topic"),
          await d.messages.send({scope:"group",groupId:"g"},"hello"),await d.groups.open("g"),
          await d.groups.create("test",[key]),await d.workflows.update({groupId:"g",mode:"review",maxHops:2})];
    "#,
    );
    install(&mut host, &p.to_string());
    let mut next = send(&mut host, json!({"op":"run","command":"test.life.get"})).unwrap();
    for op in [
        "switchAccount",
        "switchTopic",
        "sendMessage",
        "openGroup",
        "createGroup",
        "setWorkflow",
    ] {
        assert_eq!(next["approval"]["call"]["op"], op);
        next = send(
            &mut host,
            json!({"op":"approveService","id":"test.life","token":next["approval"]["token"]}),
        )
        .unwrap();
    }
    let result: Value = serde_json::from_str(next["panel"]["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        result,
        json!([
            "accounts",
            "sessions",
            "messages",
            "groups",
            "workflow",
            "readNote",
            "switchAccount",
            "switchTopic",
            "sendMessage",
            "openGroup",
            "createGroup",
            "setWorkflow"
        ])
    );
}

#[test]
fn files_and_sqlite_are_private_persistent_and_removed_on_uninstall() {
    let f = Fixture::new();
    let mut host = f.open();
    let perm = json!(["files.read", "files.write", "database"]);
    let pkg = service_fixture(
        perm.clone(),
        r#"
        if(input==="write"){
          await d.files.writeText("log.txt","α");
          await d.database.put("docs","a",{count:1});
          await d.database.put("docs","b","text");
          await d.database.put("docs","c",false);
          await d.database.remove("docs","c");
          return await d.database.scan("docs",{after:"a",limit:1});
        }
        if(input==="read")return [await d.files.readText("log.txt"),await d.database.get("docs","a")];
        for(const name of ["../secret","/absolute","foo/bar","a\\b","..",".hidden","nul:stream"]){
          let denied=false;
          try {await d.files.writeText(name,"x")} catch {denied=true}
          if(!denied)throw Error("invalid path allowed")
        }
        return [await d.files.list(),await d.database.get("docs","a")];
    "#,
    );
    let exec = |h: &mut Host, input: &str| -> Value {
        let r = send(
            h,
            json!({"op":"run","command":"test.life.get","input":input}),
        )
        .unwrap();
        serde_json::from_str(r["panel"]["text"].as_str().unwrap()).unwrap()
    };
    install(&mut host, &pkg.to_string());
    assert_eq!(
        exec(&mut host, "write"),
        json!([{"key":"b","value":"text"}])
    );
    drop(host);
    let mut host = f.open();
    assert_eq!(exec(&mut host, "read"), json!(["α",{"count":1}]));
    let other = pkg.to_string().replace("test.life", "test.other");
    install(&mut host, &other);
    assert_eq!(run(&mut host, "test.other.get", None).unwrap(), "[[],null]");
    send(&mut host, json!({"op":"uninstall","id":"test.life"})).unwrap();
    install(&mut host, &pkg.to_string());
    assert_eq!(exec(&mut host, "list"), json!([[], null]));
}

#[test]
fn web_app_ports_are_single_instance_and_cannot_approve_writes() {
    let f = Fixture::new();
    let mut host = f.open();
    let mut pkg = service_fixture(json!(["window.webApp", "notes.write"]), "");
    pkg["manifest"]["contributes"]["commands"][0]["menu"] = json!("webApp");
    assert!(send(&mut host, json!({"op":"preview","raw":pkg.to_string()})).is_err());
    pkg["webApps"] = json!({"test.life.get":{"js":"throw Error('browser only')"}});
    pkg["code"] = json!(
        r#"const d=require("diehao");exports.activate=()=>d.window.registerWebApp("test.life.get",async data=>{
        try {await d.notes.save({title:"x",text:"no"})}catch{return data}
        throw Error("unexpected approval");
    })"#
    );
    install(&mut host, &pkg.to_string());
    let open = json!({"op":"webApp","command":"test.life.get"});
    let first = send(&mut host, open.clone()).unwrap();
    let msg = json!({"op":"webRequest","command":"test.life.get","token":first["token"],"data":{"op":"read","n":7}});
    assert_eq!(send(&mut host, msg.clone()).unwrap(), msg["data"]);
    send(&mut host, open).unwrap();
    assert!(send(&mut host, msg).is_err());
}

#[test]
fn studio_snapshot_refreshes_the_live_archive_and_publish_requires_review() {
    let f = Fixture::new();
    let mut h = f.open();
    install(&mut h, include_str!("../../../examples/studio.dhx.json"));
    let board = "sample.studio.board";
    let archive = "sample.studio.archive";
    let edit = send(&mut h, json!({"op":"webApp","command":board})).unwrap();
    let view = send(&mut h, json!({"op":"webApp","command":archive})).unwrap();
    let request =
        json!({"op":"webRequest","command":archive,"token":view["token"],"data":"snapshot"});
    assert!(send(&mut h, request.clone())
        .unwrap()
        .as_str()
        .unwrap()
        .contains("还没有快照"));
    let save =
        json!({"op":"webRequest","command":board,"token":edit["token"],"data":{"text":"draft"}});
    assert_eq!(send(&mut h, save).unwrap(), true);
    send(
        &mut h,
        json!({"op":"runTask","id":"sample.studio","task":"backup"}),
    )
    .unwrap();
    assert_eq!(h.refresh.iter().collect::<Vec<_>>(), vec![archive]);
    assert_eq!(send(&mut h, request).unwrap(), "draft");
    let result = send(
        &mut h,
        json!({"op":"run","command":"sample.studio.publish"}),
    )
    .unwrap();
    assert_eq!(result["approval"]["call"]["op"], "saveNote");
    assert_eq!(result["approval"]["call"]["text"], "draft");
}

#[test]
fn timer_event_pause_and_guest_rescheduling_respect_lifecycle() {
    let f = Fixture::new();
    let mut host = f.open();
    let mut p = service_fixture(
        json!(["storage", "chat.readSentMessages", "tasks.background"]),
        "",
    );
    p["manifest"]["activationEvents"] = json!(["onDidSendMessage"]);
    p["manifest"]["contributes"]["tasks"] =
        json!([{"id":"job","title":"Job","events":["onDidSendMessage"],"intervalSeconds":60}]);
    p["code"] = json!(
        r#"const d=require("diehao");
      exports.activate=({storage})=>{
        d.tasks.registerTask("job",({trigger,payload})=>storage.update("last",[trigger,payload?.text??null]));
        d.commands.registerCommand("test.life.get",async({input})=>{
          if(input==="cancel")await d.tasks.cancel("job");
          if(input==="schedule")await d.tasks.schedule("job",1);
          return storage.get("last",[]);
        });
      }"#
    );
    install(&mut host, &p.to_string());
    host.handle(Request::Start).unwrap();
    host.event(Event::OnDidSendMessage, json!({"text":"hi"}));
    assert_eq!(
        run(&mut host, "test.life.get", None).unwrap(),
        r#"["onDidSendMessage","hi"]"#
    );
    let pause = json!({"op":"pauseTask","id":"test.life","task":"job","paused":true});
    send(&mut host, pause.clone()).unwrap();
    drop(host);
    let mut host = f.open();
    host.handle(Request::Start).unwrap();
    host.event(Event::OnDidSendMessage, json!({"text":"blocked"}));
    assert_eq!(
        run(&mut host, "test.life.get", None).unwrap(),
        r#"["onDidSendMessage","hi"]"#
    );
    let mut resume = pause;
    resume["paused"] = json!(false);
    send(&mut host, resume).unwrap();
    send(
        &mut host,
        json!({"op":"run","command":"test.life.get","input":"cancel"}),
    )
    .unwrap();
    assert!(host
        .scheduler
        .due(std::time::Instant::now() + std::time::Duration::from_secs(120))
        .is_empty());
    send(
        &mut host,
        json!({"op":"run","command":"test.life.get","input":"schedule"}),
    )
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1050));
    host.tick();
    assert_eq!(
        run(&mut host, "test.life.get", None).unwrap(),
        r#"["timer",null]"#
    );
    send(
        &mut host,
        json!({"op":"toggle","id":"test.life","enabled":false}),
    )
    .unwrap();
    assert!(host.scheduler.list("test.life").is_empty());
    p["manifest"]["contributes"]["tasks"][0]["intervalSeconds"] = json!(1);
    assert!(send(&mut host, json!({"op":"preview","raw":p.to_string()})).is_err());
}

#[test]
fn network_permission_and_origin_are_both_mandatory() {
    let f = Fixture::new();
    let mut host = f.open();
    let mut p = service_fixture(
        json!(["net.http"]),
        r#"try{return await d.http.request({url:"https://other.example/"})}catch(e){return e.message}"#,
    );
    for origins in [
        json!([]),
        json!(["http://example.org"]),
        json!(["https://localhost"]),
        json!(["https://*.example.org"]),
        json!(["https://api..example.org"]),
        json!(["https://127.0.0.1"]),
        json!(["https://example.org/path"]),
    ] {
        p["manifest"]["httpOrigins"] = origins;
        assert!(send(&mut host, json!({"op":"preview","raw":p.to_string()})).is_err());
    }
    p["manifest"]["httpOrigins"] = json!(["https://example.org"]);
    install(&mut host, &p.to_string());
    assert!(run(&mut host, "test.life.get", None)
        .unwrap()
        .contains("HTTPS"));
    p["manifest"]["permissions"] = json!([]);
    assert!(send(&mut host, json!({"op":"preview","raw":p.to_string()})).is_err());
}
