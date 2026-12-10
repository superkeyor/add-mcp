//! A tool's agent guide: the Markdown file that `TOOL help guide` prints and whose first
//! paragraph is the MCP server's instructions. The Go guide package's contract.
//!
//! The format: a preamble, then sections that each start with `## slug: Title` and a
//! `Read when: ...` line; the first section is start. Headings inside code fences are text.

use crate::Error;

/// One `## slug: Title` part of the guide; body includes its heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub slug: String,
    pub title: String,
    pub hint: String,
    pub body: String,
}

/// A parsed guide. Tools may push generated sections, such as a command reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guide {
    pub preamble: String,
    pub sections: Vec<Section>,
}

/// `## slug: Title`, slug `[a-z][a-z0-9-]*` and a non-blank title.
fn heading(line: &str) -> Option<(&str, &str)> {
    let (slug, title) = line.strip_prefix("## ")?.split_once(": ")?;
    let mut chars = slug.chars();
    let slug_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let title_ok = title.chars().next().is_some_and(|c| !c.is_whitespace());
    (slug_ok && title_ok).then_some((slug, title))
}

impl Guide {
    /// Splits source into the preamble and its sections.
    pub fn parse(source: &str) -> Result<Guide, Error> {
        let source = source.replace("\r\n", "\n");
        let lines: Vec<&str> = source.trim_end_matches('\n').split('\n').collect();
        let mut preamble: Vec<&str> = vec![];
        let mut sections: Vec<Section> = vec![];
        let mut fence = false;
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            if line.starts_with("```") {
                fence = !fence;
            }
            let found = if fence { None } else { heading(line) };
            let Some((slug, title)) = found else {
                if line.starts_with("## ") && !fence {
                    return Err(Error(format!("guide: malformed section heading {line:?}")));
                }
                match sections.last_mut() {
                    Some(s) => {
                        s.body.push_str(line);
                        s.body.push('\n');
                    }
                    None => preamble.push(line),
                }
                i += 1;
                continue;
            };
            if sections.iter().any(|s| s.slug == slug) {
                return Err(Error(format!("guide: duplicate section {slug:?}")));
            }
            let Some(hint) = lines.get(i + 1).and_then(|l| l.strip_prefix("Read when: ")) else {
                return Err(Error(format!(
                    "guide: section {slug:?} must start with a Read when: line"
                )));
            };
            sections.push(Section {
                slug: slug.into(),
                title: title.into(),
                hint: hint.into(),
                body: format!("{line}\n{}\n", lines[i + 1]),
            });
            i += 2;
        }
        if fence {
            return Err(Error("guide: unterminated code fence".into()));
        }
        for s in &mut sections {
            s.body = s.body.trim_end_matches('\n').to_string() + "\n";
        }
        if sections.first().map(|s| s.slug.as_str()) != Some("start") {
            return Err(Error("guide: the first section must be start".into()));
        }
        Ok(Guide {
            preamble: preamble.join("\n").trim().to_string(),
            sections,
        })
    }

    /// The preamble's first paragraph, for the MCP initialize result.
    pub fn instructions(&self) -> &str {
        self.preamble.split("\n\n").next().unwrap_or("")
    }

    /// The preamble, an index of the sections and the start section when topics is
    /// blank; otherwise the comma-separated sections in guide order, each matched by its
    /// slug or a unique prefix of it.
    pub fn text(&self, topics: &str) -> Result<String, Error> {
        if topics.trim().is_empty() {
            let mut out = format!("{}\n\nSections:\n", self.preamble);
            for s in &self.sections {
                out += &format!(
                    "  {:<11} {:3} lines  {}\n",
                    s.slug,
                    s.body.matches('\n').count(),
                    s.hint
                );
            }
            return Ok(out + "\n" + &self.sections[0].body);
        }
        let slugs: Vec<&str> = self.sections.iter().map(|s| s.slug.as_str()).collect();
        let mut selected = vec![];
        for topic in topics.split(',') {
            let topic = topic.trim().to_lowercase();
            let matches: Vec<&str> = if slugs.contains(&topic.as_str()) {
                vec![topic.as_str()]
            } else {
                slugs
                    .iter()
                    .copied()
                    .filter(|s| !topic.is_empty() && s.starts_with(&topic))
                    .collect()
            };
            if matches.len() != 1 {
                return Err(Error(format!(
                    "unknown or ambiguous guide section {topic:?}; sections: {}",
                    slugs.join(", ")
                )));
            }
            selected.push(matches[0].to_string());
        }
        let bodies: Vec<&str> = self
            .sections
            .iter()
            .filter(|s| selected.contains(&s.slug))
            .map(|s| s.body.as_str())
            .collect();
        Ok(bodies.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Use demo for things. Call help first.

Second paragraph of the preamble.

## start: Core rules
Read when: always.

Start body.

## browser: Live pages
Read when: working on a page.

```
## not: a heading
```

## testing: Tests
Read when: testing.

Testing body.
";

    #[test]
    fn parse() {
        let g = Guide::parse(SAMPLE).unwrap();
        assert_eq!(g.instructions(), "Use demo for things. Call help first.");
        let slugs: Vec<&str> = g.sections.iter().map(|s| s.slug.as_str()).collect();
        assert_eq!(slugs, ["start", "browser", "testing"]);
        assert_eq!(g.sections[1].hint, "working on a page.");
        assert!(g.sections[1].body.contains("## not: a heading"));
        for bad in [
            "## broken\n",
            "## start: Core\nno hint\n",
            "intro\n## other: X\nRead when: x\n",
            "## start: A\nRead when: a\n## start: B\nRead when: b\n",
            "## start: A\nRead when: a\n```\n",
        ] {
            assert!(Guide::parse(bad).is_err(), "{bad:?}");
        }
        assert!(Guide::parse(&SAMPLE.replace('\n', "\r\n")).is_ok());
    }

    #[test]
    fn text() {
        let g = Guide::parse(SAMPLE).unwrap();
        let index = g.text("").unwrap();
        assert!(index.starts_with(&g.preamble) && index.ends_with(&g.sections[0].body));
        assert!(
            index.contains("  start         4 lines  always.\n"),
            "{index}"
        );
        assert!(!index.contains("Testing body"));
        assert_eq!(
            g.text("testing, BROW").unwrap(),
            g.sections[1].body.clone() + "\n" + &g.sections[2].body
        );
        for bad in ["nope", ",", "t,x"] {
            assert!(
                g.text(bad)
                    .unwrap_err()
                    .0
                    .contains("start, browser, testing")
            );
        }
    }
}
