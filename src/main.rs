use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use giallo::{FontStyle, HighlightOptions, Registry, Style, ThemeVariant};
use serde::{Deserialize, Serialize};

#[derive(Debug, Parser)]
#[command(
    name = "giallo-cli",
    version,
    about = "Syntax highlight source code to styled token JSON using Giallo"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Highlight source code and print line-oriented token JSON.
    Tokens(TokensArgs),
    /// List the built-in languages and themes.
    List,
}

#[derive(Debug, Parser)]
struct TokensArgs {
    /// Giallo grammar name or alias (for example common-lisp, lisp, python, rust).
    #[arg(short = 'l', long, conflicts_with = "filename")]
    lexer: Option<String>,

    /// Infer the language from a file name or extension.
    #[arg(long, conflicts_with = "lexer")]
    filename: Option<PathBuf>,

    /// Input file path, or - for standard input.
    #[arg(long, default_value = "-")]
    input: String,

    /// Built-in theme name.
    #[arg(long, conflicts_with = "theme_file")]
    theme: Option<String>,

    /// VSCode-format theme JSON file. The theme name is read from the file.
    #[arg(long)]
    theme_file: Option<PathBuf>,

    /// Fall back to the plain grammar when the requested language is unknown.
    #[arg(long)]
    fallback_plain: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Output {
    language: String,
    theme: String,
    lines: Vec<Vec<Token>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Token {
    text: String,
    color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<String>,
    bold: bool,
    italic: bool,
    underline: bool,
}

#[derive(Debug, Deserialize)]
struct ThemeHeader {
    name: String,
}

const DEFAULT_THEME: &str = "vitesse-light";

const BUILTIN_THEMES: &[&str] = &[
    "andromeeda",
    "aurora-x",
    "ayu-dark",
    "ayu-light",
    "ayu-mirage",
    "catppuccin-frappe",
    "catppuccin-latte",
    "catppuccin-macchiato",
    "catppuccin-mocha",
    "dark-plus",
    "dracula",
    "dracula-soft",
    "everforest-dark",
    "everforest-light",
    "github-dark",
    "github-dark-default",
    "github-dark-dimmed",
    "github-dark-high-contrast",
    "github-light",
    "github-light-default",
    "github-light-high-contrast",
    "gruvbox-dark-hard",
    "gruvbox-dark-medium",
    "gruvbox-dark-soft",
    "gruvbox-light-hard",
    "gruvbox-light-medium",
    "gruvbox-light-soft",
    "horizon",
    "horizon-bright",
    "houston",
    "kanagawa-dragon",
    "kanagawa-lotus",
    "kanagawa-wave",
    "laserwave",
    "light-plus",
    "material-theme",
    "material-theme-darker",
    "material-theme-lighter",
    "material-theme-ocean",
    "material-theme-palenight",
    "min-dark",
    "min-light",
    "monokai",
    "night-owl",
    "night-owl-light",
    "nord",
    "one-dark-pro",
    "one-light",
    "plastic",
    "poimandres",
    "red",
    "rose-pine",
    "rose-pine-dawn",
    "rose-pine-moon",
    "slack-dark",
    "slack-ochin",
    "snazzy-light",
    "solarized-dark",
    "solarized-light",
    "synthwave-84",
    "tokyo-night",
    "vesper",
    "vitesse-black",
    "vitesse-dark",
    "vitesse-light",
];

fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        eprintln!("giallo-cli: {err:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Tokens(args) => run_tokens(args),
        Command::List => run_list(),
    }
}

fn run_list() -> Result<()> {
    let mut registry = Registry::builtin().context("load built-in Giallo registry")?;
    registry.link_grammars();

    let mut grammars: Vec<_> = registry
        .get_grammar_names()
        .into_iter()
        .map(|g| {
            let aliases = if g.aliases.is_empty() {
                String::new()
            } else {
                format!(" -> {}", g.aliases.join(", "))
            };
            format!("{}{}", g.name, aliases)
        })
        .collect();
    grammars.sort();

    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut write_line = |line: &str| -> Result<()> {
        if let Err(err) = writeln!(out, "{line}") {
            if err.kind() == io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(err.into());
        }
        Ok(())
    };
    write_line("languages:")?;
    for grammar in grammars {
        write_line(&format!("  {grammar}"))?;
    }
    write_line("themes:")?;
    for theme in BUILTIN_THEMES {
        write_line(&format!("  {theme}"))?;
    }
    Ok(())
}

fn run_tokens(args: TokensArgs) -> Result<()> {
    let lang = select_language(&args)?;
    let source = read_input(&args.input)?;

    let mut registry = Registry::builtin().context("load built-in Giallo registry")?;
    registry.link_grammars();

    let theme_name = select_theme(&mut registry, &args)?;
    if !args.fallback_plain && !registry.contains_grammar(&lang) {
        bail!("language `{lang}` is not available in the Giallo registry");
    }
    if !registry.contains_theme(&theme_name) {
        bail!("theme `{theme_name}` is not available in the Giallo registry");
    }

    let options = HighlightOptions::new(&lang, ThemeVariant::Single(theme_name.as_str()))
        .merge_whitespace(false)
        .merge_same_style_tokens(false)
        .fallback_to_plain(args.fallback_plain);

    let highlighted = registry
        .highlight(&source, &options)
        .with_context(|| format!("highlight source as `{lang}` with theme `{theme_name}`"))?;

    let ThemeVariant::Single(compiled_theme) = &highlighted.theme else {
        bail!("expected a single theme");
    };
    let default_style = compiled_theme.default_style;

    let mut lines = Vec::with_capacity(highlighted.tokens.len());
    for line in highlighted.tokens {
        let mut segments: Vec<(String, Style)> = Vec::new();
        for token in line {
            let ThemeVariant::Single(style) = token.style else {
                bail!("expected a single token style");
            };
            for segment in whitespace_runs(&token.text) {
                let whitespace = segment.chars().all(char::is_whitespace);
                if let Some((last_text, last_style)) = segments.last_mut()
                    && *last_style == style
                    && last_text.chars().all(char::is_whitespace) == whitespace
                {
                    last_text.push_str(segment);
                    continue;
                }
                segments.push((segment.to_string(), style));
            }
        }

        let mut out_line = Vec::with_capacity(segments.len());
        for (text, style) in segments {
            let background = if style.background != default_style.background {
                Some(style.background.as_hex().to_ascii_lowercase())
            } else {
                None
            };
            out_line.push(Token {
                text,
                color: style.foreground.as_hex().to_ascii_lowercase(),
                background,
                bold: style.font_style.contains(FontStyle::BOLD),
                italic: style.font_style.contains(FontStyle::ITALIC),
                underline: style.font_style.contains(FontStyle::UNDERLINE),
            });
        }
        lines.push(out_line);
    }

    let output = Output {
        language: highlighted.language.to_string(),
        theme: compiled_theme.name.to_ascii_lowercase(),
        lines,
    };
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, &output).context("write token JSON")?;
    println!();
    Ok(())
}

fn select_language(args: &TokensArgs) -> Result<String> {
    match (&args.lexer, &args.filename) {
        (Some(lexer), None) => {
            let trimmed = lexer.trim();
            if trimmed.is_empty() {
                bail!("--lexer must not be empty");
            }
            Ok(trimmed.to_ascii_lowercase())
        }
        (None, Some(filename)) => infer_language(filename),
        (Some(_), Some(_)) => bail!("use either --lexer or --filename, not both"),
        (None, None) => bail!("specify --lexer or --filename"),
    }
}

fn infer_language(path: &Path) -> Result<String> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match file_name.as_str() {
        "dockerfile" | "containerfile" => return Ok("dockerfile".into()),
        "makefile" | "gnumakefile" => return Ok("make".into()),
        "cmakelists.txt" => return Ok("cmake".into()),
        "justfile" => return Ok("just".into()),
        _ => {}
    }

    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .filter(|ext| !ext.is_empty())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "cannot infer a language from `{}`; pass --lexer",
                path.display()
            )
        })?;

    let language = match extension.as_str() {
        "lisp" | "lsp" | "asd" | "cl" => "common-lisp",
        "el" => "emacs-lisp",
        "rs" => "rust",
        "py" | "pyw" | "pyi" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "jsx",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "yml" | "yaml" => "yaml",
        "md" | "markdown" => "markdown",
        "htm" | "html" => "html",
        "sh" | "bash" | "zsh" => "shellscript",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "cpp",
        "h" => "c",
        "rb" => "ruby",
        "pl" | "pm" => "perl",
        "kt" | "kts" => "kotlin",
        "cs" => "csharp",
        "fs" => "fsharp",
        "ml" => "ocaml",
        "hs" => "haskell",
        "ex" | "exs" => "elixir",
        "erl" => "erlang",
        "clj" | "cljs" | "cljc" => "clojure",
        "scm" | "ss" | "rkt" => "racket",
        "s" | "asm" => "asm",
        "toml" => "toml",
        "css" => "css",
        "scss" => "scss",
        "sql" => "sql",
        "xml" => "xml",
        "svg" => "xml",
        "tex" => "latex",
        "proto" => "proto",
        "tf" | "tfvars" => "hcl",
        "nix" => "nix",
        "go" => "go",
        "java" => "java",
        "php" => "php",
        "swift" => "swift",
        "dart" => "dart",
        "lua" => "lua",
        "r" => "r",
        "jl" => "julia",
        "zig" => "zig",
        other => other,
    };
    Ok(language.to_string())
}

fn select_theme(registry: &mut Registry, args: &TokensArgs) -> Result<String> {
    if let Some(path) = &args.theme_file {
        let bytes = fs::read(path)
            .with_context(|| format!("read theme file `{}`", path.display()))?;
        let header: ThemeHeader = serde_json::from_slice(&bytes)
            .with_context(|| format!("parse theme file `{}`", path.display()))?;
        registry
            .add_theme_from_path(path)
            .with_context(|| format!("load theme file `{}`", path.display()))?;
        return Ok(header.name.to_lowercase());
    }
    Ok(args
        .theme
        .as_deref()
        .unwrap_or(DEFAULT_THEME)
        .to_ascii_lowercase())
}

fn read_input(path: &str) -> Result<String> {
    if path == "-" {
        let mut source = String::new();
        io::stdin()
            .read_to_string(&mut source)
            .context("read source from standard input")?;
        return Ok(source);
    }
    fs::read_to_string(path).with_context(|| format!("read input file `{path}`"))
}

fn whitespace_runs(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut runs = Vec::new();
    let mut start = 0;
    let mut previous: Option<bool> = None;
    for (idx, ch) in text.char_indices() {
        let is_ws = ch.is_whitespace();
        if let Some(prev) = previous
            && prev != is_ws
        {
            runs.push(&text[start..idx]);
            start = idx;
        }
        previous = Some(is_ws);
    }
    runs.push(&text[start..]);
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_runs_split_every_transition() {
        assert_eq!(whitespace_runs(""), Vec::<&str>::new());
        assert_eq!(whitespace_runs("abc"), vec!["abc"]);
        assert_eq!(whitespace_runs("  (x y)"), vec!["  ", "(x", " ", "y)"]);
        assert_eq!(whitespace_runs("a\t\nb"), vec!["a", "\t\n", "b"]);
    }

    #[test]
    fn infers_language_from_common_filenames() {
        assert_eq!(infer_language(Path::new("src/main.rs")).unwrap(), "rust");
        assert_eq!(infer_language(Path::new("init.lisp")).unwrap(), "common-lisp");
        assert_eq!(infer_language(Path::new("Dockerfile")).unwrap(), "dockerfile");
        assert_eq!(infer_language(Path::new("script.py")).unwrap(), "python");
        assert!(infer_language(Path::new("README")).is_err());
    }
}
