# Security Policy

## Security-First Philosophy

Vayulyn is designed with memory safety and defense-in-depth at its core:
- `#![forbid(unsafe_code)]` in `vayulyn-core`.
- Strict filename sanitization against path traversal (`../`), null bytes, control characters, and OS-reserved filenames (`CON`, `NUL`, `COM1`, etc.).
- Zero kernel drivers (no WFP/TDI/LSP injection into the OS network stack).

## Reporting a Vulnerability

If you discover a security vulnerability in Vayulyn, **please do not open a public GitHub Issue**.

Instead, report it privately via **GitHub Security Advisories** on this repository (`Security` -> `Report a vulnerability`) with:
1. A clear description of the vulnerability and affected component.
2. Minimal steps to reproduce or a proof-of-concept.
3. Suggested impact and remediation (if known).

You will receive an acknowledgment as soon as possible.
