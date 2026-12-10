"""A tool's agent guide: the Markdown file that TOOL help guide prints and whose first paragraph is the MCP
server's instructions. The Go guide package's contract.

The format: a preamble, then sections that each start with "## slug: Title" and a "Read when: ..." line; the
first section is start. Headings inside code fences are text.
"""
from dataclasses import dataclass, field
import re

HEADING = re.compile(r"^## ([a-z][a-z0-9-]*): (\S.*)$")


class GuideError(ValueError):
    """A malformed guide, or an unknown or ambiguous section."""


@dataclass
class Section:
    slug: str
    title: str
    hint: str
    body: str       # includes the heading


@dataclass
class Guide:
    """A parsed guide. Tools may append generated sections, such as a command reference."""
    preamble: str
    sections: list = field(default_factory=list)

    @property
    def instructions(self):
        """The preamble's first paragraph, for the MCP initialize result."""
        return self.preamble.split("\n\n", 1)[0]

    def text(self, topics=""):
        """The preamble, an index of the sections and the start section when topics is blank; otherwise the
        comma-separated sections in guide order, each matched by its slug or a unique prefix of it."""
        if not topics.strip():
            index = "".join(f"  {s.slug:<11} {s.body.count(chr(10)):3d} lines  {s.hint}\n" for s in self.sections)
            return f"{self.preamble}\n\nSections:\n{index}\n{self.sections[0].body}"
        slugs = [s.slug for s in self.sections]
        selected = set()
        for topic in topics.split(","):
            topic = topic.strip().lower()
            matches = [topic] if topic in slugs else [s for s in slugs if topic and s.startswith(topic)]
            if len(matches) != 1:
                raise GuideError(f"unknown or ambiguous guide section {topic!r}; sections: {', '.join(slugs)}")
            selected.add(matches[0])
        return "\n".join(s.body for s in self.sections if s.slug in selected)


def parse(source):
    """Split source into the preamble and its sections; raises GuideError when malformed."""
    lines = source.replace("\r\n", "\n").rstrip("\n").split("\n")
    preamble, sections, fence, i = [], [], False, 0
    while i < len(lines):
        line = lines[i]
        if line.startswith("```"):
            fence = not fence
        match = None if fence else HEADING.match(line)
        if match is None:
            if line.startswith("## ") and not fence:
                raise GuideError(f"guide: malformed section heading {line!r}")
            if sections:
                sections[-1].body += line + "\n"
            else:
                preamble.append(line)
            i += 1
            continue
        slug = match.group(1)
        if any(s.slug == slug for s in sections):
            raise GuideError(f"guide: duplicate section {slug!r}")
        if i + 1 >= len(lines) or not lines[i + 1].startswith("Read when: "):
            raise GuideError(f"guide: section {slug!r} must start with a Read when: line")
        sections.append(Section(slug, match.group(2), lines[i + 1][len("Read when: "):], line + "\n" + lines[i + 1] + "\n"))
        i += 2
    if fence:
        raise GuideError("guide: unterminated code fence")
    for s in sections:
        s.body = s.body.rstrip("\n") + "\n"
    if not sections or sections[0].slug != "start":
        raise GuideError("guide: the first section must be start")
    return Guide("\n".join(preamble).strip(), sections)
