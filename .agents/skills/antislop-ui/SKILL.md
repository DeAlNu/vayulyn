---
name: antislop-ui
description: >-
  Design & UX anti-slop skill adapted from miqdadbadjuber/anti-slop and CollectiveBrain
  Design & UX category. Activate ONLY when designing, redesigning, or auditing UI components,
  layouts, colors, contrast, accessibility, and motion in apps/desktop/src or browser extension.
---

# Anti-Slop UI Craft & Accessibility Gate

Load this skill during **Wave 3 (Anti-Slop UI/UX)** or whenever editing `.tsx` / `.css` files.

## Checklist
1. **Direction Check:** Verify changes obey `DESIGN.md` tokens (`--bg-canvas`, `--bg-chrome`, `--border`, `--accent`, `--btn-primary-bg`). Never hardcode random hex colors in components.
2. **Density & Hierarchy:** Utility tables use crisp `1px` borders, sticky column headers, clear alignment (text left, numbers right, actions right), and consistent `tabular-nums`.
3. **Interactive Completeness:** Every clickable element has hover, focus-visible, active, and disabled states. Empty states explain what to do next with direct action buttons.
4. **No Decorative Slop:** Remove unmotivated gradients, drop shadows inside dense rows, fake badges, or redundant icons inside every card header.
5. **Motion:** Keep CSS transitions `<= 150ms` and honor `@media (prefers-reduced-motion: reduce)`.
6. **Multi-Theme Check:** Verify legibility in both **Paper-White Light Mode** and **Graphite Dark Mode**.
