use std::ffi::{CStr, CString, c_char, c_int};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::ptr;
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow, bail};
use giallo_lib::{FontStyle, HighlightOptions, Registry, Style, ThemeVariant};
use serde::{Deserialize, Serialize};

pub const DEFAULT_THEME: &str = "vitesse-light";
pub const BUILTIN_THEMES: &[&str] = &[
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    pub language: String,
    pub theme: String,
    pub lines: Vec<Vec<Token>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    pub text: String,
    pub color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

#[derive(Debug, Deserialize)]
struct ThemeHeader {
    name: String,
}

pub fn normalize_language(lang: &str) -> Result<String> {
    let trimmed = lang.trim();
    if trimmed.is_empty() {
        bail!("lexer must not be empty");
    }
    Ok(trimmed.to_ascii_lowercase())
}

pub fn infer_language(path: &Path) -> Result<String> {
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
            anyhow!(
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

fn load_theme_from_path(registry: &mut Registry, path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("read theme file `{}`", path.display()))?;
    let header: ThemeHeader =
        serde_json::from_slice(&bytes).with_context(|| format!("parse theme file `{}`", path.display()))?;
    registry
        .add_theme_from_path(path)
        .with_context(|| format!("load theme file `{}`", path.display()))?;
    Ok(header.name.to_lowercase())
}

pub fn list_registry() -> Result<String> {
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

    let mut out = String::new();
    out.push_str("languages:\n");
    for grammar in grammars {
        out.push_str(&format!("  {grammar}\n"));
    }
    out.push_str("themes:\n");
    for theme in BUILTIN_THEMES {
        out.push_str(&format!("  {theme}\n"));
    }
    Ok(out)
}

pub struct Highlighter {
    registry: Registry,
    theme_name: String,
}

impl Highlighter {
    pub fn new(theme_name: Option<&str>, theme_path: Option<&Path>) -> Result<Self> {
        let mut registry = Registry::builtin().context("load built-in Giallo registry")?;
        registry.link_grammars();

        let theme_name = match theme_path {
            Some(path) => load_theme_from_path(&mut registry, path)?,
            None => theme_name
                .filter(|name| !name.is_empty())
                .unwrap_or(DEFAULT_THEME)
                .to_ascii_lowercase(),
        };
        if !registry.contains_theme(&theme_name) {
            bail!("theme `{theme_name}` is not available in the Giallo registry");
        }
        Ok(Self {
            registry,
            theme_name,
        })
    }

    pub fn theme_name(&self) -> &str {
        &self.theme_name
    }

    pub fn highlight(&self, source: &str, lang: &str, fallback_plain: bool) -> Result<Output> {
        let lang = normalize_language(lang)?;
        if !fallback_plain && !self.registry.contains_grammar(&lang) {
            bail!("language `{lang}` is not available in the Giallo registry");
        }

        let theme_name = &self.theme_name;
        let options = HighlightOptions::new(&lang, ThemeVariant::Single(theme_name.as_str()))
            .merge_whitespace(false)
            .merge_same_style_tokens(false)
            .fallback_to_plain(fallback_plain);

        let highlighted = self
            .registry
            .highlight(source, &options)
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

        Ok(Output {
            language: highlighted.language.to_string(),
            theme: compiled_theme.name.to_ascii_lowercase(),
            lines,
        })
    }

    pub fn tokens_json(&self, source: &str, lang: &str, fallback_plain: bool) -> Result<String> {
        let output = self.highlight(source, lang, fallback_plain)?;
        serde_json::to_string(&output).context("serialize token JSON")
    }
}

pub const GIALLO_ABI_VERSION: u32 = 1;

#[repr(C)]
pub struct GialloHandle {
    inner: Mutex<Highlighter>,
}

unsafe fn set_error(err_out: *mut *mut c_char, message: impl Into<String>) {
    if err_out.is_null() {
        return;
    }
    let cleaned = message.into().replace('\0', " ");
    let text = CString::new(cleaned)
        .unwrap_or_else(|_| CString::new("giallo error").expect("static error string"));
    unsafe {
        *err_out = text.into_raw();
    }
}

unsafe fn cstr_to_str<'a>(ptr: *const c_char, name: &str) -> Result<Option<&'a str>> {
    if ptr.is_null() {
        return Ok(None);
    }
    let text = unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .with_context(|| format!("{name} is not valid UTF-8"))?;
    Ok(Some(text))
}

#[unsafe(no_mangle)]
pub extern "C" fn giallo_abi_version() -> u32 {
    GIALLO_ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn giallo_new(
    theme_name: *const c_char,
    theme_path: *const c_char,
    err_out: *mut *mut c_char,
) -> *mut GialloHandle {
    if !err_out.is_null() {
        unsafe {
            *err_out = ptr::null_mut();
        }
    }
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<*mut GialloHandle> {
        let theme_name = unsafe { cstr_to_str(theme_name, "theme_name")? }
            .filter(|name| !name.is_empty());
        let theme_path = unsafe { cstr_to_str(theme_path, "theme_path")? }
            .filter(|path| !path.is_empty())
            .map(Path::new);
        let highlighter = Highlighter::new(theme_name, theme_path)?;
        Ok(Box::into_raw(Box::new(GialloHandle {
            inner: Mutex::new(highlighter),
        })))
    }));
    match result {
        Ok(Ok(handle)) => handle,
        Ok(Err(err)) => {
            unsafe {
                set_error(err_out, format!("{err:#}"));
            }
            ptr::null_mut()
        }
        Err(_) => {
            unsafe {
                set_error(err_out, "panic in giallo_new");
            }
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn giallo_free(handle: *mut GialloHandle) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        drop(Box::from_raw(handle));
    }));
}

#[unsafe(no_mangle)]
pub extern "C" fn giallo_tokens_json(
    handle: *mut GialloHandle,
    source: *const u8,
    source_len: usize,
    lexer: *const c_char,
    fallback_plain: c_int,
    err_out: *mut *mut c_char,
) -> *mut c_char {
    if !err_out.is_null() {
        unsafe {
            *err_out = ptr::null_mut();
        }
    }
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<*mut c_char> {
        if handle.is_null() {
            bail!("giallo handle is null");
        }
        let source = if source_len == 0 {
            ""
        } else {
            if source.is_null() {
                bail!("source is null");
            }
            let bytes = unsafe { std::slice::from_raw_parts(source, source_len) };
            std::str::from_utf8(bytes).context("source is not valid UTF-8")?
        };
        let lexer = unsafe { cstr_to_str(lexer, "lexer")? }
            .ok_or_else(|| anyhow!("lexer is null"))?;
        let highlighter = unsafe { &*handle }
            .inner
            .lock()
            .map_err(|_| anyhow!("giallo handle lock poisoned"))?;
        let json = highlighter.tokens_json(source, lexer, fallback_plain != 0)?;
        let text = CString::new(json).context("token JSON contains NUL byte")?;
        Ok(text.into_raw())
    }));
    match result {
        Ok(Ok(json)) => json,
        Ok(Err(err)) => {
            unsafe {
                set_error(err_out, format!("{err:#}"));
            }
            ptr::null_mut()
        }
        Err(_) => {
            unsafe {
                set_error(err_out, "panic in giallo_tokens_json");
            }
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn giallo_string_free(text: *mut c_char) {
    if text.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        drop(CString::from_raw(text));
    }));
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

    #[test]
    fn ffi_tokens_json_roundtrip() {
        let mut err: *mut c_char = ptr::null_mut();
        let handle = giallo_new(c"vitesse-light".as_ptr(), ptr::null(), &mut err);
        assert!(!handle.is_null(), "giallo_new failed");
        assert!(err.is_null());

        let source = "(defun demo (x)\n  \"hi\")\n";
        let json = giallo_tokens_json(
            handle,
            source.as_ptr(),
            source.len(),
            c"common-lisp".as_ptr(),
            0,
            &mut err,
        );
        assert!(!json.is_null(), "giallo_tokens_json failed");
        assert!(err.is_null());
        let text = unsafe { CStr::from_ptr(json) }.to_str().unwrap().to_string();
        giallo_string_free(json);
        let parsed: Output = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.language, "common-lisp");
        assert_eq!(parsed.theme, "vitesse-light");

        let bad = giallo_tokens_json(
            handle,
            source.as_ptr(),
            source.len(),
            c"definitely-not-a-language".as_ptr(),
            0,
            &mut err,
        );
        assert!(bad.is_null());
        assert!(!err.is_null());
        giallo_string_free(err);

        giallo_free(handle);
        assert_eq!(giallo_abi_version(), GIALLO_ABI_VERSION);
    }
}
