use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::Value;
use tempfile::tempdir;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_giallo-cli")
}

fn theme_path() -> String {
    format!("{}/tests/fixtures/zwit-theme.json", env!("CARGO_MANIFEST_DIR"))
}

fn run_with_stdin(args: &[&str], input: &str) -> std::process::Output {
    let mut child = Command::new(bin())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn giallo-cli");
    if let Err(err) = child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(input.as_bytes())
        && err.kind() != std::io::ErrorKind::BrokenPipe
    {
        panic!("write stdin: {err}");
    }
    child.wait_with_output().expect("wait for giallo-cli")
}

fn run_tokens(input: &str, extra: &[&str]) -> Value {
    let theme = theme_path();
    let mut args = vec!["tokens", "--theme-file", theme.as_str()];
    args.extend_from_slice(extra);
    let out = run_with_stdin(&args, input);
    assert!(
        out.status.success(),
        "giallo-cli failed: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON")
}

fn reconstructed_lines(json: &Value) -> Vec<String> {
    json["lines"]
        .as_array()
        .expect("lines array")
        .iter()
        .map(|line| {
            line.as_array()
                .expect("line array")
                .iter()
                .map(|token| token["text"].as_str().expect("token text"))
                .collect::<Vec<_>>()
                .join("")
        })
        .collect()
}

#[test]
fn tokens_are_lossless_and_whitespace_is_separate() {
    let source = concat!(
        "(defun demo (x)\n",
        "  \"line one\n",
        "line two with @font-face mention\" ; comment (paren)\n",
        "  (let ((y #\\() (z #:sym) (k :kw) (q \"a b\")) ; λ\n",
        "    (+ x y 42)))\n",
    );
    let json = run_tokens(source, &["--lexer", "common-lisp"]);
    assert_eq!(json["language"], "common-lisp");
    assert_eq!(json["theme"], "zwit");
    assert_eq!(reconstructed_lines(&json).join("\n"), source);

    let lines = json["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 6, "trailing LF yields a final empty line");
    assert!(lines[5].as_array().unwrap().is_empty());

    let mut whitespace_tokens = 0;
    for line in lines {
        for token in line.as_array().unwrap() {
            let text = token["text"].as_str().unwrap();
            assert!(!text.is_empty(), "empty tokens must not be emitted");
            let all_ws = text.chars().all(char::is_whitespace);
            let no_ws = !text.chars().any(char::is_whitespace);
            assert!(all_ws || no_ws, "mixed whitespace token: {text:?}");
            if all_ws {
                whitespace_tokens += 1;
            }
        }
    }
    assert!(whitespace_tokens > 0);
    assert_eq!(lines[1][0]["text"], "  ");
    assert_eq!(lines[3][0]["text"], "  ");
}

#[test]
fn crlf_and_cr_are_normalized_to_lf() {
    let json = run_tokens("a\r\nb\rc\n", &["--lexer", "common-lisp"]);
    assert_eq!(reconstructed_lines(&json).join("\n"), "a\nb\nc\n");
}

#[test]
fn empty_input_blank_lines_and_trailing_newline() {
    let empty = run_tokens("", &["--lexer", "common-lisp"]);
    assert_eq!(reconstructed_lines(&empty).join("\n"), "");
    assert!(empty["lines"].as_array().unwrap().is_empty());

    let blanks = run_tokens("\n\n", &["--lexer", "common-lisp"]);
    assert_eq!(reconstructed_lines(&blanks), vec!["", "", ""]);

    let mixed = run_tokens("a\n\nb\n", &["--lexer", "common-lisp"]);
    assert_eq!(reconstructed_lines(&mixed), vec!["a", "", "b", ""]);
}

#[test]
fn resolves_theme_colors_and_font_styles() {
    let source = "(defun demo (x)\n  \"hi\" ; c\n  (+ x 1))\n";
    let json = run_tokens(source, &["--lexer", "common-lisp"]);
    let lines = json["lines"].as_array().unwrap();

    let find_token = |text: &str| -> &Value {
        lines
            .iter()
            .flat_map(|line| line.as_array().unwrap())
            .find(|token| token["text"] == text)
            .unwrap_or_else(|| panic!("missing token {text}"))
    };

    let defun = find_token("defun");
    assert_eq!(defun["color"], "#000000");
    assert_eq!(defun["bold"], true);
    assert!(defun.get("background").is_none(), "default background omitted");

    let demo = find_token("demo");
    assert_eq!(demo["bold"], true);

    let string = find_token("\"");
    assert_eq!(string["color"], "#e4202b");

    let comment = find_token("c");
    assert_eq!(comment["color"], "#4d4d4d");

    let number = find_token("1");
    assert_eq!(number["color"], "#1649d8");
}

#[test]
fn lexer_by_filename_and_unknown_lexer_error() {
    let by_name = run_tokens("fn main() {}\n", &["--filename", "src/main.rs"]);
    assert_eq!(by_name["language"], "rust");

    let by_lisp = run_tokens("(defun x ())\n", &["--filename", "init.lisp"]);
    assert_eq!(by_lisp["language"], "common-lisp");

    let theme = theme_path();
    let unknown = run_with_stdin(
        &[
            "tokens",
            "--lexer",
            "definitely-not-a-language",
            "--theme-file",
            theme.as_str(),
        ],
        "x",
    );
    assert!(!unknown.status.success());
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("not available"), "stderr: {stderr}");
}

#[test]
fn argument_errors_are_nonzero() {
    let theme = theme_path();
    let missing_lang = run_with_stdin(&["tokens", "--theme-file", theme.as_str()], "x");
    assert!(!missing_lang.status.success());
    assert!(String::from_utf8_lossy(&missing_lang.stderr).contains("--lexer or --filename"));

    let both = run_with_stdin(
        &[
            "tokens",
            "--lexer",
            "rust",
            "--filename",
            "main.rs",
            "--theme-file",
            theme.as_str(),
        ],
        "x",
    );
    assert!(!both.status.success());

    let bad_file = run_with_stdin(
        &[
            "tokens",
            "--lexer",
            "rust",
            "--theme-file",
            "/definitely/missing/theme.json",
        ],
        "x",
    );
    assert!(!bad_file.status.success());
    assert!(String::from_utf8_lossy(&bad_file.stderr).contains("theme"));
}

#[test]
fn builtin_theme_and_fallback_plain_work() {
    let builtin = run_with_stdin(
        &["tokens", "--lexer", "common-lisp", "--theme", "vitesse-light"],
        "(defun demo ())",
    );
    assert!(builtin.status.success());
    let json: Value = serde_json::from_slice(&builtin.stdout).unwrap();
    assert_eq!(json["theme"], "vitesse-light");
    assert_eq!(json["language"], "common-lisp");

    let theme = theme_path();
    let fallback = run_with_stdin(
        &[
            "tokens",
            "--lexer",
            "definitely-not-a-language",
            "--fallback-plain",
            "--theme-file",
            theme.as_str(),
        ],
        "plain text\n",
    );
    assert!(
        fallback.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&fallback.stderr)
    );
    let json: Value = serde_json::from_slice(&fallback.stdout).unwrap();
    assert_eq!(json["language"], "plain");
    assert_eq!(reconstructed_lines(&json).join("\n"), "plain text\n");
}

#[test]
fn input_file_and_file_themes_work() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("sample.lisp");
    let theme = dir.path().join("my-theme.json");
    fs::write(&input, "(print 1)\n").unwrap();
    fs::write(
        &theme,
        r##"{"name":"My Theme","type":"light","colors":{"foreground":"#111111","background":"#ffffff"},"tokenColors":[{"scope":"comment","settings":{"foreground":"#777777"}}]}"##,
    )
    .unwrap();

    let out = Command::new(bin())
        .args([
            "tokens",
            "--lexer",
            "common-lisp",
            "--input",
            input.to_str().unwrap(),
            "--theme-file",
            theme.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["theme"], "my theme");
    assert_eq!(reconstructed_lines(&json).join("\n"), "(print 1)\n");
}

#[test]
fn list_and_version_work() {
    let list = Command::new(bin()).arg("list").output().unwrap();
    assert!(list.status.success());
    let text = String::from_utf8_lossy(&list.stdout);
    assert!(text.contains("languages:"));
    assert!(text.contains("common-lisp -> lisp"));
    assert!(text.contains("themes:"));
    assert!(text.contains("vitesse-light"));

    let version = Command::new(bin()).arg("--version").output().unwrap();
    assert!(version.status.success());
    let text = String::from_utf8_lossy(&version.stdout);
    assert!(text.starts_with("giallo-cli "));
}

#[test]
fn snapshot_small_cl_snippet() {
    let source = "(defun demo (x)\n  \"hi\" ; c\n  (+ x 1))\n";
    let json = run_tokens(source, &["--lexer", "common-lisp"]);
    let expected: Value = serde_json::from_str(include_str!("fixtures/cl-snapshot.json")).unwrap();
    assert_eq!(json, expected);
}
