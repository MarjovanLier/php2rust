//! The files of a Laravel app that the tool reads and never converts (P2R-701 to P2R-703):
//! `bootstrap/app.php`, the config files and `public/index.php`. Each is matched by its
//! tokens, without comments and whitespace, against one closed form; the first token
//! outside it is the problem.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use mago_database::file::File;
use mago_syntax::lexer::Lexer;
use mago_syntax::settings::LexerSettings;
use mago_syntax_core::input::Input;

use crate::problem::{self, Origin, Problem};

/// One read file: the path its problems print, its path in the app, and its bytes.
pub struct ReadFile {
    pub shown: String,
    pub name: String,
    pub source: Vec<u8>,
}

/// The problem lines of the read files, in the order given; empty when every file is in
/// its form.
pub fn read(files: Vec<ReadFile>) -> String {
    let mut text = String::new();
    for file in files {
        let reader: fn(&mut Cursor<'_>) -> Result<(), usize> = match file.name.as_str() {
            "bootstrap/app.php" => bootstrap,
            "public/index.php" => index,
            _ => config,
        };
        let message = match file.name.as_str() {
            "bootstrap/app.php" => {
                "this is outside the form of bootstrap/app.php that the tool reads (P2R-701)"
            }
            "public/index.php" => {
                "this is outside the form of public/index.php that the tool reads (P2R-703)"
            }
            _ => "a config file is read only as an array of literals and env() calls (P2R-702)",
        };
        let parsed = File::ephemeral(Cow::Owned(file.name.into_bytes()), Cow::Owned(file.source));
        let tokens = tokens(&parsed);
        let mut cursor = Cursor {
            tokens: &tokens,
            at: 0,
        };
        if let Err(at) = reader(&mut cursor) {
            let (start, end) = tokens
                .get(at)
                .map_or((parsed.size, parsed.size), |token| (token.start, token.end));
            let problem = Problem {
                file: parsed.id,
                start,
                end,
                origin: Origin::Tool,
                message: message.to_owned(),
            };
            text.push_str(&problem::render_files(
                &[(file.shown.as_str(), &parsed)],
                vec![problem],
            ));
        }
    }
    text
}

struct Token {
    text: String,
    start: u32,
    end: u32,
}

/// The tokens of `file` without comments and whitespace; lexing stops at the first error,
/// which leaves the rest of the file outside every form.
fn tokens(file: &File) -> Vec<Token> {
    let mut lexer = Lexer::new(
        Input::new(file.id, &file.contents),
        LexerSettings::default(),
    );
    let mut found = Vec::new();
    while let Some(Ok(token)) = lexer.advance() {
        if token.kind.is_trivia() {
            continue;
        }
        let start = token.start.offset;
        found.push(Token {
            text: String::from_utf8_lossy(token.value).into_owned(),
            start,
            end: start + u32::try_from(token.value.len()).unwrap_or(0),
        });
    }
    found
}

/// A walk through the tokens; an error is the index of the token that is out of form,
/// or the end of the tokens.
struct Cursor<'t> {
    tokens: &'t [Token],
    at: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.at).map(|token| token.text.as_str())
    }

    /// The next token is `text`, a keyword or name in any letter case.
    fn eat(&mut self, text: &str) -> bool {
        let found = self
            .peek()
            .is_some_and(|token| token.eq_ignore_ascii_case(text));
        if found {
            self.at += 1;
        }
        found
    }

    fn expect(&mut self, text: &str) -> Result<(), usize> {
        if self.eat(text) { Ok(()) } else { Err(self.at) }
    }

    /// Each token of `texts`, split by spaces, in order.
    fn expect_all(&mut self, texts: &str) -> Result<(), usize> {
        texts.split(' ').try_for_each(|text| self.expect(text))
    }

    /// `)` or `]` after an optional trailing comma.
    fn close(&mut self, close: &str) -> Result<(), usize> {
        self.eat(",");
        self.expect(close)
    }

    fn variable(&mut self) -> Result<String, usize> {
        match self.peek() {
            Some(token) if token.starts_with('$') && token.len() > 1 => {
                let name = token.to_owned();
                self.at += 1;
                Ok(name)
            }
            _ => Err(self.at),
        }
    }

    /// A class name, resolved through the `use` statements: lower case, without a leading
    /// backslash.
    fn class(&mut self, uses: &HashMap<String, String>) -> Result<String, usize> {
        let Some(token) = self.peek() else {
            return Err(self.at);
        };
        let named = token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'\\');
        if !named || token.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(self.at);
        }
        let lower = token.to_ascii_lowercase();
        let resolved = match lower.strip_prefix('\\') {
            Some(full) => full.to_owned(),
            None => uses.get(&lower).cloned().unwrap_or(lower),
        };
        self.at += 1;
        Ok(resolved)
    }

    fn end(&self) -> Result<(), usize> {
        if self.at == self.tokens.len() {
            Ok(())
        } else {
            Err(self.at)
        }
    }

    /// The opening tag, an optional `declare(strict_types=1);`, and, when `uses` is set,
    /// `use` statements of one name each without an alias: the short names they bring in.
    fn preamble(&mut self, uses: bool) -> Result<HashMap<String, String>, usize> {
        self.expect("<?php")?;
        if self.eat("declare") {
            self.expect_all("( strict_types = 1 ) ;")?;
        }
        let mut names = HashMap::new();
        while uses && self.eat("use") {
            let at = self.at;
            let full = self.class(&HashMap::new())?;
            let short = full.rsplit('\\').next().unwrap_or_default().to_owned();
            if names.insert(short, full).is_some() {
                return Err(at);
            }
            self.expect(";")?;
        }
        Ok(names)
    }
}

/// `bootstrap/app.php` in the form of P2R-701.
fn bootstrap(cursor: &mut Cursor<'_>) -> Result<(), usize> {
    let uses = cursor.preamble(true)?;
    let named = |cursor: &mut Cursor<'_>, full: &str| {
        let at = cursor.at;
        if cursor.class(&uses)? == full {
            Ok(())
        } else {
            Err(at)
        }
    };
    cursor.expect("return")?;
    named(cursor, "illuminate\\foundation\\application")?;
    cursor.expect_all(":: configure ( basePath : dirname ( __DIR__ )")?;
    cursor.close(")")?;
    cursor.expect_all("-> withRouting ( api : __DIR__ . '/../routes/api.php'")?;
    cursor.close(")")?;
    cursor.expect("->")?;
    if cursor.eat("withMiddleware") {
        cursor.expect_all("( function (")?;
        named(cursor, "illuminate\\foundation\\configuration\\middleware")?;
        let middleware = cursor.variable()?;
        cursor.expect_all(") : void {")?;
        expect_variable(cursor, &middleware)?;
        cursor.expect_all("-> api ( append : [")?;
        loop {
            cursor.class(&uses)?;
            cursor.expect_all(":: class")?;
            if !cursor.eat(",") || cursor.peek() == Some("]") {
                break;
            }
        }
        cursor.expect("]")?;
        cursor.close(")")?;
        cursor.expect_all("; }")?;
        cursor.close(")")?;
        cursor.expect("->")?;
    }
    cursor.expect_all("withExceptions ( function (")?;
    named(cursor, "illuminate\\foundation\\configuration\\exceptions")?;
    let exceptions = cursor.variable()?;
    cursor.expect_all(") : void {")?;
    expect_variable(cursor, &exceptions)?;
    cursor.expect_all("-> shouldRenderJsonWhen ( static fn ( ) : bool => true")?;
    cursor.close(")")?;
    cursor.expect_all("; }")?;
    cursor.close(")")?;
    cursor.expect_all("-> create ( ) ;")?;
    cursor.end()
}

/// The variable `name` again, which PHP compares by its exact letters.
fn expect_variable(cursor: &mut Cursor<'_>, name: &str) -> Result<(), usize> {
    let at = cursor.at;
    if cursor.variable()? == name {
        Ok(())
    } else {
        Err(at)
    }
}

/// `public/index.php` in the form of P2R-703.
fn index(cursor: &mut Cursor<'_>) -> Result<(), usize> {
    let uses = cursor.preamble(true)?;
    cursor.expect_all("define ( 'LARAVEL_START' , microtime ( true )")?;
    cursor.close(")")?;
    cursor.expect_all("; require __DIR__ . '/../vendor/autoload.php' ;")?;
    let app = cursor.variable()?;
    cursor.expect_all("= require_once __DIR__ . '/../bootstrap/app.php' ;")?;
    expect_variable(cursor, &app)?;
    cursor.expect_all("-> handleRequest (")?;
    let at = cursor.at;
    if cursor.class(&uses)? != "illuminate\\http\\request" {
        return Err(at);
    }
    cursor.expect_all(":: capture ( )")?;
    cursor.close(")")?;
    cursor.expect(";")?;
    cursor.end()
}

/// A config file in the form of P2R-702.
fn config(cursor: &mut Cursor<'_>) -> Result<(), usize> {
    cursor.preamble(false)?;
    cursor.expect_all("return [")?;
    let mut keys = BTreeSet::new();
    while cursor.peek() != Some("]") {
        let at = cursor.at;
        let key = single_quoted(cursor)?;
        if !keys.insert(key) {
            return Err(at);
        }
        cursor.expect("=>")?;
        if cursor.eat("env") {
            cursor.expect("(")?;
            single_quoted(cursor)?;
            if cursor.eat(",") && cursor.peek() != Some(")") {
                literal(cursor)?;
            }
            cursor.close(")")?;
        } else {
            literal(cursor)?;
        }
        if !cursor.eat(",") {
            break;
        }
    }
    cursor.expect_all("] ;")?;
    cursor.end()
}

/// A single-quoted string without a backslash: its text.
fn single_quoted(cursor: &mut Cursor<'_>) -> Result<String, usize> {
    match cursor.peek() {
        Some(token)
            if token.len() >= 2
                && token.starts_with('\'')
                && token.ends_with('\'')
                && !token.contains('\\') =>
        {
            let text = token[1..token.len() - 1].to_owned();
            cursor.at += 1;
            Ok(text)
        }
        _ => Err(cursor.at),
    }
}

/// A string, a decimal integer, `true`, `false` or `null`.
fn literal(cursor: &mut Cursor<'_>) -> Result<(), usize> {
    if single_quoted(cursor).is_ok()
        || cursor.eat("true")
        || cursor.eat("false")
        || cursor.eat("null")
    {
        return Ok(());
    }
    match cursor.peek() {
        Some(token)
            if token.bytes().all(|byte| byte.is_ascii_digit())
                && (token == "0" || !token.starts_with('0')) =>
        {
            cursor.at += 1;
            Ok(())
        }
        _ => Err(cursor.at),
    }
}
