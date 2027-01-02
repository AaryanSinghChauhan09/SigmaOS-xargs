# SigmaOS-xargs — Gaps to Become a Complete Debian Linux Distribution Component

> **Component:** `SigmaOS-xargs` · **Language:** `rust` · **Declared Status:** `Beta`
> **Description:** Build and execute command lines from standard input: quote-aware lexer, NUL/custom delimiters, batching (-n/-L/-s), per-line replacement, parallelism, GNU exit codes

## Current Debian-Track Readiness Snapshot

- **`.deb` Builder (`scripts/build-deb.sh` / `debian/control`):** Present
- **Registered in `SigmaOS-pkgs-deb` (`trixie-sigmaos`):** Yes
- **`debian/` Packaging Metadata:** Present
- **Tests (`tests/` or inline):** Present
- **CI Workflows (`.github/workflows/`):** Present
- **Wiki Staging (`wiki/Home.md`):** Present
- **Rust Memory Safety:** Enforced (`#![forbid(unsafe_code)]`)
- **Contract Provides:** `xargs`, `sigmaos-xargs`, `command-batch-runner`
- **Next Declared Milestone:** ncurses-free prompt multiplexing under -P; streaming lexer for -L

## Gaps to Fill for Full Debian Distribution Parity

- [ ] **Eliminate `unsafe` FFI/raw-pointer usage:** Refactor `unsafe` blocks in `src/` to safe `std`/`rustix`/`nix` abstractions and enforce `#![forbid(unsafe_code)]` at crate roots.
- [ ] **Clean-room `piuparts` & `autopkgtest` (DEP-8):** Verify install -> upgrade -> purge lifecycle in a clean `debian:trixie` chroot (`piuparts`) and add `debian/tests/control` smoke tests.
- [ ] **Reproducible build & multiarch parity:** Verify deterministic output with pinned `SOURCE_DATE_EPOCH` and cross-build parity for both `amd64` and `arm64`.
- [ ] **Changelog missing:** Add `CHANGELOG.md` / `debian/changelog` tracking user-visible changes.

## References

- [SigmaOS Debian Edition & Packaging Guide](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki/Debian-Edition-And-Packaging-Guide)
- [SigmaOS Debian & Derivatives Gap Analysis](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki/Debian-And-Derivatives-Gap-Analysis)
- [SigmaOS-pkgs-deb Overlay](https://github.com/AaryanSinghChauhan09/SigmaOS-pkgs-deb)
- [SigmaOS-ISO Live & Installer](https://github.com/AaryanSinghChauhan09/SigmaOS-ISO)
