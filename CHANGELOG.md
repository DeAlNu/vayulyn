# Changelog

All notable changes to **Vayulyn** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Initial Rust workspace (`vayulyn-core`, `vayulyn-cli`) with `#![forbid(unsafe_code)]`.
- Dynamic In-Half File Segmentation planner (`SegmentPlanner`) with unit tests.
- Security-first filename sanitizer (`sanitize_filename`) guarding against path traversal and OS-reserved names.
- Bilingual project documentation (`README.md` English default + `README.id.md` Indonesian) and CI workflow (`windows-latest`, `ubuntu-latest`).
