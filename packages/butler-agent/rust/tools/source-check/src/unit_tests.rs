//! Butler has no unit tests (owner decision 2026-12-22): tests live only in crates/butler-e2e.

use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Span, TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

pub(crate) fn check(root: &Path, sources: &[PathBuf]) -> Result<bool, String> {
    let mut violations = 0;
    for source in sources {
        let relative = source.strip_prefix(root).unwrap_or(source);
        let (package, file) = crate::function_length::split_package(relative);
        if package.as_os_str().is_empty() || package == Path::new("crates/butler-e2e") {
            continue;
        }
        let path = crate::display_path(relative);
        if file.starts_with("tests/") {
            eprintln!("UNIT-TEST ERROR {path} integration test file outside crates/butler-e2e");
            violations += 1;
        }
        let contents =
            fs::read_to_string(source).map_err(|error| format!("cannot read {path}: {error}"))?;
        let parsed = syn::parse_file(&contents)
            .map_err(|error| format!("invalid Rust syntax in {path}: {error}"))?;
        Visitor {
            path: &path,
            violations: &mut violations,
        }
        .visit_file(&parsed);
    }
    println!("UNIT-TESTS violations={violations}");
    Ok(violations > 0)
}

struct Visitor<'a> {
    path: &'a str,
    violations: &'a mut usize,
}

impl Visitor<'_> {
    fn report(&mut self, span: Span, what: &str) {
        eprintln!("UNIT-TEST ERROR {}:{} {what}", self.path, span.start().line);
        *self.violations += 1;
    }
    fn function(&mut self, attributes: &[syn::Attribute], span: Span) {
        if crate::modules::test_function(attributes) {
            self.report(span, "test function");
        }
    }
}

impl<'ast> Visit<'ast> for Visitor<'_> {
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.function(&item.attrs, item.sig.span());
        visit::visit_item_fn(self, item);
    }
    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.function(&item.attrs, item.sig.span());
        visit::visit_impl_item_fn(self, item);
    }
    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        self.function(&item.attrs, item.sig.span());
        visit::visit_trait_item_fn(self, item);
    }
    fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
        if let syn::Meta::List(list) = &attribute.meta
            && (list.path.is_ident("cfg") || list.path.is_ident("cfg_attr"))
            && contains_test(list.tokens.clone())
        {
            self.report(attribute.span(), "test configuration attribute");
        }
    }
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac.path.is_ident("cfg") && contains_test(mac.tokens.clone()) {
            self.report(mac.span(), "test configuration macro");
        }
    }
}

fn contains_test(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == "test",
        TokenTree::Group(group) => contains_test(group.stream()),
        _ => false,
    })
}
