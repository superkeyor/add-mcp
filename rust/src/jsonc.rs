//! Comment-preserving edits to JSON with comments and trailing commas (JSONC).
//!
//! Comments and trailing commas are masked with spaces, byte for byte, so offsets in the
//! masked text are offsets in the original; edits splice the original text there.

use crate::{Result, err};
use serde::Serialize;
use serde_json::Value;

pub struct Doc<'a> {
    raw: &'a str,
    masked: String,
    pub value: Value,
}

/// Comments and trailing commas replaced by spaces; line breaks and strings kept.
fn mask(raw: &str) -> String {
    let b = raw.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' && b[i] != b'\r' {
                    out[i] = b' ';
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let end = raw[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
                for c in &mut out[i..end] {
                    if *c != b'\n' && *c != b'\r' {
                        *c = b' ';
                    }
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    // Trailing commas, now that comments are blank.
    let mut i = 0;
    while i < out.len() {
        match out[i] {
            b'"' => {
                i += 1;
                while i < out.len() && out[i] != b'"' {
                    i += if out[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b',' => {
                let next = out[i + 1..]
                    .iter()
                    .position(|c| !c.is_ascii_whitespace())
                    .map(|p| out[i + 1 + p]);
                if matches!(next, Some(b'}') | Some(b']')) {
                    out[i] = b' ';
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    // Only ASCII bytes outside strings were replaced, by ASCII spaces.
    String::from_utf8(out).unwrap_or_default()
}

pub fn parse(raw: &str) -> Result<Doc<'_>> {
    let masked = mask(raw);
    let value: Value =
        serde_json::from_str(&masked).map_err(|_| crate::Error("invalid JSON".into()))?;
    if !value.is_object() {
        return err("expected a JSON object");
    }
    Ok(Doc { raw, masked, value })
}

enum Change<'v> {
    Set(&'v Value),
    Delete,
}

impl Doc<'_> {
    fn space(&self, pos: usize) -> usize {
        pos + self.masked[pos..]
            .bytes()
            .take_while(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n'))
            .count()
    }

    /// The JSON value starting at pos, and the offset after it.
    fn value_at(&self, pos: usize) -> Result<(Value, usize)> {
        let mut it = serde_json::Deserializer::from_str(&self.masked[pos..]).into_iter::<Value>();
        match it.next() {
            Some(Ok(v)) => Ok((v, pos + it.byte_offset())),
            _ => err("invalid JSON"),
        }
    }

    /// The new text with keys set to value, keeping everything else.
    pub fn set(&self, keys: &[&str], value: &Value) -> Result<String> {
        self.patch(0, keys, Change::Set(value))
    }

    /// The new text without keys' member, or the text unchanged if it has none.
    pub fn delete(&self, keys: &[&str]) -> Result<String> {
        self.patch(0, keys, Change::Delete)
    }

    fn patch(&self, pos: usize, keys: &[&str], change: Change) -> Result<String> {
        let raw = self.raw;
        let start = self.space(pos);
        if keys.is_empty() {
            let Change::Set(value) = change else {
                return err("nothing to delete");
            };
            let (_, end) = self.value_at(start)?;
            let indent = line_indent(raw, start);
            let text = pretty(value, &indent_unit(raw), &indent);
            return Ok(format!("{}{}{}", &raw[..start], text, &raw[end..]));
        }
        if self.masked.as_bytes().get(start) != Some(&b'{') {
            return err("expected an object");
        }
        let mut at = self.space(start + 1);
        let mut any_member = false;
        let mut previous_end = None;
        while self.masked.as_bytes().get(at) != Some(&b'}') {
            let (name, end) = self.value_at(at)?;
            let value_start = self.space(self.space(end) + 1);
            if name.as_str() == Some(keys[0]) {
                if keys.len() == 1 && matches!(change, Change::Delete) {
                    return self.delete_member(at, value_start, previous_end);
                }
                return self.patch(value_start, &keys[1..], change);
            }
            let (_, end) = self.value_at(value_start)?;
            any_member = true;
            previous_end = Some(end);
            at = self.space(end);
            if self.masked.as_bytes().get(at) != Some(&b',') {
                break;
            }
            at = self.space(at + 1);
        }
        let Change::Set(value) = change else {
            return Ok(raw.to_string());
        };
        // The missing keys wrap the value; the member goes before the first existing one
        // so that member's comma and comments survive.
        let mut nested = value.clone();
        for key in keys[1..].iter().rev() {
            nested = serde_json::json!({ *key: nested });
        }
        let unit = indent_unit(raw);
        let first = self.space(start + 1);
        if any_member {
            let indent = line_indent(raw, first);
            let multiline = raw[..first]
                .rsplit('\n')
                .next()
                .is_some_and(|l| l.trim().is_empty())
                && raw[..first].contains('\n');
            let member = member(
                keys[0],
                &nested,
                &unit,
                if multiline { &indent } else { "" },
            );
            let sep = if multiline {
                format!(",\n{indent}")
            } else {
                ", ".into()
            };
            return Ok(format!("{}{member}{sep}{}", &raw[..first], &raw[first..]));
        }
        let parent = line_indent(raw, start);
        let child = format!("{parent}{unit}");
        let member = member(keys[0], &nested, &unit, &child);
        if self.raw[start + 1..first].trim().is_empty() {
            // An empty object: replace its inside.
            return Ok(format!(
                "{}{{\n{child}{member}\n{parent}{}",
                &raw[..start],
                &raw[first..]
            ));
        }
        // Only comments inside: keep them after the new member.
        Ok(format!(
            "{}\n{child}{member}{}",
            &raw[..start + 1],
            &raw[start + 1..]
        ))
    }

    fn delete_member(
        &self,
        key_start: usize,
        value_start: usize,
        previous_end: Option<usize>,
    ) -> Result<String> {
        let raw = self.raw;
        let (_, mut end) = self.value_at(value_start)?;
        let after = self.space(end);
        if self.masked.as_bytes().get(after) == Some(&b',') {
            // A member follows: drop this one, its comma and the space up to the next.
            let rest = raw[after + 1..]
                .bytes()
                .take_while(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n'))
                .count();
            return Ok(format!("{}{}", &raw[..key_start], &raw[after + 1 + rest..]));
        }
        if let Some(prev) = previous_end {
            // The last member: drop it with the separator after the previous one.
            return Ok(format!("{}{}", &raw[..prev], &raw[end..]));
        }
        // The only member, with its trailing comma if any, and the line break and indent before it.
        if raw.as_bytes().get(after) == Some(&b',') {
            end = after + 1;
        }
        let trimmed = raw[..key_start].trim_end_matches([' ', '\t']);
        let head = match trimmed.strip_suffix('\n') {
            Some(h) => h.strip_suffix('\r').unwrap_or(h),
            None => &raw[..key_start],
        };
        Ok(format!("{head}{}", &raw[end..]))
    }
}

/// The leading whitespace of the line holding pos.
fn line_indent(raw: &str, pos: usize) -> String {
    let line_start = raw[..pos].rfind('\n').map_or(0, |i| i + 1);
    raw[line_start..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

/// The file's indentation step: the first indented line's indent, else two spaces.
fn indent_unit(raw: &str) -> String {
    raw.lines()
        .find_map(|l| {
            let ws: String = l.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            (!ws.is_empty() && l.len() > ws.len()).then_some(ws)
        })
        .unwrap_or_else(|| "  ".into())
}

/// value as indented JSON, its continuation lines starting at indent.
fn pretty(value: &Value, unit: &str, indent: &str) -> String {
    let mut buf = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(unit.as_bytes());
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
    value.serialize(&mut ser).expect("JSON values serialize");
    String::from_utf8(buf)
        .expect("JSON is UTF-8")
        .replace('\n', &format!("\n{indent}"))
}

fn member(key: &str, value: &Value, unit: &str, indent: &str) -> String {
    format!(
        "{}: {}",
        Value::String(key.into()),
        pretty(value, unit, indent)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn set_keeps_comments_and_indent() {
        let raw = "{\n  // keep\n  \"servers\": {\n    \"other\": {},\n  },\n}\n";
        let out = parse(raw)
            .unwrap()
            .set(
                &["servers", "peek"],
                &json!({"command": "x", "args": ["mcp"]}),
            )
            .unwrap();
        assert_eq!(
            out,
            "{\n  // keep\n  \"servers\": {\n    \"peek\": {\n      \"command\": \"x\",\n      \"args\": [\n        \"mcp\"\n      ]\n    },\n    \"other\": {},\n  },\n}\n"
        );
        assert_eq!(
            parse(&out).unwrap().value["servers"]["peek"]["command"],
            "x"
        );
    }

    #[test]
    fn set_into_empty_file_and_missing_key() {
        let out = parse("{}\n")
            .unwrap()
            .set(&["mcpServers", "peek"], &json!({"command": "x"}))
            .unwrap();
        assert_eq!(
            out,
            "{\n  \"mcpServers\": {\n    \"peek\": {\n      \"command\": \"x\"\n    }\n  }\n}\n"
        );
    }

    #[test]
    fn replace_and_delete() {
        let raw = r#"{"a": 1, "mcpServers": {"peek": {"command": "old"}, "wbs": {}}}"#;
        let d = parse(raw).unwrap();
        let out = d
            .set(&["mcpServers", "peek"], &json!({"command": "new"}))
            .unwrap();
        assert_eq!(
            parse(&out).unwrap().value["mcpServers"]["peek"]["command"],
            "new"
        );
        let out = d.delete(&["mcpServers", "peek"]).unwrap();
        assert_eq!(out, r#"{"a": 1, "mcpServers": {"wbs": {}}}"#);
        let out = parse(&out).unwrap().delete(&["mcpServers", "wbs"]).unwrap();
        assert_eq!(out, r#"{"a": 1, "mcpServers": {}}"#);
        assert_eq!(d.delete(&["mcpServers", "none"]).unwrap(), raw);
    }

    #[test]
    fn comment_text_with_multibyte_and_slashes_in_strings() {
        let raw = "{ /* é */ \"u\": \"http://x\", }";
        let d = parse(raw).unwrap();
        assert_eq!(d.value["u"], "http://x");
        let out = d.set(&["k"], &json!(1)).unwrap();
        assert!(out.contains("/* é */") && parse(&out).unwrap().value["k"] == 1);
    }
}
