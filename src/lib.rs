// SPDX-License-Identifier: GPL-3.0-or-later
//! xargs — build and execute command lines from standard input.
//!
//! Faithful port of GNU findutils `xargs(1)` semantics:
//!
//! - default lexer: blank-separated items with `'…'`/`"…"` quoting and
//!   `\` escapes; unmatched quote is a fatal error (partial tokens
//!   still execute first, matching the reference)
//! - `-0` NUL-separated raw items, `-d C` custom delimiter raw items
//! - `-E`/`-e` logical EOF string on a line boundary
//! - `-L`/`-l` line-count batching, `-n` arg-count batching,
//!   `-s` command-line-length limit, `-x` exit on size exceed
//! - `-i`/`-I` per-line `{}` replacement (`-n>1` warns and disables
//!   replace, exactly like the reference)
//! - `-P` parallel execution, `-p` interactive prompt, `-t` verbose,
//!   `-r` no-run-if-empty, `-o` child stdin from /dev/tty,
//!   `--process-slot-var` child env slot
//! - GNU exit-status mapping: 0/1/123/124/125/126/127

#![warn(missing_docs)]

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;

/// All xargs options — mirrors the reference flag set.
#[derive(Debug, Clone)]
pub struct Opts {
    /// `-0`: NUL-separated items, no quote processing.
    pub null: bool,
    /// `-d CHAR`: delimiter byte item separator, no quote processing.
    pub delim: Option<u8>,
    /// `-a FILE`: read items from file instead of stdin.
    pub arg_file: Option<String>,
    /// `-E/-e END`: logical EOF string (line equality).
    pub eof: Option<String>,
    /// `-i`/`-I R`: per-line replacement token (default "{}").
    pub replace: Option<String>,
    /// `-L/-l N`: max non-blank input lines per command.
    pub max_lines: Option<usize>,
    /// `-n N`: max args per command.
    pub max_args: Option<usize>,
    /// `-s N`: max command-line chars.
    pub max_chars: usize,
    /// `-x`: exit if the size limit is exceeded.
    pub exit_on_size: bool,
    /// `-r`: do not run command when input is empty.
    pub no_run_empty: bool,
    /// `-p`: prompt before running each command.
    pub interactive: bool,
    /// `-P N`: max concurrent processes.
    pub max_procs: usize,
    /// `-o`: reopen stdin as /dev/tty in the child.
    pub open_tty: bool,
    /// `--process-slot-var=VAR`: env var set to the child slot.
    pub slot_var: Option<String>,
    /// `-t`: print commands before executing.
    pub verbose: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            null: false,
            delim: None,
            arg_file: None,
            eof: None,
            replace: None,
            max_lines: None,
            max_args: None,
            max_chars: default_max_chars(),
            exit_on_size: false,
            no_run_empty: false,
            interactive: false,
            max_procs: 1,
            open_tty: false,
            slot_var: None,
            verbose: false,
        }
    }
}

/// `--show-limits` data.
pub struct Limits {
    /// Environment size in bytes.
    pub env_size: usize,
    /// POSIX upper limit on argument length.
    pub posix_upper: u64,
    /// Smallest POSIX-guaranteed limit.
    pub posix_lower: u64,
    /// Largest usable command length.
    pub usable: u64,
    /// Actual buffer size used.
    pub buffer: usize,
    /// Maximum parallelism.
    pub max_parallelism: u64,
}

/// Query the system limits for `--show-limits`.
/// GNU formulas (findutils 4.10):
/// `upper = ARG_MAX - env_size - 2048`, `usable = upper - env_size`.
pub fn show_limits() -> Limits {
    let arg_max = unsafe { libc::sysconf(libc::_SC_ARG_MAX) };
    let arg_max = if arg_max > 0 { arg_max as u64 } else { 131_072 };
    let env_size = std::env::vars_os()
        .map(|(k, v)| k.as_encoded_bytes().len() + 1 + v.as_encoded_bytes().len() + 1)
        .sum::<usize>() as u64;
    let upper = arg_max.saturating_sub(env_size + 2048);
    let usable = upper.saturating_sub(env_size);
    Limits {
        env_size: env_size as usize,
        posix_upper: upper,
        posix_lower: 4096,
        usable,
        buffer: 131_072usize.min(usable as usize),
        max_parallelism: i32::MAX as u64,
    }
}

fn default_max_chars() -> usize {
    show_limits().buffer
}

/// Lexical error while tokenizing input.
#[derive(Debug)]
pub enum LexError {
    /// Unmatched single quote.
    UnmatchedSingle,
    /// Unmatched double quote.
    UnmatchedDouble,
}

impl LexError {
    fn message(&self) -> &'static str {
        match self {
            LexError::UnmatchedSingle => {
                "unmatched single quote; by default quotes are special to xargs unless you use the -0 option"
            }
            LexError::UnmatchedDouble => {
                "unmatched double quote; by default quotes are special to xargs unless you use the -0 option"
            }
        }
    }
}

/// Default-mode lexer: blanks separate items; `'…'`/`"…"` quote,
/// `\` escapes the next byte. Returns tokens plus a possible
/// trailing lexical error (tokens before the error are kept, like
/// the reference which still executes the complete prefix).
pub fn lex_default(input: &[u8]) -> (Vec<String>, Option<LexError>) {
    let mut out = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut in_token = false;
    let mut i = 0;
    let mut err = None;
    while i < input.len() {
        let c = input[i];
        match c {
            b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c => {
                if in_token {
                    out.push(String::from_utf8_lossy(&cur).into_owned());
                    cur.clear();
                    in_token = false;
                }
                i += 1;
            }
            b'\'' => {
                in_token = true;
                i += 1;
                let mut closed = false;
                while i < input.len() {
                    if input[i] == b'\'' {
                        closed = true;
                        i += 1;
                        break;
                    }
                    cur.push(input[i]);
                    i += 1;
                }
                if !closed {
                    err = Some(LexError::UnmatchedSingle);
                    break;
                }
            }
            b'"' => {
                in_token = true;
                i += 1;
                let mut closed = false;
                while i < input.len() {
                    match input[i] {
                        b'"' => {
                            closed = true;
                            i += 1;
                            break;
                        }
                        b'\\' if i + 1 < input.len() => {
                            // Inside double quotes backslash escapes
                            // the next byte literally.
                            cur.push(input[i + 1]);
                            i += 2;
                        }
                        _ => {
                            cur.push(input[i]);
                            i += 1;
                        }
                    }
                }
                if !closed {
                    err = Some(LexError::UnmatchedDouble);
                    break;
                }
            }
            b'\\' if i + 1 < input.len() => {
                in_token = true;
                cur.push(input[i + 1]);
                i += 2;
            }
            _ => {
                in_token = true;
                cur.push(c);
                i += 1;
            }
        }
    }
    if in_token && err.is_none() {
        out.push(String::from_utf8_lossy(&cur).into_owned());
    }
    (out, err)
}

/// Raw-mode lexer: split on `sep` byte(s); no quote processing.
/// NUL mode splits on 0; `-d` mode on the given byte. Empty items
/// are kept out (trailing separator produces none).
pub fn lex_raw(input: &[u8], sep: u8) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    for &b in input {
        if b == sep {
            if !cur.is_empty() {
                out.push(String::from_utf8_lossy(&cur).into_owned());
                cur.clear();
            }
        } else {
            cur.push(b);
        }
    }
    if !cur.is_empty() {
        out.push(String::from_utf8_lossy(&cur).into_owned());
    }
    out
}

/// Dequote one input line for `-i`/`-I` mode: quote characters are
/// removed and backslash escapes resolved, but unquoted blanks are
/// preserved verbatim (the whole line becomes a single item).
/// Returns Err on unmatched quotes, matching the default lexer.
pub fn dequote_line(line: &[u8]) -> Result<String, LexError> {
    let mut out: Vec<u8> = Vec::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            b'\'' => {
                i += 1;
                let mut closed = false;
                while i < line.len() {
                    if line[i] == b'\'' {
                        closed = true;
                        i += 1;
                        break;
                    }
                    out.push(line[i]);
                    i += 1;
                }
                if !closed {
                    return Err(LexError::UnmatchedSingle);
                }
            }
            b'"' => {
                i += 1;
                let mut closed = false;
                while i < line.len() {
                    match line[i] {
                        b'"' => {
                            closed = true;
                            i += 1;
                            break;
                        }
                        b'\\' if i + 1 < line.len() => {
                            out.push(line[i + 1]);
                            i += 2;
                        }
                        _ => {
                            out.push(line[i]);
                            i += 1;
                        }
                    }
                }
                if !closed {
                    return Err(LexError::UnmatchedDouble);
                }
            }
            b'\\' if i + 1 < line.len() => {
                out.push(line[i + 1]);
                i += 2;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Split input into physical lines (no terminators).
pub fn lines(input: &[u8]) -> Vec<&[u8]> {
    let mut v: Vec<&[u8]> = input.split(|&b| b == b'\n').collect();
    if input.ends_with(b"\n") {
        v.pop();
    }
    if input.is_empty() {
        return Vec::new();
    }
    // A lone trailing "\r" stays part of the line (reference keeps it).
    v
}

/// Whether a line is blank (empty or whitespace-only).
pub fn is_blank(line: &[u8]) -> bool {
    line.iter().all(|b| b" \t\r".contains(b))
}

/// Truncate `input` at the first line exactly equal to `eof`
/// (the EOF line itself and everything after is dropped).
pub fn apply_eof<'a>(input: &'a [u8], eof: &str) -> &'a [u8] {
    let needle = eof.as_bytes();
    let mut off = 0usize;
    for line in lines(input) {
        if line == needle {
            return &input[..off];
        }
        off += line.len() + 1; // + '\n'
    }
    input
}

/// One schedulable command: argv plus display string.
#[derive(Debug, Clone)]
pub struct Job {
    /// Full argv: [command, initial-args…, items…].
    pub argv: Vec<String>,
}

/// shell-quote an argument for `-t`/`-p` display (quotearg shell
/// style, close enough: safe chars pass through, else single-quote).
pub fn shell_quote(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@%_+=:,./-".contains(&b))
    {
        return arg.to_string();
    }
    let mut s = String::with_capacity(arg.len() + 2);
    s.push('\'');
    for ch in arg.chars() {
        if ch == '\'' {
            s.push_str("'\\''");
        } else {
            s.push(ch);
        }
    }
    s.push('\'');
    s
}

/// Display form of a job: space-joined shell-quoted args.
pub fn display_job(job: &Job) -> String {
    job.argv
        .iter()
        .map(|a| shell_quote(a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Estimated command-line length for `-s`: sum of argv byte lengths
/// plus one separator each (GNU counts the whole command line).
pub fn job_chars(job: &Job) -> usize {
    job.argv.iter().map(|a| a.len() + 1).sum()
}

/// Build the job list from tokenized input according to opts.
/// `cmd` is [command, initial-args…]. Returns (jobs, lex_error).
pub fn build_jobs(opts: &Opts, cmd: &[String], input: &[u8]) -> (Vec<Job>, Option<LexError>) {
    // -i/-I + -n>1: warn and disable replace (reference behaviour).
    let mut opts = opts.clone();
    if opts.replace.is_some() && opts.max_args.is_some_and(|n| n > 1) {
        eprintln!(
            "xargs: warning: options --replace and --max-args/-n are mutually exclusive, ignoring previous --replace value"
        );
        opts.replace = None;
    }

    // Logical EOF truncation (not for -0/-d).
    let input = if opts.eof.is_some() && !opts.null && opts.delim.is_none() {
        apply_eof(input, opts.eof.as_deref().unwrap())
    } else {
        input
    };

    // Raw item modes.
    if opts.null || opts.delim.is_some() {
        let sep = if opts.null { 0 } else { opts.delim.unwrap() };
        let items = lex_raw(input, sep);
        return (batch_items(&opts, cmd, items), None);
    }

    // Replace mode: one job per non-blank line, item = dequoted line.
    if let Some(token) = &opts.replace {
        let mut jobs = Vec::new();
        let mut lex_err = None;
        for line in lines(input) {
            if is_blank(line) {
                continue;
            }
            match dequote_line(line) {
                Ok(item) => {
                    let mut argv = cmd.to_vec();
                    for a in argv.iter_mut().skip(1) {
                        *a = a.replace(token, &item);
                    }
                    jobs.push(Job { argv });
                }
                Err(e) => {
                    lex_err = Some(e);
                    break;
                }
            }
        }
        return (jobs, lex_err);
    }

    // Line-count mode (-L/-l): group tokens per non-blank line.
    if let Some(max_lines) = opts.max_lines {
        let mut jobs = Vec::new();
        let mut cur_args: Vec<String> = Vec::new();
        let mut cur_lines = 0usize;
        let mut lex_err = None;
        'outer: for line in lines(input) {
            if is_blank(line) {
                continue;
            }
            let (toks, e) = lex_default(line);
            if e.is_some() && lex_err.is_none() {
                lex_err = e;
            }
            // Would this line overflow the batch?
            let would_chars = job_chars(&Job {
                argv: std::iter::once(cmd[0].clone())
                    .chain(cmd[1..].iter().cloned())
                    .chain(cur_args.iter().cloned())
                    .chain(toks.iter().cloned())
                    .collect(),
            });
            let would_args = cur_args.len() + toks.len();
            let args_ok = match opts.max_args {
                Some(m) => would_args <= m,
                None => true,
            };
            let chars_ok = would_chars <= opts.max_chars;
            if cur_lines > 0 && (!args_ok || !chars_ok || cur_lines + 1 > max_lines) {
                jobs.push(make_job(cmd, &cur_args));
                cur_args.clear();
                cur_lines = 0;
            }
            cur_args.extend(toks);
            cur_lines += 1;
            if lex_err.is_some() {
                break 'outer;
            }
        }
        if !cur_args.is_empty() {
            jobs.push(make_job(cmd, &cur_args));
        }
        return (jobs, lex_err);
    }

    // Default token mode.
    let (tokens, err) = lex_default(input);
    (batch_items(&opts, cmd, tokens), err)
}

fn make_job(cmd: &[String], items: &[String]) -> Job {
    let mut argv = cmd.to_vec();
    argv.extend(items.iter().cloned());
    Job { argv }
}

/// Batch item-vectors into jobs respecting -n/-s (and -x early exit
/// is handled by the caller through `size_exceeded`).
fn batch_items(opts: &Opts, cmd: &[String], items: Vec<String>) -> Vec<Job> {
    let mut jobs = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    let base_len = cmd.iter().map(|a| a.len() + 1).sum::<usize>();
    let cur_len = |cur: &[String]| cur.iter().map(|a| a.len() + 1).sum::<usize>();

    for arg in items {
        let add = arg.len() + 1;
        let over_args = opts.max_args.is_some_and(|m| cur.len() + 1 > m);
        let over_chars = base_len + cur_len(&cur) + add > opts.max_chars;
        if !cur.is_empty() && (over_args || over_chars) {
            jobs.push(make_job(cmd, &cur));
            cur.clear();
        }
        cur.push(arg);
    }
    if !cur.is_empty() {
        jobs.push(make_job(cmd, &cur));
    }
    jobs
}

/// Execute one job; returns the mapped xargs status contribution.
pub fn run_job(job: &Job, open_tty: bool, slot_var: Option<(&str, usize)>) -> i32 {
    let mut c = Command::new(&job.argv[0]);
    c.args(&job.argv[1..]);
    if open_tty {
        if let Ok(tty) = std::fs::File::open("/dev/tty") {
            c.stdin(Stdio::from(tty));
        } else {
            c.stdin(Stdio::null());
        }
    } else {
        c.stdin(Stdio::inherit());
    }
    c.stdout(Stdio::inherit());
    c.stderr(Stdio::inherit());
    if let Some((var, slot)) = slot_var {
        c.env(var, slot.to_string());
    }
    match c.status() {
        Ok(st) => match st.code() {
            Some(0) => 0,
            Some(1..=125) => 123,
            Some(126) => 126,
            Some(127) => 127,
            Some(255) => 124,
            Some(_) => 1,
            None => 1, // killed by signal
        },
        Err(e) => match e.kind() {
            std::io::ErrorKind::NotFound => 127,
            std::io::ErrorKind::PermissionDenied => 126,
            _ => 125,
        },
    }
}

/// Map collected per-job statuses to the xargs exit code.
/// `statuses` holds per-job results (0/123/124/125/126/127/1).
pub fn exit_code(statuses: &[i32]) -> i32 {
    let mut worst = 0;
    for &s in statuses {
        worst = worst.max(s);
    }
    // GNU precedence isn't pure max; apply documented order:
    // 124 > 123 > 125 > 126 > 127 > 1 > 0 — but 123 already covers
    // 1..=125 child exits while 125/126/127 are spawn failures which
    // we keep distinct. Use rank ordering.
    let rank = |s: i32| match s {
        124 => 6,
        123 => 5,
        125 => 4,
        126 => 3,
        127 => 2,
        1 => 1,
        _ => 0,
    };
    statuses
        .iter()
        .copied()
        .max_by_key(|&s| rank(s))
        .unwrap_or(0)
}

/// Read the -p prompt response; `y`/`Y` prefix proceeds.
pub fn prompt_yes(display: &str) -> bool {
    eprint!("{display} ? ");
    let _ = std::io::stderr().flush();
    // GNU reads the response from /dev/tty when possible, else stdin.
    let mut line = String::new();
    let read = if let Ok(mut tty) = std::fs::File::open("/dev/tty") {
        use std::io::Read;
        let mut buf = [0u8; 256];
        match tty.read(&mut buf) {
            Ok(n) => {
                line.push_str(&String::from_utf8_lossy(&buf[..n]));
                true
            }
            Err(_) => false,
        }
    } else {
        false
    };
    if !read {
        use std::io::BufRead;
        let stdin = std::io::stdin();
        let mut lock = stdin.lock();
        if lock.read_line(&mut line).is_err() {
            return false;
        }
    }
    line.trim_start().starts_with('y') || line.trim_start().starts_with('Y')
}

/// Full engine: tokenize `input`, build jobs, execute per opts,
/// return the xargs exit code. `prog` is used in diagnostics.
pub fn run(opts: &Opts, prog: &str, cmd: &[String], input: &[u8]) -> i32 {
    let (jobs, lex_err) = build_jobs(opts, cmd, input);

    if let Some(e) = &lex_err {
        eprintln!("{prog}: {}", e.message());
    }

    // Lex error with nothing schedulable: exit 1 without running.
    if jobs.is_empty() && lex_err.is_some() {
        return 1;
    }

    // Empty input: run once unless -r.
    let jobs = if jobs.is_empty() && !opts.no_run_empty {
        vec![Job { argv: cmd.to_vec() }]
    } else {
        jobs
    };

    if jobs.is_empty() {
        return 0;
    }

    // -x early exit: a single arg exceeding -s aborts.
    if opts.exit_on_size {
        for j in &jobs {
            if job_chars(j) > opts.max_chars {
                return 1;
            }
        }
    }

    let statuses: Vec<i32> = if opts.max_procs > 1 && jobs.len() > 1 {
        run_parallel(opts, &jobs)
    } else {
        let mut v = Vec::with_capacity(jobs.len());
        for job in &jobs {
            if opts.verbose {
                eprintln!("{}", display_job(job));
            }
            if opts.interactive && !prompt_yes(&display_job(job)) {
                continue;
            }
            v.push(run_job(
                job,
                opts.open_tty,
                opts.slot_var.as_deref().map(|s| (s, 0)),
            ));
        }
        v
    };

    let code = exit_code(&statuses);
    if lex_err.is_some() {
        return code.max(1);
    }
    code
}

fn run_parallel(opts: &Opts, jobs: &[Job]) -> Vec<i32> {
    let jobs = Arc::new(jobs.to_vec());
    let (tx, rx) = mpsc::channel::<(usize, i32)>();
    let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let nworkers = opts.max_procs.min(jobs.len());
    let mut handles = Vec::new();
    for slot in 0..nworkers {
        let jobs = Arc::clone(&jobs);
        let next = Arc::clone(&next);
        let tx = tx.clone();
        let slot_var = opts.slot_var.clone();
        let open_tty = opts.open_tty;
        let verbose = opts.verbose;
        handles.push(std::thread::spawn(move || loop {
            let i = next.fetch_add(1, Ordering::SeqCst);
            if i >= jobs.len() {
                break;
            }
            let job = &jobs[i];
            if verbose {
                eprintln!("{}", display_job(job));
            }
            // -p is not supported in parallel mode (documented).
            let st = run_job(job, open_tty, slot_var.as_deref().map(|s| (s, slot)));
            let _ = tx.send((i, st));
        }));
    }
    drop(tx);
    let mut results: Vec<Option<i32>> = vec![None; jobs.len()];
    for (i, st) in rx {
        results[i] = Some(st);
    }
    for h in handles {
        let _ = h.join();
    }
    // Give stragglers a moment, then default missing to 125.
    results.into_iter().map(|s| s.unwrap_or(125)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd() -> Vec<String> {
        vec!["echo".to_string(), "pre".to_string()]
    }

    #[test]
    fn lex_basic() {
        let (t, e) = lex_default(b"a b  c\n");
        assert_eq!(t, vec!["a", "b", "c"]);
        assert!(e.is_none());
    }

    #[test]
    fn lex_quotes() {
        let (t, e) = lex_default(b"a 'b c' \"d e\" f\\ g");
        assert_eq!(t, vec!["a", "b c", "d e", "f g"]);
        assert!(e.is_none());
    }

    #[test]
    fn lex_unmatched() {
        let (t, e) = lex_default(b"a 'b");
        assert_eq!(t, vec!["a"]);
        assert!(matches!(e, Some(LexError::UnmatchedSingle)));
    }

    #[test]
    fn lex_dquote_escape() {
        let (t, _) = lex_default(b"\"a\\\"b\" c");
        assert_eq!(t, vec!["a\"b", "c"]);
    }

    #[test]
    fn raw_nul() {
        assert_eq!(lex_raw(b"a b\0c\0", 0), vec!["a b", "c"]);
        assert_eq!(lex_raw(b"a:b:", b':'), vec!["a", "b"]);
    }

    #[test]
    fn dequote_preserves_blanks() {
        assert_eq!(dequote_line(b"a  b\tc").unwrap(), "a  b\tc");
        assert_eq!(dequote_line(b"\"a b\" c").unwrap(), "a b c");
        assert_eq!(dequote_line(b"a\\b").unwrap(), "ab");
        assert!(matches!(
            dequote_line(b"a'b"),
            Err(LexError::UnmatchedSingle)
        ));
    }

    #[test]
    fn eof_truncates() {
        assert_eq!(apply_eof(b"a\nEND\nb\n", "END"), b"a\n");
        assert_eq!(apply_eof(b"a\nb\n", "END"), b"a\nb\n");
    }

    #[test]
    fn batch_n_args() {
        let o = Opts {
            max_args: Some(2),
            ..Opts::default()
        };
        let (jobs, _) = build_jobs(&o, &cmd(), b"a b c d\n");
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].argv, vec!["echo", "pre", "a", "b"]);
        assert_eq!(jobs[1].argv, vec!["echo", "pre", "c", "d"]);
    }

    #[test]
    fn batch_chars() {
        let o = Opts {
            max_chars: 12,
            ..Opts::default()
        }; // batching probe
        let (jobs, _) = build_jobs(&o, &cmd(), b"a b c\n");
        assert!(jobs.len() >= 2);
    }

    #[test]
    fn batch_lines() {
        let o = Opts {
            max_lines: Some(2),
            ..Opts::default()
        };
        let (jobs, _) = build_jobs(&o, &cmd(), b"a\nb\nc\n");
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].argv.len(), 2 + 2); // cmd(2) + 2 items
    }

    #[test]
    fn replace_mode() {
        let o = Opts {
            replace: Some("{}".into()),
            ..Opts::default()
        };
        let c = vec!["echo".to_string(), "got:{}".to_string()];
        let (jobs, e) = build_jobs(&o, &c, b"x\n\ny z\n");
        assert!(e.is_none());
        assert_eq!(jobs.len(), 2); // blank line skipped
        assert_eq!(jobs[0].argv[1], "got:x");
        assert_eq!(jobs[1].argv[1], "got:y z");
    }

    #[test]
    fn replace_n_gt1_disables() {
        let o = Opts {
            replace: Some("{}".into()),
            max_args: Some(2),
            ..Opts::default()
        };
        let (jobs, _) = build_jobs(&o, &cmd(), b"a\nb\n");
        // -n wins: {} stays literal, args batched.
        assert_eq!(jobs[0].argv[1], "pre");
        assert!(jobs[0].argv.contains(&"a".to_string()));
    }

    #[test]
    fn empty_runs_once_unless_r() {
        let o = Opts::default();
        let (jobs, _) = build_jobs(&o, &cmd(), b"");
        assert!(jobs.is_empty()); // run() adds the once-job
        let o2 = Opts {
            no_run_empty: true,
            ..Opts::default()
        };
        let (j2, _) = build_jobs(&o2, &cmd(), b"   \n");
        assert!(j2.is_empty());
    }

    #[test]
    fn shell_quote_safe() {
        assert_eq!(shell_quote("abc-1_2"), "abc-1_2");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn exit_code_precedence() {
        assert_eq!(exit_code(&[0, 0]), 0);
        assert_eq!(exit_code(&[123, 127]), 123);
        assert_eq!(exit_code(&[127, 124]), 124);
        assert_eq!(exit_code(&[126, 125]), 125);
        assert_eq!(exit_code(&[]), 0);
    }

    #[test]
    fn lines_split() {
        assert_eq!(lines(b"a\nb\n"), vec![&b"a"[..], &b"b"[..]]);
        assert_eq!(lines(b""), Vec::<&[u8]>::new());
        assert!(is_blank(b"  \t "));
        assert!(!is_blank(b" x"));
    }

    #[test]
    fn job_chars_counts() {
        let j = Job {
            argv: vec!["echo".into(), "ab".into()],
        };
        assert_eq!(job_chars(&j), 8); // (4+1)+(2+1)
    }
}
