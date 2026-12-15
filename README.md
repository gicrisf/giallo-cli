# giallo-cli

Native command-line syntax highlighter built on [Giallo](https://github.com/getzola/giallo).
It reads source code, applies a TextMate grammar and VSCode-format theme, and
writes line-oriented styled token JSON for custom renderers such as JellyBot's
Zwit code cards.

- One Rust binary; no Node.js, Python, or network at runtime.
- Embeds Giallo's 220+ grammar and ~60 theme registry via the `dump` feature.
- Offline and deterministic; accepts a custom VSCode theme JSON file.
- EUPL-1.2 licensed, matching Giallo.

## Requirements

The prebuilt binary targets Linux `x86_64` (`x86_64-unknown-linux-musl`).
Building from source requires Rust 1.91 or newer.

## Install

Install the latest Linux `x86_64` prebuilt binary with the installer:

```sh
curl -fsSL https://raw.githubusercontent.com/gicrisf/giallo-cli/main/install.sh | bash
```

The installer places `giallo-cli` in `~/.local/bin`. Set
`GIALLO_CLI_INSTALL_DIR` to choose another directory, or `GIALLO_CLI_VERSION`
to pin a release.

Manual download from the [releases page](https://github.com/gicrisf/giallo-cli/releases):

```sh
version=0.1.0
archive="giallo-cli-v${version}-x86_64-unknown-linux-musl.tar.gz"
curl -fLO "https://github.com/gicrisf/giallo-cli/releases/download/v${version}/${archive}"
tar -xzf "${archive}"
mkdir -p ~/.local/bin
install "giallo-cli-v${version}-x86_64-unknown-linux-musl/giallo-cli" ~/.local/bin/
```

With Cargo:

```sh
cargo install --git https://github.com/gicrisf/giallo-cli --locked
```

Verify:

```sh
giallo-cli --version
```

## Usage

Highlight stdin:

```sh
printf '(defun demo (x) (+ x 1))\n' |
  giallo-cli tokens --lexer common-lisp --theme vitesse-light
```

Highlight a file and infer the language from its extension:

```sh
giallo-cli tokens --filename src/main.rs --theme vitesse-light < src/main.rs
```

Use a custom VSCode-format theme file (the theme name is read from its `name` field):

```sh
giallo-cli tokens --lexer common-lisp \
  --theme-file /usr/share/zwit/zwit-theme.json < init.lisp
```

Explain inputs:

```sh
giallo-cli tokens --input file.lisp --lexer common-lisp --theme-file theme.json
giallo-cli tokens --input - --lexer common-lisp --theme vitesse-light
```

List built-in languages and themes:

```sh
giallo-cli list
```

### Options

| Option | Meaning |
|---|---|
| `-l`, `--lexer <NAME>` | Giallo grammar name or alias (`common-lisp`, `lisp`, `python`, `rust`, ...). Conflicts with `--filename`. |
| `--filename <PATH>` | Infer the language from a filename or extension. Conflicts with `--lexer`. |
| `--input <FILE>` | Input path; `-` means standard input (default). |
| `--theme <NAME>` | Built-in theme name. Defaults to `vitesse-light`. Conflicts with `--theme-file`. |
| `--theme-file <FILE>` | Load a VSCode-format theme JSON file; overrides the default theme. |
| `--fallback-plain` | Use the `plain` grammar when the requested language is unknown. |
| `-h`, `--help` | Print help. |
| `-V`, `--version` | Print the version. |

## Token JSON

Output is written to stdout:

```json
{
  "language": "common-lisp",
  "theme": "zwit",
  "lines": [
    [
      {"text": "(", "color": "#000000", "bold": false, "italic": false, "underline": false},
      {"text": "defun", "color": "#000000", "bold": true, "italic": false, "underline": false},
      {"text": " ", "color": "#000000", "bold": false, "italic": false, "underline": false}
    ],
    []
  ]
}
```

- `text` is always present.
- `color` is the resolved foreground color, lowercase `#rrggbb` or `#rrggbbaa`.
- `background` is included only when it differs from the theme default.
- `bold`, `italic`, and `underline` are always present booleans.
- `theme` is the theme's canonical lowercase name.

### Lines and whitespace

- Input is normalized by Giallo the same way as the library: CRLF and CR become LF.
- `lines` is split on LF, so joining each line's token texts with `\n`
  reconstructs the normalized source exactly. A trailing LF produces a trailing
  empty line; empty input produces `"lines": []`; blank lines are preserved as
  empty arrays.
- Token text is split at whitespace boundaries: every token is either entirely
  whitespace or contains no whitespace. Adjacent tokens with the same style are
  merged within those runs. This preserves indentation and break opportunities
  for token-aware soft wrapping.
- The CLI disables Giallo's token merging and normalizes the stream the same way,
  so spaces and token boundaries never disappear.

## Themes

A theme file is a VSCode-format JSON object with `name`, `colors`
(`foreground` and `background`), and `tokenColors` rules using TextMate scope
selectors and `settings` (`foreground`, `background`, `fontStyle`). For example:

```json
{
  "name": "Zwit",
  "type": "light",
  "colors": { "foreground": "#000000", "background": "#f3f3f3" },
  "tokenColors": [
    { "scope": ["comment"], "settings": { "foreground": "#4d4d4d" } },
    { "scope": ["string", "constant.numeric"], "settings": { "foreground": "#1649d8" } },
    { "scope": ["keyword", "keyword.control"], "settings": { "foreground": "#e4202b" } },
    { "scope": ["entity.name.function"], "settings": { "foreground": "#000000", "fontStyle": "bold" } }
  ]
}
```

JellyBot ships its palette at `deploy/host-tools/zwit/zwit-theme.json`.

## Exit status

- `0`: success.
- `1`: invalid input/theme/lexer, I/O, or highlighting failure.
- `2`: command-line argument parsing error, including conflicting options.

Errors are written to stderr with a `giallo-cli:` prefix.

## Development

```sh
cargo test --locked
```

The tests cover lossless reproduction, CRLF normalization, empty/trailing lines,
whitespace token separation, filename inference, theme-file loading, built-in
themes, fallback-to-plain, CLI errors, listing, and a JSON snapshot.

The embedded registry (`builtin.zst`) comes from the published `giallo` crate's
`dump` feature; no Node.js or extra asset build is needed.

## Credits

Built on [Giallo](https://github.com/getzola/giallo) by the Zola project. This
CLI is an independent front end for JellyBot's code cards and is not affiliated
with the Giallo or Zola projects.

## License

EUPL-1.2. See [LICENSE](LICENSE).
