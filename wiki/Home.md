# SigmaOS-xargs

Build and execute command lines from standard input: quote-aware lexer, NUL/custom delimiters, batching (-n/-L/-s), per-line replacement, parallelism, GNU exit codes

**Status:** Beta · stability `beta` · rust · GPL-3.0-or-later

## Component Contract

- **Provides:** `xargs`, `sigmaos-xargs`, `command-batch-runner`
- **Depends on:** none declared
- **Test evidence:** `32 tests green; differential vs findutils 4.10.0 xargs byte-identical stdout/stderr/rc across ~30 invocations`
- **Next milestone:** ncurses-free prompt multiplexing under -P; streaming lexer for -L

## Overview

`xargs` builds and executes command lines from standard input — a faithful
port of GNU findutils `xargs(1)` (4.10 semantics).

## Usage

```sh
find . -name '*.log' | sigmaos-xargs gzip
ls | sigmaos-xargs -n1 echo item:
sigmaos-xargs -0 echo            # NUL-separated items
sigmaos-xargs -i cp {} /backup/  # per-line {} replacement
sigmaos-xargs -P4 make -j        # bounded parallelism
```

## Options

| Option | Meaning |
|---|---|
| `-0`, `--null` | NUL-separated items, no quote processing |
| `-a FILE`, `--arg-file` | read items from FILE instead of stdin |
| `-d C`, `--delimiter` | custom item delimiter byte |
| `-E STR`, `-e[STR]` | logical EOF string (line equality) |
| `-i[STR]`, `-I STR` | per-line replacement of `STR` (default `{}`) |
| `-L N`, `-l[N]` | max non-blank input lines per command |
| `-n N` | max arguments per command |
| `-s N` | max command-line characters |
| `-x` | exit if a single item exceeds `-s` |
| `-r`, `--no-run-if-empty` | skip execution on empty input |
| `-p` | prompt before each command |
| `-P N` | run at most N processes concurrently |
| `-t` | print commands to stderr before executing |
| `-o` | child stdin from `/dev/tty` |
| `--process-slot-var=VAR` | set `VAR` to the child slot index |
| `--show-limits` | display ARG_MAX-derived limits |

## Behaviour notes

- Default lexer: blanks separate items; `'…'`/`"…"` quoting and `\`
  escapes are honoured; an unmatched quote is fatal (rc 1) after any
  complete prefix has been executed.
- `-i`/`-I` dequotes each non-blank line into a single replacement item
  (blanks preserved verbatim); `-i` combined with `-n>1` warns and
  disables replacement, exactly like the reference.
- Exit codes: `0` all ok · `1` lexical/usage error · `123` a child
  exited 1–125 · `124` a child exited 255 · `125` xargs itself failed ·
  `126`/`127` command found-but-not-executable / not found.
- `--show-limits` reproduces the reference formulas:
  `upper = ARG_MAX − env_size − 2048`, `usable = upper − env_size`.

## Development

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
```

Differential-tested against GNU findutils 4.10 `xargs`: stdout, stderr
and exit codes match on quoting, `-0`/`-d`, `-E`/`-e`, `-L`/`-l`, `-n`,
`-s`/`-x`, `-i`/`-I`, `-P`, `-a`, `-r`, `-t` and failure paths.

## See Also

- [Repository](https://github.com/AaryanSinghChauhan09/SigmaOS-xargs)
- [README](../README.md) · [AGENTS](../AGENTS.md) · [COMPONENT.toml](../COMPONENT.toml)
- [SigmaOS Fleet Registry](https://github.com/AaryanSinghChauhan09/SigmaOS)
- [SigmaOS Documentation](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki)
