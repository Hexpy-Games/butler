//! A small reader of GraphQL query documents.

use std::collections::HashMap;

use serde_json::Value;

/// An argument value as written.
pub(crate) enum Input {
    Variable(String),
    Literal(Value),
    List(Vec<Input>),
    Object(Vec<(String, Input)>),
}

pub(crate) enum Selection {
    Field {
        alias: String,
        name: String,
        arguments: Vec<(String, Input)>,
        selections: Vec<Selection>,
    },
    Spread(String),
    Inline {
        on: Option<String>,
        selections: Vec<Selection>,
    },
}

pub(crate) struct Fragment {
    pub(crate) on: String,
    pub(crate) selections: Vec<Selection>,
}

#[derive(Default)]
pub(crate) struct Document {
    /// Declared variables and whether each must be given.
    pub(crate) variables: Vec<(String, bool)>,
    pub(crate) selections: Vec<Selection>,
    pub(crate) fragments: HashMap<String, Fragment>,
}

#[derive(Debug, PartialEq)]
enum Token {
    Name(String),
    Number(String),
    Text(String),
    Punct(char),
    Spread,
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut chars = text.chars().peekable();
    let mut out = Vec::new();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() || c == ',' => {}
            '#' => while chars.next().is_some_and(|c| c != '\n') {},
            '{' | '}' | '(' | ')' | '[' | ']' | ':' | '!' | '$' | '=' => out.push(Token::Punct(c)),
            '.' => {
                if chars.next() != Some('.') || chars.next() != Some('.') {
                    return Err("expected ...".to_owned());
                }
                out.push(Token::Spread);
            }
            '"' => {
                let mut raw = String::from('"');
                loop {
                    let c = chars.next().ok_or("unterminated string")?;
                    raw.push(c);
                    match c {
                        '"' => break,
                        '\\' => raw.push(chars.next().ok_or("unterminated string")?),
                        _ => {}
                    }
                }
                let text = serde_json::from_str(&raw).map_err(|error| error.to_string())?;
                out.push(Token::Text(text));
            }
            c if c.is_ascii_alphanumeric() || c == '_' || c == '-' => {
                let mut word = String::from(c);
                while let Some(next) =
                    chars.next_if(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                {
                    word.push(next);
                }
                out.push(if c.is_ascii_digit() || c == '-' {
                    Token::Number(word)
                } else {
                    Token::Name(word)
                });
            }
            other => return Err(format!("unexpected {other:?}")),
        }
    }
    Ok(out)
}

struct Parser {
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
}

impl Parser {
    fn eat(&mut self, c: char) -> bool {
        self.tokens.next_if_eq(&Token::Punct(c)).is_some()
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(format!("expected {c:?}, got {:?}", self.tokens.peek()))
        }
    }

    fn name(&mut self) -> Result<String, String> {
        match self.tokens.next() {
            Some(Token::Name(name)) => Ok(name),
            other => Err(format!("expected a name, got {other:?}")),
        }
    }

    fn document(&mut self) -> Result<Document, String> {
        let mut document = Document::default();
        let mut operations = 0;
        while let Some(token) = self.tokens.peek() {
            if *token == Token::Punct('{') {
                document.selections = self.selections()?;
                operations += 1;
                continue;
            }
            match self.name()?.as_str() {
                "query" => {
                    if matches!(self.tokens.peek(), Some(Token::Name(_))) {
                        self.name()?;
                    }
                    if self.eat('(') {
                        while !self.eat(')') {
                            document.variables.push(self.variable()?);
                        }
                    }
                    document.selections = self.selections()?;
                    operations += 1;
                }
                "fragment" => {
                    let name = self.name()?;
                    if self.name()? != "on" {
                        return Err("expected on".to_owned());
                    }
                    let on = self.name()?;
                    let selections = self.selections()?;
                    let fragment = Fragment { on, selections };
                    if document.fragments.insert(name, fragment).is_some() {
                        return Err("fragment defined twice".to_owned());
                    }
                }
                other => return Err(format!("unsupported definition {other}")),
            }
        }
        if operations == 1 {
            Ok(document)
        } else {
            Err("expected one query".to_owned())
        }
    }

    fn variable(&mut self) -> Result<(String, bool), String> {
        self.expect('$')?;
        let name = self.name()?;
        self.expect(':')?;
        let required = self.kind()?;
        let default = self.eat('=');
        if default {
            self.input()?;
        }
        Ok((name, required && !default))
    }

    /// Reads a type; whether it is non-null.
    fn kind(&mut self) -> Result<bool, String> {
        if self.eat('[') {
            self.kind()?;
            self.expect(']')?;
        } else {
            self.name()?;
        }
        Ok(self.eat('!'))
    }

    fn input(&mut self) -> Result<Input, String> {
        if self.eat('$') {
            return Ok(Input::Variable(self.name()?));
        }
        if self.eat('[') {
            let mut items = Vec::new();
            while !self.eat(']') {
                items.push(self.input()?);
            }
            return Ok(Input::List(items));
        }
        if self.eat('{') {
            let mut fields = Vec::new();
            while !self.eat('}') {
                let name = self.name()?;
                self.expect(':')?;
                fields.push((name, self.input()?));
            }
            return Ok(Input::Object(fields));
        }
        Ok(Input::Literal(match self.tokens.next() {
            Some(Token::Text(text)) => Value::String(text),
            Some(Token::Number(number)) => {
                serde_json::from_str(&number).map_err(|error| error.to_string())?
            }
            Some(Token::Name(word)) => match word.as_str() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                "null" => Value::Null,
                _ => Value::String(word),
            },
            other => return Err(format!("expected a value, got {other:?}")),
        }))
    }

    fn selections(&mut self) -> Result<Vec<Selection>, String> {
        self.expect('{')?;
        let mut out = Vec::new();
        while !self.eat('}') {
            out.push(self.selection()?);
        }
        if out.is_empty() {
            return Err("empty selection set".to_owned());
        }
        Ok(out)
    }

    fn selection(&mut self) -> Result<Selection, String> {
        if self.tokens.next_if_eq(&Token::Spread).is_some() {
            if self.tokens.peek() == Some(&Token::Punct('{')) {
                let selections = self.selections()?;
                return Ok(Selection::Inline {
                    on: None,
                    selections,
                });
            }
            let name = self.name()?;
            if name != "on" {
                return Ok(Selection::Spread(name));
            }
            let on = Some(self.name()?);
            let selections = self.selections()?;
            return Ok(Selection::Inline { on, selections });
        }
        let alias = self.name()?;
        let name = if self.eat(':') {
            self.name()?
        } else {
            alias.clone()
        };
        let mut arguments = Vec::new();
        if self.eat('(') {
            while !self.eat(')') {
                let argument = self.name()?;
                self.expect(':')?;
                arguments.push((argument, self.input()?));
            }
        }
        let selections = if self.tokens.peek() == Some(&Token::Punct('{')) {
            self.selections()?
        } else {
            Vec::new()
        };
        Ok(Selection::Field {
            alias,
            name,
            arguments,
            selections,
        })
    }
}

pub(crate) fn parse(text: &str) -> Result<Document, String> {
    let mut parser = Parser {
        tokens: tokens(text)?.into_iter().peekable(),
    };
    parser.document()
}
