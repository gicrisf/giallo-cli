use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use giallo::{Highlighter, infer_language, list_registry, normalize_language};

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
    let text = list_registry()?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    if let Err(err) = out.write_all(text.as_bytes()) {
        if err.kind() == io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(err.into());
    }
    Ok(())
}

fn run_tokens(args: TokensArgs) -> Result<()> {
    let lang = select_language(&args)?;
    let source = read_input(&args.input)?;
    let highlighter = Highlighter::new(args.theme.as_deref(), args.theme_file.as_deref())?;
    let json = highlighter.tokens_json(&source, &lang, args.fallback_plain)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    if let Err(err) = writeln!(out, "{json}") {
        if err.kind() == io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(err.into());
    }
    Ok(())
}

fn select_language(args: &TokensArgs) -> Result<String> {
    match (&args.lexer, &args.filename) {
        (Some(lexer), None) => normalize_language(lexer),
        (None, Some(filename)) => infer_language(filename),
        (Some(_), Some(_)) => bail!("use either --lexer or --filename, not both"),
        (None, None) => bail!("specify --lexer or --filename"),
    }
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
