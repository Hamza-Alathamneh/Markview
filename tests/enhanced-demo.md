---
title: Enhanced Markdown
---

# Markdown, enhanced

This page uses the **Crossnote engine** behind VS Code's Markdown Preview Enhanced.

[TOC]

## Math

Inline math: $E = mc^2$.

$$
\int_0^1 x^2\,dx = \frac{1}{3}
$$

## Mermaid diagrams

```mermaid
flowchart LR
    A[Write Markdown] --> B[Click Preview]
    B --> C[Read the finished page]
    C --> A
```

## Graphviz diagrams

```dot
digraph notes {
    rankdir=LR;
    Markdown -> Crossnote -> Preview;
}
```

## Highlighted code

```python
def greeting(name: str) -> str:
    return f"Hello, {name}!"
```

## Extended formatting

Use ==highlighted text==, ~~strikethrough~~, H~2~O, and x^2^.

This statement has a footnote.[^note]

[^note]: Footnotes appear at the end of the document.

> [!TIP]
> Press **Ctrl+E** to switch back to your Markdown source.

| Feature | Format |
| --- | --- |
| Math | `$x^2$` |
| Table of contents | `[TOC]` |
| File imports | `@import "filename.md"` |

## HTML and CSS

<div style="padding: 20px; border: 1px solid #8edbcc; border-radius: 12px; background: #16302d;">
  <strong>Styled HTML</strong> is displayed as part of your document.
</div>

## Task list

- [x] Render Markdown Preview Enhanced syntax
- [ ] Write your next idea
