//! Companion binaries resolve at run time: compile-time `CARGO_BIN_EXE_*`
//! paths name the build machine and break in relocated nextest archives.
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};

const PREFIX: &str = "CARGO_BIN_EXE_";

pub(crate) fn check(root: &Path, sources: &[PathBuf]) -> Result<bool, String> {
    let mut violations = 0;
    for source in sources {
        let contents = fs::read_to_string(source)
            .map_err(|error| format!("cannot read {}: {error}", source.display()))?;
        if !contents.contains(PREFIX) {
            continue;
        }
        let relative = source.strip_prefix(root).unwrap_or(source);
        let lines = compile_time_binary_paths(&contents)
            .map_err(|error| format!("invalid Rust tokens in {}: {error}", source.display()))?;
        for line in lines {
            eprintln!(
                "ERROR {}:{line}: use butler_e2e::e2e::binary::fixture_binary(...) (env!(CARGO_BIN_EXE_*) breaks in relocated nextest archives)",
                relative.to_string_lossy().replace('\\', "/")
            );
            violations += 1;
        }
    }
    println!("BIN-EXE compile-time-binary-paths={violations}");
    Ok(violations > 0)
}

/// Lines of `env!`/`option_env!` calls, at any nesting depth, whose variable
/// name starts with [`PREFIX`]. Comments and doc text never match.
pub(crate) fn compile_time_binary_paths(source: &str) -> Result<Vec<usize>, proc_macro2::LexError> {
    let mut lines = Vec::new();
    scan(source.parse::<TokenStream>()?, &mut lines);
    Ok(lines)
}

fn scan(tokens: TokenStream, lines: &mut Vec<usize>) {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Group(group) => scan(group.stream(), lines),
            TokenTree::Ident(name) if name == "env" || name == "option_env" => {
                if let [TokenTree::Punct(bang), TokenTree::Group(arguments), ..] =
                    &tokens[index + 1..]
                    && bang.as_char() == '!'
                    && let Some(line) = binary_name_line(arguments.stream())
                {
                    lines.push(line);
                }
            }
            _ => {}
        }
    }
}

fn binary_name_line(arguments: TokenStream) -> Option<usize> {
    let Some(TokenTree::Literal(literal)) = arguments.into_iter().next() else {
        return None;
    };
    let line = literal.span().start().line;
    let name = syn::parse2::<syn::LitStr>(TokenStream::from(TokenTree::Literal(literal))).ok()?;
    name.value().starts_with(PREFIX).then_some(line)
}
