//! Comment-preserving edits to a client's server map in JSON(C), TOML and YAML, and the
//! locked, verified rewrite of its config file.

use crate::catalog::{Client, atomic_file, create_private_dir};
use crate::sys::{look_path, same_file};
use crate::{Error, Result, err, jsonc};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

const MAX_CONFIG: u64 = 16 << 20;
const BOM: &str = "\u{feff}";

#[derive(Debug, Clone)]
pub struct Server {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

impl Server {
    /// The entry this server needs in client c; native is OpenCode's own nested map.
    pub fn entry(&self, c: &Client, native: bool) -> Value {
        if c.shape == "opencode" {
            let mut command = vec![self.command.clone()];
            command.extend(self.args.iter().cloned());
            let mut m = json!({"type": "local", "command": command, "environment": {}});
            if !native {
                m["enabled"] = json!(true);
            }
            return m;
        }
        let mut m = json!({"command": self.command, "args": self.args});
        if c.shape == "copilot" {
            m["type"] = json!("stdio");
            m["tools"] = json!(["*"]);
        }
        if c.shape == "kimi" {
            m["transport"] = json!("stdio");
        }
        m
    }
}

/// The same launcher, also when one names it by PATH and the other by full path.
fn same_command(a: &Value, b: &Value) -> bool {
    if a == b {
        return true;
    }
    let (Some(old), Some(new)) = (a.as_str(), b.as_str()) else {
        return false;
    };
    matches!((look_path(old), look_path(new)), (Some(x), Some(y)) if same_file(&x, &y))
}

/// configured, or "different launch command|arguments|settings".
pub fn registration_state(old: &Value, desired: &Value) -> String {
    let Some(current) = old.as_object() else {
        return "different launch settings".into();
    };
    let null = Value::Null;
    let get = |k: &str| current.get(k).unwrap_or(&null);
    if let Some(cmd) = desired["command"].as_array() {
        // OpenCode keeps the executable and arguments in one array.
        let Some(actual) = get("command").as_array().filter(|a| !a.is_empty()) else {
            return "different launch command".into();
        };
        if !same_command(&actual[0], &cmd[0]) {
            return "different launch command".into();
        }
        if actual[1..] != cmd[1..] {
            return "different launch arguments".into();
        }
    } else {
        if !same_command(get("command"), &desired["command"]) {
            return "different launch command".into();
        }
        if get("args") != &desired["args"] {
            return "different launch arguments".into();
        }
    }
    for (key, value) in desired.as_object().into_iter().flatten() {
        if key == "command"
            || key == "args"
            || ((key == "environment" || key == "tools") && current.contains_key(key))
        {
            continue;
        }
        if get(key) != value {
            return "different launch settings".into();
        }
    }
    "configured".into()
}

/// An edit's outcome: a status, and the new file text when there is one to write.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub status: String,
    pub output: Option<String>,
}

fn status(s: impl Into<String>) -> Result<Edit> {
    Ok(Edit {
        status: s.into(),
        output: None,
    })
}

fn ready(text: String) -> Result<Edit> {
    Ok(Edit {
        status: "ready".into(),
        output: Some(text),
    })
}

/// desired merged over the old entry, so the entry's other settings survive a replace.
fn merged(old: Option<&Value>, desired: Value) -> Value {
    let Some(Value::Object(old)) = old else {
        return desired;
    };
    let mut out = old.clone();
    for (k, v) in desired.as_object().cloned().unwrap_or_default() {
        if (k == "environment" || k == "tools") && out.contains_key(&k) {
            continue;
        }
        out.insert(k, v);
    }
    Value::Object(out)
}

/// The keys that lead to the server map, and the map if there is one.
type Group<'a> = (Vec<String>, Option<&'a Map<String, Value>>);

/// The server map of a parsed document; OpenCode's native nested map when name is in it
/// or it is the only member.
fn group<'a>(doc: &'a Value, c: &Client, name: Option<&str>) -> Result<Group<'a>> {
    let g = match doc.get(&c.key) {
        None | Some(Value::Null) => return Ok((vec![c.key.clone()], None)),
        Some(Value::Object(g)) => g,
        Some(_) => return err("server list is not a map"),
    };
    if c.resolver == "opencode"
        && let Some(Value::Object(native)) = g.get("servers")
        && (name.is_some_and(|n| native.contains_key(n)) || g.len() == 1)
    {
        return Ok((vec![c.key.clone(), "servers".into()], Some(native)));
    }
    Ok((vec![c.key.clone()], Some(g)))
}

/// The change that registers s: status ready with the new text, or the entry's state.
pub fn plan(raw: &str, c: &Client, s: &Server, replace: bool) -> Result<Edit> {
    let text = if raw.trim().is_empty() {
        match c.format.as_str() {
            "json" => "{}\n",
            _ => "",
        }
    } else {
        raw
    };
    let doc = parse(text, c)?;
    let (keys, g) = group(&doc, c, Some(&s.name))?;
    let desired = s.entry(c, keys.len() == 2);
    let old = g.and_then(|g| g.get(&s.name));
    if let Some(old) = old {
        let state = registration_state(old, &desired);
        if state == "configured" || !replace {
            return status(state);
        }
    }
    let value = merged(old, desired);
    let mut path: Vec<&str> = keys.iter().map(String::as_str).collect();
    path.push(&s.name);
    let out = match c.format.as_str() {
        "json" => jsonc::parse(text)?.set(&path, &value)?,
        "toml" => toml_set(text, &path, &value)?,
        _ => yaml_set(text, &doc, &path, Some(&value))?,
    };
    ready(out)
}

/// The change that removes name: status absent when there is no entry, else ready.
pub fn unplan(raw: &str, c: &Client, name: &str) -> Result<Edit> {
    if raw.trim().is_empty() {
        return status("absent");
    }
    let doc = parse(raw, c)?;
    let (_, g) = group(&doc, c, None)?;
    let mut places: Vec<Vec<&str>> = Vec::new();
    if g.is_some_and(|g| g.contains_key(name)) {
        places.push(vec![&c.key, name]);
    }
    // OpenCode may also keep the entry in its native nested map.
    if c.resolver == "opencode" && doc[&c.key]["servers"].get(name).is_some() {
        places.push(vec![&c.key, "servers", name]);
    }
    if places.is_empty() {
        return status("absent");
    }
    let mut text = raw.to_string();
    for p in places {
        text = match c.format.as_str() {
            "json" => jsonc::parse(&text)?.delete(&p)?,
            "toml" => toml_delete(&text, &p)?,
            _ => {
                let doc = parse(&text, c)?;
                yaml_set(&text, &doc, &p, None)?
            }
        };
    }
    ready(text)
}

fn parse(text: &str, c: &Client) -> Result<Value> {
    let bad = |e: String| Error(e);
    let v: Value = match c.format.as_str() {
        "json" => return Ok(jsonc::parse(text)?.value),
        "toml" => toml::from_str(text).map_err(|e| bad(e.to_string()))?,
        "yaml-1.1" => {
            if text.trim().is_empty() {
                json!({})
            } else {
                serde_yaml_ng::from_str(text).map_err(|e| bad(e.to_string()))?
            }
        }
        _ => return err("unsupported config format"),
    };
    if !v.is_object() {
        return err("expected a map at the top of the config");
    }
    Ok(v)
}

// ---- TOML

fn toml_value(v: &Value) -> toml_edit::Value {
    match v {
        Value::Bool(b) => (*b).into(),
        Value::Number(n) => n
            .as_i64()
            .map(Into::into)
            .unwrap_or_else(|| n.as_f64().unwrap_or_default().into()),
        Value::String(s) => s.as_str().into(),
        Value::Array(a) => a
            .iter()
            .map(toml_value)
            .collect::<toml_edit::Array>()
            .into(),
        Value::Object(m) => {
            let mut t = toml_edit::InlineTable::new();
            for (k, v) in m {
                t.insert(k, toml_value(v));
            }
            t.into()
        }
        Value::Null => "".into(),
    }
}

fn toml_set(text: &str, path: &[&str], value: &Value) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| Error(e.to_string()))?;
    let (name, parents) = path.split_last().expect("a path");
    let mut table: &mut dyn toml_edit::TableLike = doc.as_table_mut();
    for key in parents {
        if table.get(key).is_none() {
            let mut t = toml_edit::Table::new();
            t.set_implicit(true);
            table.insert(key, toml_edit::Item::Table(t));
        }
        table = table
            .get_mut(key)
            .and_then(toml_edit::Item::as_table_like_mut)
            .ok_or_else(|| Error("server list is not a table".into()))?;
    }
    let fields = value.as_object().cloned().unwrap_or_default();
    match table
        .get_mut(name)
        .and_then(toml_edit::Item::as_table_like_mut)
    {
        // Replace field by field, so the entry's comments and other settings stay.
        Some(entry) => {
            for (k, v) in &fields {
                if entry.get(k).and_then(|i| i.as_value()).map(toml_to_json) != Some(v.clone()) {
                    entry.insert(k, toml_edit::Item::Value(toml_value(v)));
                }
            }
        }
        None => {
            let mut t = toml_edit::Table::new();
            for (k, v) in &fields {
                t.insert(k, toml_edit::Item::Value(toml_value(v)));
            }
            table.insert(name, toml_edit::Item::Table(t));
        }
    }
    Ok(doc.to_string())
}

fn toml_to_json(v: &toml_edit::Value) -> Value {
    toml::from_str::<Value>(&format!("x = {v}"))
        .map(|mut m| m["x"].take())
        .unwrap_or(Value::Null)
}

fn toml_delete(text: &str, path: &[&str]) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| Error(e.to_string()))?;
    let (name, parents) = path.split_last().expect("a path");
    let mut table: &mut dyn toml_edit::TableLike = doc.as_table_mut();
    for key in parents {
        let Some(t) = table
            .get_mut(key)
            .and_then(toml_edit::Item::as_table_like_mut)
        else {
            return Ok(text.into());
        };
        table = t;
    }
    table.remove(name);
    let mut out = doc.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

// ---- YAML: edited as text, the result checked by parsing it again

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn content(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && !t.starts_with('#')
}

/// The key a mapping line at this indent names, plain or quoted.
fn line_key(line: &str) -> Option<(String, &str)> {
    let t = line.trim_start_matches(' ');
    let (key, rest) = if let Some(q) = t.strip_prefix('"') {
        let end = q.find('"')?;
        (q[..end].to_string(), q[end + 1..].strip_prefix(':')?)
    } else if let Some(q) = t.strip_prefix('\'') {
        let end = q.find('\'')?;
        (q[..end].to_string(), q[end + 1..].strip_prefix(':')?)
    } else {
        let end = t.find(':')?;
        (t[..end].trim_end().to_string(), &t[end + 1..])
    };
    (rest.is_empty() || rest.starts_with([' ', '\t'])).then_some((key, rest))
}

fn yaml_key(k: &str) -> String {
    let plain = !k.is_empty()
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !k.starts_with('-');
    if plain {
        k.into()
    } else {
        Value::String(k.into()).to_string()
    }
}

/// A map as block YAML lines at indent; scalars and lists as JSON, which YAML reads as flow style.
fn yaml_block(m: &Map<String, Value>, indent: usize, unit: usize) -> String {
    let pad = " ".repeat(indent);
    let mut out = String::new();
    for (k, v) in m {
        match v {
            Value::Object(inner) if !inner.is_empty() => {
                out += &format!(
                    "{pad}{}:\n{}",
                    yaml_key(k),
                    yaml_block(inner, indent + unit, unit)
                );
            }
            _ => out += &format!("{pad}{}: {v}\n", yaml_key(k)),
        }
    }
    out
}

/// The span of lines [start, end) holding the mapping entry key at indent, within lines[from..to].
fn find_entry(
    lines: &[&str],
    from: usize,
    to: usize,
    indent: usize,
    key: &str,
) -> Option<(usize, usize)> {
    let i = (from..to).find(|&i| {
        content(lines[i])
            && indent_of(lines[i]) == indent
            && line_key(lines[i]).is_some_and(|(k, _)| k == key)
    })?;
    let mut end = i + 1;
    let mut last = i + 1;
    while end < to && (!content(lines[end]) || indent_of(lines[end]) > indent) {
        end += 1;
        if content(lines[end - 1]) {
            last = end;
        }
    }
    Some((i, last))
}

/// path [key, name] set to value (None removes it), checked against the parsed document.
fn yaml_set(text: &str, doc: &Value, path: &[&str], value: Option<&Value>) -> Result<String> {
    let [key, name] = path else {
        return err("YAML config needs manual editing");
    };
    let manual = || Error("existing YAML layout needs manual editing; use --print".into());
    let mut expected = doc.clone();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let original = lines.clone();
    let view: Vec<&str> = original.iter().map(String::as_str).collect();
    let top = (0..view.len()).find(|&i| {
        content(view[i])
            && indent_of(view[i]) == 0
            && line_key(view[i]).is_some_and(|(k, _)| k == *key)
    });
    let unit = view
        .iter()
        .map(|l| indent_of(l))
        .find(|&n| n > 0)
        .unwrap_or(2);
    match (top, value) {
        (None, None) => return Ok(text.into()),
        (None, Some(v)) => {
            let mut m = Map::new();
            m.insert((*name).into(), v.clone());
            let mut out = text.to_string();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out += &format!("{}:\n{}", yaml_key(key), yaml_block(&m, unit, unit));
            expected[*key] = json!({ *name: v });
            return check(out, &expected);
        }
        (Some(top), _) => {
            let (_, rest) = line_key(view[top]).ok_or_else(manual)?;
            let rest = rest.split(" #").next().unwrap_or("").trim();
            let block_end = (top + 1..view.len())
                .find(|&i| content(view[i]) && indent_of(view[i]) == 0)
                .unwrap_or(view.len());
            let child = (top + 1..block_end)
                .find(|&i| content(view[i]))
                .map_or(unit, |i| indent_of(view[i]));
            match rest {
                "" => {}
                "{}" if value.is_some() => lines[top] = format!("{}:", yaml_key(key)),
                _ => return Err(manual()),
            }
            let found = find_entry(&view, top + 1, block_end, child, name);
            let mut insert_at = top + 1;
            if let Some((start, end)) = found {
                lines.drain(start..end);
                insert_at = start;
            }
            let group = expected[*key]
                .as_object_mut()
                .map(std::mem::take)
                .unwrap_or_default();
            let mut group = group;
            match value {
                Some(v) => {
                    let mut m = Map::new();
                    m.insert((*name).into(), v.clone());
                    let block = yaml_block(&m, child, unit);
                    for (n, l) in block.lines().enumerate() {
                        lines.insert(insert_at + n, l.to_string());
                    }
                    group.insert((*name).into(), v.clone());
                }
                None => {
                    group.remove(*name);
                    let left = lines[top + 1..]
                        .iter()
                        .take_while(|l| !content(l) || indent_of(l) > 0)
                        .any(|l| content(l));
                    if !left {
                        lines[top] = format!("{}: {{}}", yaml_key(key));
                    }
                }
            }
            expected[*key] = Value::Object(group);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    check(out, &expected)
}

fn check(out: String, expected: &Value) -> Result<String> {
    let actual: Value = serde_yaml_ng::from_str(&out)
        .map_err(|_| Error("could not edit the YAML config; use --print".into()))?;
    if &actual != expected {
        return err("existing YAML layout needs manual editing; use --print");
    }
    Ok(out)
}

// ---- files

/// The config's text without a BOM, whether it had one, and its mode; empty when missing.
fn read_config(path: &Path) -> Result<Option<(String, bool, u32)>> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !meta.is_file() || meta.len() > MAX_CONFIG {
        return err("expected regular config file under 16 MiB");
    }
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8(bytes).map_err(|_| Error("config is not UTF-8 text".into()))?;
    let bom = text.starts_with(BOM);
    #[cfg(unix)]
    let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
    #[cfg(not(unix))]
    let mode = 0o600;
    Ok(Some((text.trim_start_matches(BOM).to_string(), bom, mode)))
}

/// The text of the config at path, "" when it does not exist.
pub fn read_text(path: &Path) -> Result<String> {
    Ok(read_config(path)?.map(|(t, _, _)| t).unwrap_or_default())
}

pub fn install(path: &Path, c: &Client, s: &Server, replace: bool) -> Result<String> {
    rewrite(
        path,
        true,
        |raw| {
            plan(raw, c, s, replace).map_err(|e| {
                if replace {
                    e
                } else {
                    Error("couldn’t read configuration. Use --print for manual setup".into())
                }
            })
        },
        |saved| plan(saved, c, s, false).is_ok_and(|e| e.status == "configured"),
        "added",
    )
}

pub fn uninstall(path: &Path, c: &Client, name: &str) -> Result<String> {
    rewrite(
        path,
        false,
        |raw| unplan(raw, c, name),
        |saved| unplan(saved, c, name).is_ok_and(|e| e.status == "absent"),
        "removed",
    )
}

/// Apply change to the config at path under a lock, write it atomically and verify the
/// saved file. Returns change's status when there is nothing to write. With create
/// false, a missing file is passed to change as empty and never created.
fn rewrite(
    path: &Path,
    create: bool,
    change: impl Fn(&str) -> Result<Edit>,
    verify: impl Fn(&str) -> bool,
    done: &str,
) -> Result<String> {
    let mut path: PathBuf = path.to_path_buf();
    // Resolve existing links before replacing a file; refuse dangling ones.
    if std::fs::symlink_metadata(&path).is_ok() {
        path = path.canonicalize()?;
    } else if !create {
        let next = change("")?;
        if next.output.is_some() {
            return err("nothing to change in a missing config");
        }
        return Ok(next.status);
    }
    create_private_dir(path.parent().unwrap_or(Path::new(".")))?;
    let lock = PathBuf::from(format!("{}.mcpkit.lock", path.display()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock)
        .map_err(|e| Error(format!("config busy or inaccessible: {e}")))?;
    struct Unlock(PathBuf);
    impl Drop for Unlock {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _unlock = Unlock(lock);
    let before = read_config(&path)?;
    let (raw, bom, mode) = before.clone().unwrap_or((String::new(), false, 0o600));
    let next = change(&raw)?;
    let Some(output) = next.output else {
        return Ok(next.status);
    };
    if read_config(&path)? != before {
        return err("config changed during setup; retry");
    }
    let data = if bom {
        format!("{BOM}{output}")
    } else {
        output
    };
    atomic_file(&path, data.as_bytes(), mode)?;
    let saved =
        read_text(&path).map_err(|e| Error(format!("could not verify the saved config: {e}")))?;
    if !verify(&saved) {
        return err("could not verify the saved entry");
    }
    Ok(done.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(format: &str, key: &str) -> Client {
        Client {
            format: format.into(),
            key: key.into(),
            shape: "standard".into(),
            ..Default::default()
        }
    }

    fn server(cmd: &str) -> Server {
        Server {
            name: "peek".into(),
            command: cmd.into(),
            args: vec!["mcp".into()],
        }
    }

    const CASES: [(&str, &str, &str); 4] = [
        (
            "json",
            "servers",
            "{\n // keep this\n \"servers\": {\"other\": {},},\n}",
        ),
        (
            "toml",
            "mcp_servers",
            "# keep this\n[mcp_servers.other]\ncommand='x'\n",
        ),
        (
            "toml",
            "mcp_servers",
            "# keep this\n\n[mcp_servers.other]\ncommand='x'\n\n[general]\nx = 1\n",
        ),
        (
            "yaml-1.1",
            "mcp_servers",
            "# keep this\nmcp_servers:\n  other:\n    command: x\n",
        ),
    ];

    #[test]
    fn preserve_add_conflict_replace() {
        for (format, key, raw) in CASES {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("fixture");
            std::fs::write(&path, raw).unwrap();
            let c = client(format, key);
            let mut s = server("/Program Files/a b");
            for want in ["added", "configured"] {
                assert_eq!(install(&path, &c, &s, false).unwrap(), want, "{format}");
            }
            let b = std::fs::read_to_string(&path).unwrap();
            assert!(
                b.contains("keep this") && b.contains("other"),
                "{format}: {b}"
            );
            s.command = "new".into();
            assert_eq!(
                install(&path, &c, &s, false).unwrap(),
                "different launch command"
            );
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                b,
                "conflict changed the file"
            );
            assert_eq!(install(&path, &c, &s, true).unwrap(), "added", "{format}");
            let after = std::fs::read_to_string(&path).unwrap();
            assert!(
                after.contains("keep this") && after.contains("other"),
                "{format}: {after}"
            );
        }
    }

    #[test]
    fn remove_keeps_the_rest() {
        for (format, key, raw) in CASES {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("fixture");
            std::fs::write(&path, raw).unwrap();
            let c = client(format, key);
            assert_eq!(
                install(&path, &c, &server("/bin/peek"), false).unwrap(),
                "added"
            );
            for want in ["removed", "absent"] {
                assert_eq!(uninstall(&path, &c, "peek").unwrap(), want, "{format}");
            }
            let b = std::fs::read_to_string(&path).unwrap();
            assert!(
                b.contains("keep this") && b.contains("other") && !b.contains("peek"),
                "{format}: {b}"
            );
        }
    }

    #[test]
    fn remove_toml_subtables_and_last_entry() {
        let c = client("toml", "mcp_servers");
        let raw = "[mcp_servers.other]\ncommand = 'x'\n\n[mcp_servers.peek]\ncommand = 'peek'\nargs = ['mcp']\n\n[mcp_servers.peek.env]\nA = '1'\n";
        let e = unplan(raw, &c, "peek").unwrap();
        assert_eq!(e.output.unwrap(), "[mcp_servers.other]\ncommand = 'x'\n");
        let e = unplan("[mcp_servers]\npeek.command = 'peek'\n", &c, "peek").unwrap();
        assert!(!e.output.unwrap().contains("peek"));
    }

    #[test]
    fn remove_native_opencode() {
        let c = Client {
            format: "json".into(),
            key: "mcp".into(),
            shape: "opencode".into(),
            resolver: "opencode".into(),
            ..Default::default()
        };
        let e = unplan(r#"{"mcp":{"servers":{"peek":{},"other":{}}}}"#, &c, "peek").unwrap();
        let out = e.output.unwrap();
        assert!(!out.contains("peek") && out.contains("other"), "{out}");
    }

    #[test]
    fn remove_missing_file_is_not_created() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing").join("mcp.json");
        assert_eq!(
            uninstall(&path, &client("json", "mcpServers"), "peek").unwrap(),
            "absent"
        );
        assert!(!path.parent().unwrap().exists());
    }

    #[test]
    fn remove_keeps_strict_json_strict() {
        let raw = r#"{"theme": "dark", "mcpServers": {"peek": {"command": "peek"}, "wbs": {"command": "wbs"}}}"#;
        let out = unplan(raw, &client("json", "mcpServers"), "peek")
            .unwrap()
            .output
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["mcpServers"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn yaml_new_key_and_empty_flow_map() {
        let c = client("yaml-1.1", "mcp_servers");
        let out = plan("model: x\n", &c, &server("/bin/peek"), false)
            .unwrap()
            .output
            .unwrap();
        assert_eq!(
            out,
            "model: x\nmcp_servers:\n  peek:\n    command: \"/bin/peek\"\n    args: [\"mcp\"]\n"
        );
        let out = plan("mcp_servers: {}\n", &c, &server("/bin/peek"), false)
            .unwrap()
            .output
            .unwrap();
        assert!(out.starts_with("mcp_servers:\n  peek:"), "{out}");
        let removed = unplan(&out, &c, "peek").unwrap().output.unwrap();
        assert_eq!(removed, "mcp_servers: {}\n");
    }

    #[test]
    fn registration_state_explains_difference() {
        let desired = json!({"command": "/bin/sh", "args": ["mcp"]});
        let mut current = json!({"command": "/bin/sh", "args": ["mcp"]});
        assert_eq!(registration_state(&current, &desired), "configured");
        current["args"] = json!(["other"]);
        assert_eq!(
            registration_state(&current, &desired),
            "different launch arguments"
        );
        current["command"] = json!("different-binary");
        assert_eq!(
            registration_state(&current, &desired),
            "different launch command"
        );
    }
}
