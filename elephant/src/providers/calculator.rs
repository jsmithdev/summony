//! Calculator provider (C5): evaluates math expressions with `meval`;
//! Enter copies the result to the clipboard. Garbage input never panics.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::item::{Action, Item};
use crate::provider::{BoxFuture, Provider, Speed};
use crate::query::Query;

/// Provider id (C9 prefix routing, config).
pub const ID: &str = "calculator";

/// Calculator provider (C5).
#[derive(Debug, Clone, Copy, Default)]
pub struct CalculatorProvider;

impl CalculatorProvider {
    /// Build the provider.
    pub fn new() -> Arc<Self> {
        Arc::new(Self)
    }
}

impl Provider for CalculatorProvider {
    fn id(&self) -> &str {
        ID
    }

    fn speed(&self) -> Speed {
        Speed::Fast
    }

    fn search<'a>(
        &'a self,
        query: &'a Query,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<Item>> {
        Box::pin(async move {
            let Some(value) = evaluate(&query.text) else {
                return Vec::new();
            };
            vec![item(query.text.trim(), value)]
        })
    }
}

/// Evaluate `expr` as a math expression (C5).
///
/// `None` for anything that is not a well-formed expression yielding a
/// finite number — garbage never panics.
pub fn evaluate(expr: &str) -> Option<f64> {
    let expr = expr.trim();
    if expr.is_empty() || !expr.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let value = meval::eval_str(expr).ok()?;
    value.is_finite().then_some(value)
}

/// Format a result: whole numbers as integers while they fit, otherwise
/// the default `f64` representation.
pub fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        (value as i64).to_string()
    } else {
        value.to_string()
    }
}

fn item(expr: &str, value: f64) -> Item {
    let result = format_number(value);
    let mut item = Item::new(
        format!("calc:{expr}"),
        format!("{expr} = {result}"),
        Action::CopyText(result),
    );
    item.score = 100.0;
    item.provider = ID.to_string();
    item
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::BlockOnExt;

    fn query(text: &str) -> Query {
        Query::parse(text, &crate::query::PrefixMap::default_walker())
    }

    #[test]
    fn evaluates_basic_math() {
        assert_eq!(evaluate("2+2"), Some(4.0));
        assert_eq!(evaluate("2 * (3 + 4)"), Some(14.0));
        assert_eq!(evaluate("10 / 4"), Some(2.5));
        assert_eq!(evaluate(" 7 - 3 "), Some(4.0));
        assert_eq!(evaluate("2^10"), Some(1024.0));
    }

    #[test]
    fn garbage_never_panics() {
        assert_eq!(evaluate(""), None);
        assert_eq!(evaluate("   "), None);
        assert_eq!(evaluate("hello"), None);
        assert_eq!(evaluate("2 +"), None);
        assert_eq!(evaluate("1/0"), None); // non-finite
        assert_eq!(evaluate("pi"), None); // no digits — not a calc query
    }

    #[test]
    fn formats_whole_numbers_as_integers() {
        assert_eq!(format_number(4.0), "4");
        assert_eq!(format_number(-12.0), "-12");
        assert_eq!(format_number(2.5), "2.5");
        // Beyond the i64-exact threshold: Rust's default f64 representation.
        assert_eq!(format_number(1e16), "10000000000000000");
    }

    #[test]
    fn provider_yields_copy_item() {
        let provider = CalculatorProvider::new();
        let items = provider
            .search(&query("=2+2"), CancellationToken::new())
            .block_on();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "2+2 = 4");
        assert!(matches!(&items[0].action, Action::CopyText(t) if t == "4"));
        assert_eq!(items[0].provider, ID);
        assert_eq!(items[0].id, "calc:2+2");
    }

    #[test]
    fn provider_ignores_non_math() {
        let provider = CalculatorProvider::new();
        assert!(
            provider
                .search(&query("=hello"), CancellationToken::new())
                .block_on()
                .is_empty()
        );
    }
}
