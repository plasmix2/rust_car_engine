//! apex_engine: a small hand editor for the game's data, for a human to tweak by hand.
//! Runs a tiny web page on this PC (127.0.0.1 only) and opens it in the browser. It edits
//! `assets/cars/*.toml` and `settings.toml` next to it, keeps comments, checks the result still loads
//! as a car, and writes `<file>.bak` before saving. Run it from the game folder (or pass the folder).
#![allow(dead_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "console")]
#[path = "../car_def.rs"]
mod car_def;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

const PAGE: &str = include_str!("apex_engine.html");

fn main() {
    let root: PathBuf = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| std::env::current_dir().unwrap());
    if !root.join("assets/cars").is_dir() {
        eprintln!("No assets/cars in {}. Run apex_engine.exe from the game folder, or pass the folder as an argument.", root.display());
        std::process::exit(1);
    }
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port());
    println!("Apex Engine editor: {url}\n(close this window to quit)");
    open_browser(&url);
    for s in listener.incoming().flatten() {
        let _ = handle(s, &root);
    }
}

fn open_browser(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// "car:rally" -> assets/cars/rally.toml, "settings" -> settings.toml. Names are checked so a request
/// can never leave those folders.
fn file_path(root: &Path, id: &str) -> Option<PathBuf> {
    let ok = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if id == "settings" {
        return Some(root.join("settings.toml"));
    }
    let n = id.strip_prefix("car:")?;
    ok(n).then(|| root.join("assets/cars").join(format!("{n}.toml")))
}

fn handle(mut s: TcpStream, root: &Path) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let (head_end, len) = loop {
        let n = s.read(&mut tmp)?;
        if n == 0 { return Ok(()); }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
            let len = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
            break (p + 4, len);
        }
        if buf.len() > 1 << 20 { return Ok(()); }
    };
    while buf.len() < head_end + len {
        let n = s.read(&mut tmp)?;
        if n == 0 { break; }
        buf.extend_from_slice(&tmp[..n]);
    }
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let body = String::from_utf8_lossy(&buf[head_end..]).to_string();
    let mut it = head.lines().next().unwrap_or("").split_whitespace();
    let (method, path) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
    let (code, ctype, out) = match route(root, method, path, &body) {
        Ok((t, o)) => (200, t, o),
        Err(e) => (400, "text/plain", e),
    };
    write!(s, "HTTP/1.1 {code} X\r\nContent-Type: {ctype}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", out.len())?;
    s.write_all(out.as_bytes())
}

fn route(root: &Path, method: &str, path: &str, body: &str) -> Result<(&'static str, String), String> {
    if method == "GET" && path == "/" {
        return Ok(("text/html", PAGE.to_string()));
    }
    if method == "GET" && path == "/api/files" {
        let mut names: Vec<String> = std::fs::read_dir(root.join("assets/cars")).map_err(|e| e.to_string())?
            .flatten().filter_map(|e| e.path().file_stem().map(|s| s.to_string_lossy().to_string()))
            .filter(|n| e_is_toml(root, n)).collect();
        names.sort();
        let mut list: Vec<serde_json::Value> = names.iter().map(|n| serde_json::json!({"id": format!("car:{n}"), "label": format!("Car: {n}")})).collect();
        list.push(serde_json::json!({"id": "settings", "label": "Game settings"}));
        return Ok(("application/json", serde_json::to_string(&list).unwrap()));
    }
    let id = path.strip_prefix("/api/file/").ok_or("not found")?;
    let p = file_path(root, id).ok_or("bad name")?;
    match method {
        "GET" => {
            let text = if p.exists() { std::fs::read_to_string(&p).map_err(|e| e.to_string())? } else { String::new() };
            let v: toml::Value = toml::from_str(&text).map_err(|e| e.to_string())?;
            Ok(("application/json", serde_json::to_string(&v).map_err(|e| e.to_string())?))
        }
        "PUT" => {
            let req: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
            let old = if p.exists() { std::fs::read_to_string(&p).map_err(|e| e.to_string())? } else { String::new() };
            let mut doc: toml_edit::DocumentMut = old.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
            for c in req["changes"].as_array().ok_or("no changes")? {
                let path: Vec<&str> = c["path"].as_str().ok_or("bad path")?.split('.').collect();
                let v = to_item(&c["value"]).ok_or("unsupported value")?;
                let mut t = doc.as_table_mut();
                for k in &path[..path.len() - 1] {
                    t = t.entry(k).or_insert(toml_edit::table()).as_table_mut().ok_or("not a table")?;
                }
                let last = path[path.len() - 1];
                // keep the trailing `# comment` of the line
                let suffix = t.get(last).and_then(|i| i.as_value()).and_then(|o| o.decor().suffix().cloned());
                let mut nv = v;
                if let (Some(sfx), Some(val)) = (suffix, nv.as_value_mut()) { val.decor_mut().set_suffix(sfx); }
                t.insert(last, nv);
            }
            let new = doc.to_string();
            if id.starts_with("car:") {
                toml::from_str::<car_def::CarDef>(&new).map_err(|e| format!("the car would no longer load: {e}"))?;
            } else {
                toml::from_str::<toml::Value>(&new).map_err(|e| e.to_string())?;
            }
            if p.exists() { std::fs::write(p.with_extension("toml.bak"), &old).map_err(|e| e.to_string())?; }
            std::fs::write(&p, new).map_err(|e| e.to_string())?;
            Ok(("application/json", "{}".into()))
        }
        _ => Err("bad method".into()),
    }
}

fn e_is_toml(root: &Path, stem: &str) -> bool { root.join("assets/cars").join(format!("{stem}.toml")).is_file() }

fn to_item(v: &serde_json::Value) -> Option<toml_edit::Item> {
    use serde_json::Value::*;
    Some(toml_edit::Item::Value(match v {
        Bool(b) => (*b).into(),
        String(s) => s.as_str().into(),
        Number(n) => if let Some(i) = n.as_i64().filter(|_| !n.to_string().contains('.')) { i.into() } else { n.as_f64()?.into() },
        Array(a) => {
            let mut arr = toml_edit::Array::new();
            for x in a { arr.push(to_item(x)?.into_value().ok()?); }
            arr.into()
        }
        _ => return None,
    }))
}
