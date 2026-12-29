---
name: antislop-code
description: >-
  Code comment hygiene skill adapted from miqdadbadjuber/anti-slop and CollectiveBrain
  Development & Code category. Activate when reviewing or cleaning comments across Rust/TS files.
---

# Anti-Slop Code Comment Hygiene

## Rules
1. **Scope Guardrail:** Never alter executable logic, identifiers, imports, control flow, or formatting when performing a comment cleanup pass.
2. **Remove:**
   - Comments restating the exact next line (`// Set status to paused`).
   - Narrative filler or overly polite commentary.
   - Inline changelog notes ("added in v0.5").
3. **Preserve:**
   - Why a workaround exists (e.g., HTTP/2 Head-of-Line blocking, NTFS `set_len` blocking pool, antivirus sharing violation `OS error 32`).
   - Public Rust doc comments (`///`) and safety/protocol invariants.
