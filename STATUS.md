# STATUS — SigmaOS-SigmaOS-xargs

## Maturity

Beta — implemented, tested, oracle-verified.

## What works

- Full GNU findutils 4.10 option surface: `-0 -a -d -E -e -I -i -L -l
  -n -o -P -p -r -s -t -x --process-slot-var --show-limits -h -v`.
- Default quote/escape lexer, NUL and custom-delimiter raw modes,
  logical-EOF truncation, per-line `{}` replacement with dequoting,
  `-L`/`-l` line batching, `-n`/`-s` batching, `-x` size abort,
  `-P` thread-pool parallelism with per-slot env var, `-p` tty/stdin
  prompt, `-t` shell-quoted verbose, `-o` `/dev/tty` stdin, `-r`.
- GNU exit-status mapping (0/1/123/124/125/126/127) and `--show-limits`
  formulas verified against the live oracle.

## Verification

- 17 lib + 15 CLI tests green; `cargo clippy --all-targets --
  -D warnings` and `cargo fmt --check` clean.
- Differential harness vs `/usr/bin/xargs` (findutils 4.10.0): stdout,
  stderr and exit codes identical across ~30 invocations covering every
  option and the failure paths.

## Known limits

- `-p` prompts are not multiplexed in `-P` parallel mode (prompt is
  skipped; documented in code).
- `-L` lexing is per-line; a quote opened on one line and closed on the
  next is not supported (reference tokenizes the whole stream — rare
  edge case).
- `-t`/`-p` display quoting approximates quotearg shell style.
- `-s` default derives from `sysconf(_SC_ARG_MAX)` minus env at runtime.
