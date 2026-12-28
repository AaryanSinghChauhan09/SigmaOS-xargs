// SPDX-License-Identifier: GPL-3.0-or-later
//! xargs — build and execute command lines from standard input.
//!
//! Port of GNU findutils `xargs(1)`. Usage text mirrors the reference.

#![forbid(unsafe_code)]

use sigmaos_xargs::{show_limits, Opts};
use std::io::Read;
use std::process::ExitCode;

const USAGE: &str = "Usage: xargs [OPTION]... COMMAND [ARG]...
Run COMMAND with initial ARGs followed by items read from standard input.

Mandatory arguments to long options are mandatory for short options too.
  -0, --null             items are terminated by a null character, not
                         by whitespace; disables quote processing
  -a, --arg-file=FILE    read items from FILE, not standard input
  -d, --delimiter[=CHAR] items are separated by the specified character
                         (or NUL if CHAR is omitted)
  -E EOF_STR             set logical EOF string
  -e[EOF_STR], --eof[=EOF_STR]
                         set logical EOF string; if EOF_STR is omitted,
                         use a blank line as the EOF string
  -I R                   replace R in the initial arguments with each
                         input line, implying -x and -L 1
  -i[REPLACE_STR]        replace occurrences of REPLACE_STR, default {}
                         in the initial arguments with each input line,
                         implying -x and -L 1
  -L max-lines           use at most max-lines non-blank input lines per
                         command line
  -l[max-lines]          use at most max-lines non-blank input lines per
                         command line
  -n max-args            use at most max-args arguments per command line
  -o, --open-tty         open /dev/tty instead of using stdin for commands
  -P max-procs           run at most max-procs processes at once
  -p, --interactive      ask the user whether to run each command
  -r, --no-run-if-empty  do not run the command on empty input
  -s max-chars           limit the length of the command line to max-chars
  -t, --verbose          print the commands being executed to standard
                         error before executing them
  -x, --exit             exit if the size is exceeded
      --process-slot-var=name
                         set environment variable 'name' to the child slot
      --show-limits      display the command line length limits
  -h, --help             display this help and exit
  -v, --version          output version information and exit
";

struct Cli {
    opts: Opts,
    cmd: Vec<String>,
    show_limits: bool,
    help: bool,
    version: bool,
    err: Option<String>,
}

fn parse_num(s: &str, opt: &str) -> Result<usize, String> {
    let n: usize = s
        .parse()
        .map_err(|_| format!("xargs: invalid number for {opt}: {s}"))?;
    Ok(n)
}

fn take_val<'a>(
    args: &'a [String],
    i: &mut usize,
    attached: Option<&'a str>,
    name: &str,
) -> Result<&'a str, String> {
    if let Some(v) = attached {
        return Ok(v);
    }
    *i += 1;
    args.get(*i)
        .map(|s| s.as_str())
        .ok_or_else(|| format!("xargs: option '{name}' requires an argument"))
}

fn parse(argv: &[String]) -> Cli {
    let mut c = Cli {
        opts: Opts::default(),
        cmd: Vec::new(),
        show_limits: false,
        help: false,
        version: false,
        err: None,
    };
    let mut i = 0;
    let mut end_opts = false;
    while i < argv.len() {
        let a = &argv[i];
        if end_opts || !a.starts_with('-') || a == "-" {
            c.cmd.extend(argv[i..].iter().cloned());
            break;
        }
        if a == "--" {
            end_opts = true;
            i += 1;
            continue;
        }
        if let Some(long) = a.strip_prefix("--") {
            let body = long;
            let (name, val) = match body.find('=') {
                Some(p) => (&body[..p], Some(&body[p + 1..])),
                None => (body, None),
            };
            match name {
                "help" => c.help = true,
                "version" => c.version = true,
                "show-limits" => c.show_limits = true,
                "null" => c.opts.null = true,
                "arg-file" => match take_val(argv, &mut i, val, "--arg-file") {
                    Ok(v) => c.opts.arg_file = Some(v.to_string()),
                    Err(e) => {
                        c.err = Some(e);
                        return c;
                    }
                },
                "delimiter" => {
                    // -d/--delimiter: value required for long form;
                    // empty means NUL.
                    match val {
                        Some(v) => {
                            let bytes = v.as_bytes();
                            c.opts.delim = Some(if bytes.is_empty() { 0 } else { bytes[0] });
                        }
                        None => {
                            c.err = Some("xargs: option '--delimiter' requires an argument".into());
                            return c;
                        }
                    }
                }
                "eof" => {
                    // --eof[=STR]: optional value; absent → next arg or "".
                    if let Some(v) = val {
                        c.opts.eof = Some(if v.is_empty() {
                            String::new()
                        } else {
                            v.to_string()
                        });
                    } else {
                        i += 1;
                        c.opts.eof = Some(argv.get(i).cloned().unwrap_or_default());
                    }
                }
                "no-run-if-empty" => c.opts.no_run_empty = true,
                "interactive" => c.opts.interactive = true,
                "open-tty" => c.opts.open_tty = true,
                "verbose" => c.opts.verbose = true,
                "exit" => c.opts.exit_on_size = true,
                "process-slot-var" => match take_val(argv, &mut i, val, "--process-slot-var") {
                    Ok(v) => c.opts.slot_var = Some(v.to_string()),
                    Err(e) => {
                        c.err = Some(e);
                        return c;
                    }
                },
                _ => {
                    c.err = Some(format!("xargs: unrecognized option '--{name}'"));
                    return c;
                }
            }
        } else {
            // Short-option cluster.
            let body = &a[1..];
            let chars: Vec<char> = body.chars().collect();
            let mut j = 0;
            while j < chars.len() {
                let rest: String = chars[j + 1..].iter().collect();
                match chars[j] {
                    '0' => c.opts.null = true,
                    't' => c.opts.verbose = true,
                    'p' => c.opts.interactive = true,
                    'r' => c.opts.no_run_empty = true,
                    'o' => c.opts.open_tty = true,
                    'x' => c.opts.exit_on_size = true,
                    'h' => c.help = true,
                    'v' => c.version = true,
                    'a' | 'E' | 'I' | 'n' | 'P' | 's' | 'd' => {
                        let attached = if rest.is_empty() {
                            None
                        } else {
                            Some(rest.as_str())
                        };
                        let v = match take_val(
                            argv,
                            &mut i,
                            attached,
                            &format!("-{c}", c = chars[j]),
                        ) {
                            Ok(v) => v,
                            Err(e) => {
                                c.err = Some(e);
                                return c;
                            }
                        };
                        match chars[j] {
                            'a' => c.opts.arg_file = Some(v.to_string()),
                            'E' => c.opts.eof = Some(v.to_string()),
                            'I' => c.opts.replace = Some(v.to_string()),
                            'n' => match parse_num(v, "-n") {
                                Ok(n) => c.opts.max_args = Some(n),
                                Err(e) => {
                                    c.err = Some(e);
                                    return c;
                                }
                            },
                            'P' => match parse_num(v, "-P") {
                                Ok(n) => c.opts.max_procs = n.max(1),
                                Err(e) => {
                                    c.err = Some(e);
                                    return c;
                                }
                            },
                            's' => match parse_num(v, "-s") {
                                Ok(n) => c.opts.max_chars = n,
                                Err(e) => {
                                    c.err = Some(e);
                                    return c;
                                }
                            },
                            'd' => {
                                let b = v.as_bytes();
                                c.opts.delim = Some(if b.is_empty() { 0 } else { b[0] });
                            }
                            _ => unreachable!(),
                        }
                        j = chars.len();
                    }
                    'i' | 'e' | 'l' | 'L' => {
                        // Optional-arg cluster tail: rest of cluster is
                        // the attached value; absent → default semantics.
                        let attached = if rest.is_empty() {
                            None
                        } else {
                            Some(rest.as_str())
                        };
                        match chars[j] {
                            'i' => {
                                c.opts.replace = Some(attached.unwrap_or("{}").to_string());
                            }
                            'e' => {
                                c.opts.eof = Some(attached.unwrap_or("").to_string());
                            }
                            'l' | 'L' => {
                                let v = attached.map(str::to_string).unwrap_or_else(|| {
                                    // -l with no attached value consumes
                                    // the next arg only for -L? GNU -l
                                    // takes optional attached arg; -L
                                    // requires one.
                                    String::new()
                                });
                                if chars[j] == 'L' && v.is_empty() {
                                    // -L needs a value: take next arg.
                                    i += 1;
                                    match argv.get(i) {
                                        Some(s) => match parse_num(s, "-L") {
                                            Ok(n) => c.opts.max_lines = Some(n),
                                            Err(e) => {
                                                c.err = Some(e);
                                                return c;
                                            }
                                        },
                                        None => {
                                            c.err = Some(
                                                "xargs: option '-L' requires an argument".into(),
                                            );
                                            return c;
                                        }
                                    }
                                } else if !v.is_empty() {
                                    match parse_num(&v, "-l") {
                                        Ok(n) => c.opts.max_lines = Some(n),
                                        Err(e) => {
                                            c.err = Some(e);
                                            return c;
                                        }
                                    }
                                } else {
                                    // -l alone → max_lines = 1.
                                    c.opts.max_lines = Some(1);
                                }
                            }
                            _ => unreachable!(),
                        }
                        j = chars.len();
                    }
                    _ => {
                        c.err = Some(format!("xargs: invalid option -- '{}'", chars[j]));
                        return c;
                    }
                }
                j += 1;
            }
        }
        i += 1;
    }
    if c.cmd.is_empty() && !c.help && !c.version && !c.show_limits {
        c.err = Some("xargs: missing operand".to_string());
    }
    c
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let c = parse(&argv);

    if let Some(e) = &c.err {
        eprintln!("{e}");
        eprintln!("Try 'xargs --help' for more information.");
        return ExitCode::from(125);
    }
    if c.help {
        print!("{USAGE}");
        return ExitCode::from(0);
    }
    if c.version {
        println!("sigmaos-xargs 0.1.0");
        return ExitCode::from(0);
    }
    if c.show_limits {
        let l = show_limits();
        println!("Your environment variables take up {} bytes", l.env_size);
        println!(
            "POSIX upper limit on argument length (this system): {}",
            l.posix_upper
        );
        println!(
            "POSIX smallest allowable upper limit on argument length (all systems): {}",
            l.posix_lower
        );
        println!(
            "Maximum length of command we could actually use: {}",
            l.usable
        );
        println!("Size of command buffer we are actually using: {}", l.buffer);
        println!(
            "Maximum parallelism (--max-procs must be no greater): {}",
            l.max_parallelism
        );
        return ExitCode::from(0);
    }

    // Read input: -a file or stdin. fopen(3) succeeds on directories;
    // a read error is treated as end-of-input (GNU behaviour).
    let input: Vec<u8> = if let Some(f) = &c.opts.arg_file {
        match std::fs::File::open(f) {
            Ok(mut file) => {
                let mut b = Vec::new();
                let _ = std::io::Read::read_to_end(&mut file, &mut b);
                b
            }
            Err(e) => {
                // GNU prints bare strerror — strip Rust's "(os error N)".
                let msg = e.to_string();
                let msg = msg.find(" (os error ").map(|p| &msg[..p]).unwrap_or(&msg);
                eprintln!("xargs: Cannot open input file ‘{f}’: {msg}");
                return ExitCode::from(1);
            }
        }
    } else {
        let mut b = Vec::new();
        if std::io::stdin().read_to_end(&mut b).is_err() {
            eprintln!("xargs: failed to read standard input");
            return ExitCode::from(125);
        }
        b
    };

    let code = sigmaos_xargs::run(&c.opts, "xargs", &c.cmd, &input);
    ExitCode::from(code as u8)
}
