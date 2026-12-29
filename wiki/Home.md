# SigmaOS-xargs

Build and execute command lines from standard input: quote-aware lexer, NUL/custom delimiters, batching (-n/-L/-s), per-line {} replacement, parallelism, GNU exit codes (findutils xargs port)

## Overview

`SigmaOS-xargs` — Build and execute command lines from standard input: quote-aware lexer, NUL/custom delimiters, batching (-n/-L/-s), per-line {} replacement, parallelism, GNU exit codes (findutils xargs port). It follows the fleet-wide
engineering principles: single responsibility, fail-fast errors, secure
defaults, AAA-tested code, and SigmaOS identity only.

## Component Contract

See `COMPONENT.toml` for the machine-readable contract (`provides`,
`depends_on`, maturity). See `AGENTS.md` for agent/contributor rules.

## See Also

- [SigmaOS](https://github.com/AaryanSinghChauhan09/SigmaOS) — fleet connector and registry
