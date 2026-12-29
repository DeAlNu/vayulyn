# Always-On Anti-Slop Filter (Tier 1)

Adapted from `miqdadbadjuber/anti-slop` — always active with minimal token footprint.
Follow `DESIGN.md` for aesthetic direction; this rule filters out generic AI output.

- **UI Anti-Slop:** No unmotivated gradients, glowing shadows, neon cyan/purple palettes, fake marketing cards, or floating pill clutter. Every visual element must serve a concrete download-manager workflow.
- **Data Precision:** Use `tabular-nums` for all numeric telemetry, crisp `1px` structural hairlines, WCAG AA contrast on both Light and Dark themes, visible keyboard focus states, and honor `prefers-reduced-motion: reduce`.
- **Copy Discipline:** Write terse, direct utility labels. Never invent vague fluff ("Supercharged!", "Seamless AI magic!"). Errors must state cause + concrete action.
- **Code Comment Hygiene:** Delete obvious comments that restate the code (`// increment counter`) and excuse comments. Keep comments that explain invariants, concurrency safety, OS quirks, or protocol workarounds.
- **Delivery Gate:** Before finishing any UI/code task, verify (1) builds cleanly with zero warnings, (2) matches `DESIGN.md` tokens, (3) interactive states (hover/focus/disabled/empty/error) exist, and (4) zero dead code or slop comments introduced.
