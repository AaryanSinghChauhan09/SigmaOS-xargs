// SPDX-License-Identifier: GPL-3.0-or-later
//! CLI integration tests for sigmaos-xargs.

use std::io::Write;
use std::process::{Command, Stdio};

fn xargs() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_sigmaos-xargs"));
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    c
}

fn run(input: &str, args: &[&str]) -> (String, String, i32) {
    let mut c = xargs();
    c.args(args);
    let mut child = c.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

#[test]
fn basic_items() {
    let (o, _, rc) = run("a b c\n", &["echo"]);
    assert_eq!(o, "a b c\n");
    assert_eq!(rc, 0);
}

#[test]
fn quoted_items() {
    let (o, e, _) = run("a 'b c'\n", &["-t", "echo"]);
    assert_eq!(o, "a b c\n");
    assert!(e.contains("echo a 'b c'"));
}

#[test]
fn nul_mode() {
    let (o, _, _) = run("a b\0c d\0", &["-0", "echo"]);
    assert_eq!(o, "a b c d\n");
}

#[test]
fn delim_mode() {
    let (o, _, _) = run("a:b:c", &["-d:", "echo"]);
    assert_eq!(o, "a b c\n");
}

#[test]
fn eof_string() {
    let (o, _, _) = run("one\nEND\ntwo\n", &["-eEND", "echo"]);
    assert_eq!(o, "one\n");
}

#[test]
fn replace_mode() {
    let (o, _, _) = run("x\ny\n", &["-i", "echo", "got:{}"]);
    assert_eq!(o, "got:x\ngot:y\n");
}

#[test]
fn max_args_batches() {
    let (_, e, _) = run("a b c d\n", &["-t", "-n2", "echo"]);
    assert!(e.contains("echo a b"));
    assert!(e.contains("echo c d"));
}

#[test]
fn no_run_if_empty() {
    let (o, _, rc) = run("", &["-r", "echo", "HI"]);
    assert_eq!(o, "");
    assert_eq!(rc, 0);
}

#[test]
fn empty_runs_once() {
    let (o, _, _) = run("", &["echo", "HI"]);
    assert_eq!(o, "HI\n");
}

#[test]
fn unmatched_quote_fails() {
    let (_, e, rc) = run("a 'b\n", &["echo"]);
    assert_eq!(rc, 1);
    assert!(e.contains("unmatched single quote"));
}

#[test]
fn missing_command_127() {
    let (_, _, rc) = run("a\n", &["nosuchcmd-xyz"]);
    assert_eq!(rc, 127);
}

#[test]
fn child_failure_123() {
    let (_, _, rc) = run("a\n", &["false"]);
    assert_eq!(rc, 123);
}

#[test]
fn child_255_is_124() {
    let (_, _, rc) = run("a\n", &["sh", "-c", "exit 255"]);
    assert_eq!(rc, 124);
}

#[test]
fn line_mode() {
    let (o, _, _) = run("a b\nc d\n", &["-L1", "echo"]);
    assert_eq!(o, "a b\nc d\n");
}

#[test]
fn help_version() {
    let mut c = Command::new(env!("CARGO_BIN_EXE_sigmaos-xargs"));
    c.arg("--help");
    let o = c.output().unwrap();
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("Usage: xargs"));
}
