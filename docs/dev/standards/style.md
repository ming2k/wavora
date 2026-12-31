# Documentation Style & Hyperlink Standards

This document specifies the style guide, Markdown conventions, and hyperlink
standards for all documentation in Wavora.

---

## 1. Hyperlink Standards

1. **Relative Paths**: All cross-references between documentation files use
   explicit relative paths, e.g.
   `[ADR-0001](../../adr/0001-code-as-single-source-of-truth.md)`.
2. **Never Use Absolute File URLs**: Never write hardcoded local paths
   (`/home/...`, `file://...`) or absolute repository URLs that break across
   mirrors and forks. External links to `https://github.com/formastack/optics` and `https://github.com/formastack/portico` are
   permitted when citing the graphics frameworks or their ADRs.
3. **Target Existence**: Every relative link must resolve to a valid file.
   Dead links or broken anchors are defects.
4. **Anchor Hygiene**: When linking to a section header, use GitHub-flavored
   kebab-case anchors matching the heading text.
5. **Scope Firewall**: See [Documentation contracts](documentation.md)
   for the rule that public documentation must never link into `docs/dev/**`.

---

## 2. Formatting & Markdown Conventions

1. **Header Hierarchy**:
   - Exactly one `# Level 1 Heading` per file.
   - Subsections descend logically: `## Level 2`, then `### Level 3`. Never skip
     heading levels.
2. **Code Blocks**:
   - Always declare an explicit language identifier on fenced code blocks
     (`rust`, `bash`, `toml`, `json`, `xml`, `sql`, `yaml`, `text`). Never
     leave fences untyped.
3. **Lists and Tables**:
   - Use clean Markdown tables with aligned delimiters.
   - Prefer `-` for unordered bullets and `1.` for sequential procedures.
4. **Line Width**: Wrap prose at roughly 80 columns for readable diffs.

---

## 3. Tone and Vocabulary

1. **Audience Calibration**: Write for competent engineers and technical users.
   Be direct, factual, and concise.
2. **Active Voice and Imperative Procedures**: Prefer active voice; start
   procedural steps with imperative verbs.
3. **Austere Reference Prose**: In `docs/reference/`, eliminate narrative
   pleasantries and provide precise tables, parameter types, ranges, and
   defaults.
4. **Mechanisms Over Aspirations**: When describing a constraint, name the
   enforcing type, constant, test, or sync script rather than vague prose.
5. **Code as Single Source of Truth**: Never duplicate unguarded numeric limits
   across multiple docs. Anchor operational constants in
   `docs/reference/nonfunctional.md` (verified by `scripts/check-nfr-sync.sh`)
   and link there from explanation pages.
