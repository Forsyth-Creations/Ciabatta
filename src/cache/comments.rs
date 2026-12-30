//! `sha_without_comments`: a source file with its comments and blank lines
//! taken out, so that commenting code doesn't move a cache key.
//!
//! The one thing this must never do is make two files that *mean* different
//! things hash the same: that is a stale artifact served as a fresh one. A
//! needless rebuild is only slow. So every doubt is settled towards keeping
//! text:
//!
//! * A file that doesn't scan cleanly — an unterminated string, a syntax
//!   error, a language not listed here — is hashed exactly as it is.
//! * Whatever is inside a string is untouched, blank lines and `#`s included.
//! * A comment something reads is not a comment: Rust's doc comments (they are
//!   compiled — doctests, `clap` help, macros), Python's `# type:` and
//!   `# noqa`, JavaScript's `@ts-ignore`, `webpackChunkName` and the like.
//!
//! What does move without the key noticing is line numbers: a panic message or
//! a stack trace from a reused build counts lines as they were when it was
//! built.

use std::path::Path;

/// Larger files are hashed as they are. Nobody comments a source file this
/// size by hand; it is a generated bundle.
const MAX_BYTES: usize = 1024 * 1024;

/// How deeply f-strings may nest before a file is hashed as it is.
const MAX_NESTING: usize = 32;

/// Extensions with a scanner below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Language {
    Rust,
    Python,
    /// JavaScript and TypeScript, with or without JSX.
    JavaScript,
}

fn language(path: &Path) -> Option<Language> {
    Some(match path.extension()?.to_str()? {
        "rs" => Language::Rust,
        "py" | "pyi" => Language::Python,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" => Language::JavaScript,
        _ => return None,
    })
}

/// Whether `path` is in a language whose comments can be taken out.
pub fn supports(path: &Path) -> bool {
    language(path).is_some()
}

/// `bytes`, the contents of `path`, without comments and blank lines — or
/// `None` when they should be hashed as they are.
pub fn strip(path: &Path, bytes: &[u8]) -> Option<String> {
    let language = language(path)?;
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let source = std::str::from_utf8(bytes).ok()?;
    let spans = match language {
        Language::Rust => rust(source)?,
        Language::Python => python(source)?,
        Language::JavaScript => javascript(path, source)?,
    };
    Some(render(source, &spans))
}

/// A stretch of source that isn't plain code.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: usize,
    end: usize,
    /// A comment to drop; otherwise text to keep to the byte — a string, or a
    /// comment that something reads.
    comment: bool,
}

// ─── Putting it back together ───────────────────────────────────────────────

/// What is left of `source`: `spans` in order, the comments among them gone,
/// and lines with nothing on them gone too.
fn render(source: &str, spans: &[Span]) -> String {
    let mut out = Output::default();
    let mut at = 0;
    for span in spans {
        out.code(&source[at..span.start]);
        let text = &source[span.start..span.end];
        if span.comment {
            out.comment(text);
        } else {
            out.verbatim(text);
        }
        at = span.end;
    }
    out.code(&source[at..]);
    if out.text.len() > out.line {
        out.newline();
    }
    out.text
}

#[derive(Default)]
struct Output {
    text: String,
    /// Where the line being written starts.
    line: usize,
    /// Nothing before here may be trimmed: it came from a string.
    fixed: usize,
    /// A comment was just dropped, so the spaces after it go too.
    skipping: bool,
    /// …and the code either side of it may need a space to stay apart.
    apart: bool,
}

impl Output {
    fn code(&mut self, code: &str) {
        for c in code.chars() {
            let blank = matches!(c, ' ' | '\t' | '\r' | '\x0c');
            if self.skipping && blank {
                continue;
            }
            if c == '\n' {
                self.newline();
                continue;
            }
            self.separate(c);
            self.text.push(c);
        }
    }

    fn verbatim(&mut self, text: &str) {
        if let Some(first) = text.chars().next() {
            self.separate(first);
        }
        self.text.push_str(text);
        self.fixed = self.text.len();
    }

    fn comment(&mut self, comment: &str) {
        let kept = self.trimmed();
        self.skipping = true;
        if kept == self.line {
            // Nothing but indentation so far, which stays: in case code
            // follows on this line, it is that code's.
            return;
        }
        self.text.truncate(kept);
        if comment.contains('\n') {
            // JavaScript ends a statement at a line break inside a comment.
            self.newline();
            self.skipping = true;
        } else {
            self.apart = true;
        }
    }

    /// How long the text is without the spaces at the end of its last line.
    fn trimmed(&self) -> usize {
        let floor = self.line.max(self.fixed);
        floor
            + self.text[floor..]
                .trim_end_matches([' ', '\t', '\r', '\x0c'])
                .len()
    }

    /// About to write `next`: put a space first if a dropped comment was all
    /// that kept it from joining what came before.
    fn separate(&mut self, next: char) {
        self.skipping = false;
        if std::mem::take(&mut self.apart)
            && !self.text.ends_with(['(', '[', '{', ',', ';'])
            && !matches!(next, ')' | ']' | '}' | ',' | ';')
        {
            self.text.push(' ');
        }
    }

    fn newline(&mut self) {
        self.skipping = false;
        self.apart = false;
        self.text.truncate(self.trimmed());
        // The blank line after a `\` is what ends that statement in Python.
        let continued = self.text[..self.line].ends_with("\\\n");
        if self.text.len() > self.line || continued {
            self.text.push('\n');
        }
        self.line = self.text.len();
    }
}

// ─── Scanning ───────────────────────────────────────────────────────────────

/// The end of the line `at` is on, before its line break.
fn line_end(b: &[u8], at: usize) -> usize {
    let end = b[at..]
        .iter()
        .position(|c| *c == b'\n')
        .map_or(b.len(), |n| at + n);
    if end > at && b[end - 1] == b'\r' {
        end - 1
    } else {
        end
    }
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

/// The end of the identifier or number starting at `at`.
fn word_end(b: &[u8], at: usize) -> usize {
    b[at..]
        .iter()
        .position(|c| !is_word(*c))
        .map_or(b.len(), |n| at + n)
}

/// `at` moved past a backslash and what it escapes — a line break written
/// `\r\n` being one thing.
fn escaped(b: &[u8], at: usize) -> usize {
    if b[at + 1..].starts_with(b"\r\n") {
        at + 3
    } else {
        at + 2
    }
}

fn rust(source: &str) -> Option<Vec<Span>> {
    let b = source.as_bytes();
    let mut spans = Vec::new();
    let mut at = 0;
    // A cargo script's embedded manifest is written in something else.
    if source.starts_with("---") {
        return None;
    }
    if source.starts_with("#!") && !source[2..].trim_start().starts_with('[') {
        let end = line_end(b, 0);
        spans.push(Span {
            start: 0,
            end,
            comment: false,
        });
        at = end;
    }
    while at < b.len() {
        let start = at;
        let mut comment = false;
        match b[at] {
            b'/' if b[at..].starts_with(b"//") => {
                at = line_end(b, at);
                let text = &source[start..at];
                let doc = (text.starts_with("///") && !text.starts_with("////"))
                    || text.starts_with("//!");
                // Clippy looks for a safety comment beside an `unsafe`.
                comment = !doc && !text.contains("SAFETY:");
            }
            b'/' if b[at..].starts_with(b"/*") => {
                at = rust_block_end(b, at)?;
                let text = &source[start..at];
                let doc = (text.starts_with("/**")
                    && !text.starts_with("/***")
                    && !text.starts_with("/**/"))
                    || text.starts_with("/*!");
                comment = !doc && !text.contains("SAFETY:");
            }
            b'"' => at = quoted_end(b, at)?,
            b'\'' => match rust_char_end(source, at) {
                Some(end) => at = end,
                // A lifetime.
                None => {
                    at += 1;
                    continue;
                }
            },
            c if is_word(c) => {
                at = word_end(b, at);
                if !matches!(&source[start..at], "r" | "br" | "cr") {
                    continue;
                }
                let hashes = b[at..].iter().take_while(|c| **c == b'#').count();
                if b.get(at + hashes) != Some(&b'"') {
                    // `r#type`, or a variable called `r`.
                    continue;
                }
                let close = format!("\"{}", "#".repeat(hashes));
                let body = at + hashes + 1;
                at = body + source[body..].find(&close)? + close.len();
            }
            _ => {
                at += 1;
                continue;
            }
        }
        spans.push(Span {
            start,
            end: at,
            comment,
        });
    }
    Some(spans)
}

/// The end of the block comment at `at`. Rust's nest.
fn rust_block_end(b: &[u8], mut at: usize) -> Option<usize> {
    let mut depth = 0;
    while at < b.len() {
        if b[at..].starts_with(b"/*") {
            depth += 1;
            at += 2;
        } else if b[at..].starts_with(b"*/") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return Some(at);
            }
        } else {
            at += 1;
        }
    }
    None
}

/// The end of the `"…"` at `at`, which may run over several lines.
fn quoted_end(b: &[u8], mut at: usize) -> Option<usize> {
    at += 1;
    while at < b.len() {
        match b[at] {
            b'\\' => at += 2,
            b'"' => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

/// The end of the character literal at `at`, or `None` for a lifetime.
fn rust_char_end(source: &str, at: usize) -> Option<usize> {
    let rest = &source[at + 1..];
    let first = rest.chars().next()?;
    if first == '\\' {
        // Past the escaped character, which may itself be a quote.
        let after = 1 + rest[1..].chars().next()?.len_utf8();
        return Some(at + 1 + after + rest[after..].find('\'')? + 1);
    }
    (first != '\'' && rest[first.len_utf8()..].starts_with('\''))
        .then(|| at + 1 + first.len_utf8() + 1)
}

/// What a Python comment holds when a tool reads it.
const PYTHON_DIRECTIVES: &[&str] = &[
    "type:",
    "noqa",
    "nosec",
    "pragma",
    "pylint:",
    "pyright:",
    "mypy:",
    "pyre-",
    "pytype:",
    "ty:",
    "ruff:",
    "flake8",
    "fmt:",
    "isort",
    "yapf",
    "cython:",
    "distutils:",
];

fn python(source: &str) -> Option<Vec<Span>> {
    let b = source.as_bytes();
    let mut spans = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let start = at;
        let mut comment = false;
        match b[at] {
            b'#' => {
                at = line_end(b, at);
                let text = &source[start..at];
                // Inline script metadata: dependencies, written in comments.
                if text.starts_with("# ///") {
                    return None;
                }
                let lower = text.to_lowercase();
                let heading = source[..start].matches('\n').count() < 2
                    && (text.starts_with("#!") || lower.contains("coding"));
                comment = !heading && !PYTHON_DIRECTIVES.iter().any(|d| lower.contains(d));
            }
            b'"' | b'\'' => at = python_string_end(b, at, "", 0)?,
            c if is_word(c) => {
                let end = word_end(b, at);
                let word = &source[at..end];
                if !is_string_prefix(word) || !matches!(b.get(end), Some(b'"' | b'\'')) {
                    at = end;
                    continue;
                }
                at = python_string_end(b, end, word, 0)?;
            }
            _ => {
                at += 1;
                continue;
            }
        }
        spans.push(Span {
            start,
            end: at,
            comment,
        });
    }
    Some(spans)
}

fn is_string_prefix(word: &str) -> bool {
    word.len() <= 2
        && word
            .bytes()
            .all(|c| matches!(c.to_ascii_lowercase(), b'r' | b'b' | b'u' | b'f' | b't'))
}

/// The end of the Python string whose opening quote is at `at`.
fn python_string_end(b: &[u8], at: usize, prefix: &str, nesting: usize) -> Option<usize> {
    if nesting > MAX_NESTING {
        return None;
    }
    let has = |c: char| prefix.to_ascii_lowercase().contains(c);
    let (formatted, raw) = (has('f') || has('t'), has('r'));
    let quote = b[at];
    let triple = b[at..].starts_with(&[quote; 3]);
    let close: &[u8] = if triple { &[quote; 3] } else { &[quote] };
    let mut at = at + close.len();
    while at < b.len() {
        if b[at..].starts_with(close) {
            return Some(at + close.len());
        }
        match b[at] {
            b'\\' if formatted && matches!(b.get(at + 1), Some(b'{' | b'}')) => at += 1,
            // `\N{BULLET}` is a character, not a replacement.
            b'\\' if formatted && !raw && b[at + 1..].starts_with(b"N{") => {
                at += b[at..].iter().position(|c| *c == b'}')? + 1;
            }
            b'\\' => at = escaped(b, at),
            b'\n' if !triple => return None,
            b'{' if formatted && b.get(at + 1) == Some(&b'{') => at += 2,
            b'{' if formatted => at = python_field_end(b, at, close, nesting + 1)?,
            _ => at += 1,
        }
    }
    None
}

/// The end of the `{…}` at `at` in an f-string closed by `close`.
///
/// Since Python 3.12 the expression may reuse the string's own quotes, so
/// `f"{d["#"]}"` is one string, and finding where it ends means reading the
/// expression.
fn python_field_end(b: &[u8], mut at: usize, close: &[u8], nesting: usize) -> Option<usize> {
    if nesting > MAX_NESTING {
        return None;
    }
    let mut depth = 0usize;
    at += 1;
    while at < b.len() {
        match b[at] {
            b'}' if depth == 0 => return Some(at + 1),
            b'(' | b'[' | b'{' => {
                depth += 1;
                at += 1;
            }
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                at += 1;
            }
            // Legal, and too rare to be worth getting wrong.
            b'#' | b'\n' => return None,
            // The format spec: text up to the brace, but for nested fields.
            b':' if depth == 0 => {
                at += 1;
                loop {
                    match *b.get(at)? {
                        b'}' => return Some(at + 1),
                        b'{' => at = python_field_end(b, at, close, nesting + 1)?,
                        b'\n' => return None,
                        _ if b[at..].starts_with(close) => return None,
                        _ => at += 1,
                    }
                }
            }
            b'"' | b'\'' => at = python_string_end(b, at, "", nesting + 1)?,
            c if is_word(c) => {
                let end = word_end(b, at);
                let word = std::str::from_utf8(&b[at..end]).ok()?;
                at = if is_string_prefix(word) && matches!(b.get(end), Some(b'"' | b'\'')) {
                    python_string_end(b, end, word, nesting + 1)?
                } else {
                    end
                };
            }
            _ => at += 1,
        }
    }
    None
}

/// What a JavaScript comment holds when a tool reads it. `@` alone covers
/// `@ts-ignore`, `@license`, `@jsx`, `@vite-ignore`, `@__PURE__` and every
/// JSDoc type.
const JAVASCRIPT_DIRECTIVES: &[&str] = &[
    "@",
    "#__",
    "eslint",
    "oxlint",
    "jshint",
    "jslint",
    "global",
    "exported",
    "prettier-ignore",
    "biome-ignore",
    "webpack",
    "turbopack",
    "istanbul",
    "c8 ",
    "v8 ",
    "node:coverage",
];

/// JavaScript needs a real parser: whether `//` opens a comment depends on
/// whether it is in a regular expression, a template or the text of a JSX
/// element, and only the grammar says which.
fn javascript(path: &Path, source: &str) -> Option<Vec<Span>> {
    use oxc_parser::{Kind, Parser, config::TokensParserConfig};

    let kind = oxc_span::SourceType::from_path(path).ok()?;
    let allocator = oxc_allocator::Allocator::default();
    let parsed = Parser::new(&allocator, source, kind)
        .with_config(TokensParserConfig)
        .parse();
    if parsed.fatal_error || !parsed.diagnostics.is_empty() {
        return None;
    }
    let mut spans: Vec<Span> = parsed
        .program
        .comments
        .iter()
        .map(|c| {
            let (start, end) = (c.span.start as usize, c.span.end as usize);
            let text = &source[start..end];
            let read = !(text.starts_with("//") || text.starts_with("/*"))
                || ["///", "//#", "//!", "/*!"]
                    .iter()
                    .any(|p| text.starts_with(p))
                || JAVASCRIPT_DIRECTIVES.iter().any(|d| text.contains(d));
            Span {
                start,
                end,
                comment: !read,
            }
        })
        .collect();
    spans.extend(
        parsed
            .tokens
            .iter()
            .filter(|t| {
                matches!(
                    t.kind(),
                    Kind::Str
                        | Kind::NoSubstitutionTemplate
                        | Kind::TemplateHead
                        | Kind::TemplateMiddle
                        | Kind::TemplateTail
                        | Kind::JSXText
                )
            })
            .map(|t| Span {
                start: t.start() as usize,
                end: t.end() as usize,
                comment: false,
            }),
    );
    spans.sort_by_key(|s| s.start);
    // The two lists come from one parse and can't overlap; if they ever do,
    // the file isn't understood.
    spans
        .windows(2)
        .all(|w| w[0].end <= w[1].start)
        .then_some(spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripped(name: &str, source: &str) -> String {
        strip(Path::new(name), source.as_bytes())
            .unwrap_or_else(|| panic!("{name} didn't scan:\n{source}"))
    }

    #[track_caller]
    fn same(name: &str, a: &str, b: &str) {
        assert_eq!(stripped(name, a), stripped(name, b));
    }

    #[track_caller]
    fn differ(name: &str, a: &str, b: &str) {
        let of = |s: &str| {
            strip(Path::new(name), s.as_bytes()).unwrap_or_else(|| format!("as it is: {s}"))
        };
        assert_ne!(of(a), of(b));
    }

    #[test]
    fn comments_and_blank_lines_do_not_count() {
        same(
            "a.rs",
            "fn main() {\n    go(1);\n}\n",
            "// Top.\n\nfn main() { // here\n    /* a /* nested */ one */\n\n    go(/* one */ 1);   \n    // go(2);\n}\n// end",
        );
        same(
            "a.py",
            "def f(x):\n    return x\n",
            "# Top.\n\ndef f(x):  # here\n\n    # why\n    return x\n",
        );
        for name in ["a.js", "a.ts", "a.jsx", "a.tsx", "a.mjs", "a.cjs"] {
            same(
                name,
                "function f(x) {\n  return x;\n}\n",
                "/**\n * Top.\n */\nfunction f(x) { // here\n\n  /* why */\n  return x /* it */;\n}\n",
            );
        }
        // Line endings are blank space like any other.
        same(
            "a.rs",
            "let a = 1;\nlet b = 2;\n",
            "let a = 1;\r\n\r\nlet b = 2; // b\r\n",
        );
    }

    #[test]
    fn code_still_counts() {
        differ("a.rs", "let a = 1;", "let a = 2;");
        differ("a.py", "a = 1", "a = 2");
        differ("a.js", "a = 1", "a = 2");
        // Python's indentation is code.
        differ("a.py", "if a:\n    b()\n    c()\n", "if a:\n    b()\nc()\n");
        // Commenting a line out changes the program.
        differ("a.rs", "a();\nb();\n", "a();\n// b();\n");
        // A comment can be all that separates two tokens, or ends a statement.
        differ("a.rs", "let/**/a = 1;", "leta = 1;");
        differ(
            "a.js",
            "function f(a) { return /*\n*/ a }",
            "function f(a) { return a }",
        );
        // The blank line ends the statement.
        differ("a.py", "x = 1 \\\n\n+2\n", "x = 1 \\\n+2\n");
    }

    #[test]
    fn strings_are_not_comments() {
        differ("a.rs", r#"f("http://a");"#, r#"f("http://b");"#);
        differ("a.rs", r##"f(r#"" // a"#);"##, r##"f(r#"" // b"#);"##);
        differ("a.rs", r#"f('"', "// a", '"');"#, r#"f('"', "// b", '"');"#);
        differ("a.rs", r#"f('\'', "// a");"#, r#"f('\'', "// b");"#);
        differ("a.rs", "f(\"a\n\nb\");", "f(\"a\nb\");");
        differ("a.py", "x = '# a'", "x = '# b'");
        differ("a.py", "x = \"\"\"\n# a\n\"\"\"", "x = \"\"\"\n# b\n\"\"\"");
        differ("a.py", "x = \"\"\"a\n\nb\"\"\"", "x = \"\"\"a\nb\"\"\"");
        differ("a.js", "x = 'http://a'", "x = 'http://b'");
        differ("a.js", "x = `\n// a\n`", "x = `\n// b\n`");
        differ("a.js", "x = `a\n\n${1}\n\nb`", "x = `a\n${1}\nb`");
        differ("a.js", r"x = /[/]\/* a/", r"x = /[/]\/* b/");
        differ("a.tsx", "x = <p>http://a</p>", "x = <p>http://b</p>");
        differ("a.tsx", "x = <p>don't // a</p>", "x = <p>don't // b</p>");
    }

    #[test]
    fn a_lifetime_is_not_an_open_quote() {
        same(
            "a.rs",
            "fn f<'a>(x: &'a str) -> &'a str { x }",
            "fn f<'a>(x: &'a str) -> &'a str { x } // it's",
        );
        same("a.rs", "let r#type = r;", "let r#type = r; // \"");
    }

    #[test]
    fn f_strings_end_where_python_says() {
        // Quotes reused inside, since 3.12.
        differ("a.py", r##"x = f"{d["#"]} a""##, r##"x = f"{d["#"]} b""##);
        // A `#` or a quote in a format spec.
        differ("a.py", r#"x = f"{n:#x} a""#, r#"x = f"{n:#x} b""#);
        same("a.py", r#"x = f"{n:'>{w}}""#, r#"x = f"{n:'>{w}}"  # it's"#);
        same(
            "a.py",
            r#"x = f"{{ {n!r} \N{BULLET}""#,
            r#"x = f"{{ {n!r} \N{BULLET}" # n"#,
        );
    }

    #[test]
    fn comments_that_something_reads_count() {
        differ("a.rs", "/// Runs a.\nfn f() {}", "/// Runs b.\nfn f() {}");
        differ("a.rs", "//! a", "//! b");
        differ("a.rs", "/** a */ fn f() {}", "/** b */ fn f() {}");
        same("a.rs", "fn f() {}", "//// a rule ////\n/***/\nfn f() {}");
        differ("a.py", "x = f()", "x = f()  # type: ignore");
        differ("a.py", "x = f()", "#!/usr/bin/env python3\nx = f()");
        differ("a.py", "\"\"\"Doc a.\"\"\"", "\"\"\"Doc b.\"\"\"");
        differ("a.ts", "f();", "// @ts-ignore\nf();");
        differ(
            "a.js",
            "import('./a')",
            "import(/* webpackChunkName: \"a\" */ './a')",
        );
        differ("a.js", "f();", "/* eslint-disable */\nf();");
        differ("a.ts", "f();", "/// <reference types=\"node\" />\nf();");
    }

    #[test]
    fn what_does_not_scan_is_left_alone() {
        for (name, source) in [
            ("a.rs", "fn f() { \"open }"),
            ("a.rs", "/* open"),
            ("a.py", "x = 'open\n"),
            ("a.py", "x = '''open\n"),
            (
                "a.py",
                "# /// script\n# dependencies = [\"httpx\"]\n# ///\n",
            ),
            ("a.js", "function ("),
            ("a.txt", "# text"),
            ("Makefile", "# text"),
        ] {
            assert_eq!(strip(Path::new(name), source.as_bytes()), None, "{source}");
        }
        assert_eq!(strip(Path::new("a.rs"), &[b'/', b'/', 0xff]), None);
    }

    #[test]
    fn stripping_twice_changes_nothing_more() {
        // Over this crate's own sources: real code, and plenty of it.
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for file in crate::cache::list_matching(&src, &["**/*.rs".to_string()], &[]).unwrap() {
            let bytes = std::fs::read(src.join(&file.path)).unwrap();
            let path = Path::new(&file.path);
            let Some(once) = strip(path, &bytes) else {
                assert!(bytes.len() > MAX_BYTES, "{} didn't scan", file.path);
                continue;
            };
            let twice = strip(path, once.as_bytes());
            assert_eq!(twice.as_ref(), Some(&once), "{}", file.path);
        }
    }
}
