# Contributing to Vayulyn

Thank you for your interest in **Vayulyn**!

## Project Governance

Vayulyn is maintained by **[DeAlNu](https://github.com/DeAlNu)** as an open-source, MIT-licensed project.
You are welcome to:
- **Use, share, and star** the repository.
- **Open Issues** for bug reports, edge cases (specific servers/CDNs/protocols), and feature ideas.
- **Fork** the repository under the terms of the [MIT License](LICENSE) for your own experiments or derivatives.

> Note: During the active pre-1.0 build phases, direct code commits to `main` are authored exclusively by the project maintainer (`DeAlNu`) to ensure rapid iteration and strict architectural consistency. Bug reports, edge-case URLs, and feature suggestions via GitHub Issues are always welcome!

## Development Standards

- **Primary language:** English (code, comments, commit messages, issues, documentation).
- **Secondary documentation language:** Indonesian (`README.id.md` and UI i18n).
- **Commit style:** [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `chore:`).
- **Safety & quality gates:**
  ```bash
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  ```
