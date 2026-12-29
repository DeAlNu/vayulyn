# Vayulyn Core Engineering Guardrails (Tier 1)

- **Memory Safety:** `#![forbid(unsafe_code)]` workspace-wide. Zero `unsafe` blocks.
- **Silent Windows Processes:** Every Windows `Command::new(...)` MUST call `hide_console_window(&mut cmd)` (`CREATE_NO_WINDOW`). WinForms dialogs must pass `-Sta` to PowerShell.
- **Shell Safety:** Workspace shell is Windows PowerShell 5.1 — use `;` and check `$LASTEXITCODE` (never `&&` or `||`).
- **Storage Discipline:** Default user downloads and temp staging to `D:\Downloads` when available on Windows (avoid filling `C:`).
- **Compliance:** Never bypass CAPTCHAs, Cloudflare Turnstile, or access controls. Use user-assisted browser verification + session sync only.
- **Solo Attribution:** Every commit uses `DeAlNu <129713355+DeAlNu@users.noreply.github.com>`. Zero `Co-Authored-By:` or AI trailers.
- **Verification Gate:** Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, desktop clippy, `cargo test --workspace`, `npm run build`, and `npx tauri build --no-bundle` before tagging/pushing.
