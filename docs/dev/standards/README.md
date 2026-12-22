# Engineering Documentation & Collaboration Standards

This directory defines the authoritative meta-standards for documentation,
decision lifecycle, automated testing, and incident postmortems in Wavora.

These standards are flat, high-cohesion, and pragmatic. They govern how
knowledge is structured, how architectural consensus is ratified, and how
drift between code and documentation is prevented mechanically.

---

## Standards Suite

| Standard | Purpose & Scope |
| :--- | :--- |
| **[`taxonomy.md`](taxonomy.md)** | **Documentation Taxonomy & Pipeline**: The four-quadrant Diátaxis layout, public/internal firewall, repository root whitelist, and the knowledge crystallization pipeline. |
| **[`adr.md`](adr.md)** | **Architectural Decision Records**: The 3-question qualification test, YAML frontmatter schema, five-status in-place lifecycle (`draft`, `accepted`, `superseded`, `deprecated`, `rejected`), and canonical template. |
| **[`testing.md`](testing.md)** | **Automated Testing**: The `cargo-nextest` runner, tiered verification, crate-boundary test layout, async/isolation rules, and the automation boundary. |
| **[`postmortems.md`](postmortems.md)** | **Incident Postmortems**: Blameless timeline reconstruction, detection gap analysis, and defense-in-depth principles for user-facing defects and capability drift. |
| **[`style.md`](style.md)** | **Markdown & Hyperlink Style**: Canonical relative links, scope firewall, formatting rules, and austere reference prose guidelines. |

---

## Core Principles

1. **Mechanisms Over Exhortations**:
   Rules must be enforced by concrete mechanisms (compiler types, automated
   tests, and compile-free sync scripts) rather than natural-language warnings.
2. **Knowledge Crystallization**:
   Ad-hoc trial-and-error must never linger as loose notes. Engineering
   experience flows into automated tests, ADRs, explanation docs, or
   postmortems.
3. **Flat & Pragmatic**:
   Zero arbitrary directory nesting or meta-governance machinery. Every
   standard directly serves day-to-day engineering velocity and long-term
   maintainability.
