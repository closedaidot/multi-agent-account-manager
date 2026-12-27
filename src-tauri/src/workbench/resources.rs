//! Only public, explicitly declared HTTPS origins and extension-private data.
//! File names never become arbitrary paths. SQL is static and fully parameterized.
use super::{manifest::Manifest, service::Call};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    fs,
    net::IpAddr,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) fn valid_origin(origin: &str) -> bool {
    let Ok(url) = url::Url::parse(origin) else {
        return false;
    };
    url.scheme() == "https"
        && url.origin().ascii_serialization() == origin
        && origin.len() <= 255
        && url.domain().is_some_and(|h| {
            h.contains('.')
                && h.split('.').all(|label| {
                    (1..=63).contains(&label.len())
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
                && !h.ends_with(".local")
                && !h.ends_with(".localhost")
        })
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !ip.is_private()
                && !ip.is_documentation()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && a != 0
                && a < 224
                && !matches!(
                    (a, b, c),
                    (100, 64..=127, _) | (192, 0, 0) | (192, 88, 99) | (198, 18..=19, _)
                )
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..0x4000).contains(&a)
                && a != 0x2002
                && !(a == 0x2001 && (b < 0x200 || b == 0xdb8))
                && a != 0x3fff
        }
    }
}

fn check_url(m: &Manifest, raw: &str) -> Result<url::Url, String> {
    let u = url::Url::parse(raw).map_err(|_| "URL 格式错误")?;
    if raw.len() > 4096
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
        || !m.http_origins.contains(&u.origin().ascii_serialization())
        || u.scheme() != "https"
        || u.domain().is_none()
    {
        return Err("只允许清单声明的 HTTPS 来源，禁止凭据和片段".into());
    }
    Ok(u)
}

async fn http(m: &Manifest, call: Call) -> Result<Value, String> {
    let Call::Http {
        url,
        method,
        body,
        content_type,
    } = call
    else {
        unreachable!()
    };
    let u = check_url(m, &url)?;
    let domain = u.domain().ok_or("需要域名")?;
    let addrs: Vec<_> = tokio::net::lookup_host((domain, u.port_or_known_default().unwrap_or(443)))
        .await
        .map_err(|_| "域名解析失败")?
        .collect();
    if addrs.is_empty() || addrs.iter().any(|a| !public(a.ip())) {
        return Err("禁止访问非公网地址".into());
    }
    // Pin precisely the addresses just checked. Never follow a redirect or inherit proxies/cookies.
    let client = reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(domain, &addrs)
        .build()
        .map_err(|_| "无法初始化 HTTPS 客户端")?;
    exchange(client, u, method, body, content_type).await
}

pub(super) async fn exchange(
    client: reqwest::Client,
    u: url::Url,
    method: Option<String>,
    body: Option<String>,
    content_type: Option<String>,
) -> Result<Value, String> {
    let request = match method.as_deref().unwrap_or("GET") {
        "GET" if body.is_none() => client.get(u),
        "POST" => {
            let kind = content_type.as_deref().unwrap_or("application/json");
            if !matches!(
                kind,
                "application/json" | "text/plain" | "application/x-www-form-urlencoded"
            ) {
                return Err("不支持的内容类型".into());
            }
            client
                .post(u)
                .header("Content-Type", kind)
                .body(body.unwrap_or_default())
        }
        _ => return Err("仅支持 GET 和 POST".into()),
    };
    let mut response = request.send().await.map_err(|_| "HTTPS 请求失败")?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "读取响应失败")? {
        if bytes.len() + chunk.len() > 64 * 1024 {
            return Err("HTTP 响应超过 64 KiB".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(
        json!({"status":response.status().as_u16(),"text":String::from_utf8(bytes).map_err(|_|"响应不是 UTF-8 文本")?}),
    )
}

fn safe(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => Err("禁止符号链接".into()),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err("无法访问扩展数据目录".into()),
    }
}

fn root(dir: &Path, id: &str) -> Result<PathBuf, String> {
    let data = dir.join("resources");
    safe(&data)?;
    let path = data.join(id);
    safe(&path)?;
    Ok(path)
}

pub(super) fn purge(dir: &Path, id: &str) -> Result<(), String> {
    let path = root(dir, id)?;
    if path.exists() {
        fs::remove_dir_all(path).map_err(|_| "无法清除扩展数据")?;
    }
    Ok(())
}

fn file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if !(1..=96).contains(&name.len())
        || !name.as_bytes()[0].is_ascii_alphanumeric()
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err("文件名只允许字母、数字、点、短横线和下划线，不支持目录".into());
    }
    let path = dir.join(format!("file-{name}"));
    safe(&path)?;
    Ok(path)
}

fn names(dir: &Path) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).map_err(|_| "无法读取文件列表")? {
        let e = entry.map_err(|_| "无法读取文件列表")?;
        if e.file_type().is_ok_and(|t| t.is_file()) {
            if let Some(name) = e.file_name().to_str().and_then(|s| s.strip_prefix("file-")) {
                names.push(name.into());
            }
        }
    }
    names.sort();
    Ok(names)
}

fn database(dir: &Path, call: Call) -> Result<Value, String> {
    use Call::*;
    let (collection, key) = match &call {
        DbGet { collection, key }
        | DbPut {
            collection, key, ..
        }
        | DbDelete { collection, key } => (collection, Some(key)),
        DbScan {
            collection, after, ..
        } => (collection, after.as_ref()),
        _ => return Err("无效的数据库操作".into()),
    };
    if !super::manifest::token(collection) || key.is_some_and(|k| k.is_empty() || k.len() > 128) {
        return Err("无效的集合名或键".into());
    }
    let path = dir.join("store.sqlite");
    safe(&path)?;
    let db = Connection::open(path).map_err(|_| "无法打开扩展数据库")?;
    let error = |_: rusqlite::Error| "数据库操作失败或超过 16 MiB 配额".to_string();
    db.execute_batch("PRAGMA page_size=4096; PRAGMA max_page_count=4096;
        CREATE TABLE IF NOT EXISTS docs(c TEXT NOT NULL,k TEXT NOT NULL,v TEXT NOT NULL,PRIMARY KEY(c,k)) WITHOUT ROWID;").map_err(error)?;
    let decode =
        |s: String| serde_json::from_str::<Value>(&s).map_err(|_| "无效的 JSON 记录".to_string());
    match call {
        DbGet { collection, key } => db
            .query_row(
                "SELECT v FROM docs WHERE c=? AND k=?",
                params![collection, key],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(error)?
            .map(decode)
            .transpose()
            .map(|v| v.unwrap_or(Value::Null)),
        DbPut {
            collection,
            key,
            value,
        } => {
            db.execute(
                "INSERT OR REPLACE INTO docs VALUES(?,?,?)",
                params![collection, key, value.to_string()],
            )
            .map_err(error)?;
            Ok(Value::Null)
        }
        DbDelete { collection, key } => Ok(json!(
            db.execute(
                "DELETE FROM docs WHERE c=? AND k=?",
                params![collection, key]
            )
            .map_err(error)?
                > 0
        )),
        DbScan {
            collection,
            after,
            limit,
        } => {
            let mut stmt = db
                .prepare("SELECT k,v FROM docs WHERE c=? AND k>? ORDER BY k LIMIT ?")
                .map_err(error)?;
            let rows = stmt
                .query_map(
                    params![
                        collection,
                        after.unwrap_or_default(),
                        limit.unwrap_or(25).clamp(1, 100)
                    ],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .map_err(error)?;
            let mut records = vec![];
            let mut bytes = 0;
            for row in rows {
                let (k, v) = row.map_err(error)?;
                bytes += k.len() + v.len();
                if bytes > 96 * 1024 {
                    break;
                }
                records.push(json!({"key":k,"value":decode(v)?}));
            }
            Ok(Value::Array(records))
        }
        _ => unreachable!(),
    }
}

pub(super) fn run(dir: &Path, m: &Manifest, call: Call) -> Result<Value, String> {
    use Call::*;
    if matches!(call, Http { .. }) {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "网络服务不可用")?;
        let result = rt
            .block_on(async { tokio::time::timeout(Duration::from_secs(5), http(m, call)).await });
        rt.shutdown_background();
        return result.map_err(|_| "HTTPS 请求超时")?;
    }
    let dir = root(dir, &m.id)?;
    fs::create_dir_all(&dir).map_err(|_| "无法创建扩展数据目录")?;
    match call {
        ListFiles => Ok(json!(names(&dir)?)),
        ReadFile { name } => {
            let path = file(&dir, &name)?;
            if fs::metadata(&path).map_err(|_| "文件不存在")?.len() > 65536 {
                return Err("文件过大".into());
            }
            fs::read_to_string(path)
                .map(Value::String)
                .map_err(|_| "读取 UTF-8 文件失败".into())
        }
        WriteFile { name, text } => {
            let path = file(&dir, &name)?;
            if !path.exists() && names(&dir)?.len() >= 128 {
                return Err("文件上限 128 个".into());
            }
            crate::agent_plugins::write_bytes_atomic(&path, text.as_bytes())
                .map_err(|_| "文件写入失败")?;
            Ok(Value::Null)
        }
        RemoveFile { name } => fs::remove_file(file(&dir, &name)?)
            .map(|_| Value::Null)
            .map_err(|_| "删除文件失败".into()),
        _ => database(&dir, call),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deny_special_ipv4_ipv6_and_transition_ranges() {
        for ip in [
            "127.0.0.1",
            "10.0.0.2",
            "169.254.169.254",
            "100.64.0.1",
            "192.0.2.2",
            "239.1.2.3",
            "0.0.0.0",
            "::1",
            "::ffff:127.0.0.1",
            "fc00::1",
            "64:ff9b::c0a8:1",
            "2002:7f00:1::",
            "2001:db8::1",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        assert!(public("1.1.1.1".parse().unwrap()));
        assert!(public("2606:4700:4700::1111".parse().unwrap()));
    }
}
