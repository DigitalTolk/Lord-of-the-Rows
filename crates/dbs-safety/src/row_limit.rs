//! The row count a statement asks for itself (`LIMIT n`), so the default result cap
//! does not cut off a query whose author already chose how many rows to read.

use dbs_core::Dialect;

use crate::lexer::{split_statements, TokKind, Token};

/// For each statement of `sql` (in [`split_statements`] order), the row count set by its own
/// outermost `LIMIT n`, `LIMIT offset, n` or `FETCH FIRST n ROWS`. Limits inside parentheses
/// (subqueries, CTEs) don't bound the result and are ignored.
pub fn explicit_row_limits(sql: &str, d: Dialect) -> Vec<Option<usize>> {
    split_statements(sql, d).iter().map(|s| statement_limit(&s.tokens, d)).collect()
}

fn statement_limit(tokens: &[Token], d: Dialect) -> Option<usize> {
    let number = |i: usize| tokens.get(i).filter(|t| t.kind == TokKind::Number).and_then(|t| t.text.parse::<usize>().ok());
    let mut depth = 0i32;
    let mut limit = None;
    for (i, t) in tokens.iter().enumerate() {
        match (&t.kind, t.text.as_str()) {
            (TokKind::Punct, "(") => depth += 1,
            (TokKind::Punct, ")") => depth -= 1,
            (TokKind::Word, "LIMIT") if depth == 0 => {
                // MySQL and SQLite also write `LIMIT offset, count`.
                let offset_form = d != Dialect::Postgres && tokens.get(i + 2).is_some_and(|t| t.text == ",");
                limit = number(if offset_form { i + 3 } else { i + 1 });
            }
            (TokKind::Word, "FETCH") if depth == 0 && tokens.get(i + 1).is_some_and(|t| t.is_kw("FIRST") || t.is_kw("NEXT")) => limit = number(i + 2),
            _ => {}
        }
    }
    limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_outermost_limit() {
        for (sql, d, want) in [
            ("select * from t limit 12000", Dialect::MySql, Some(12_000)),
            ("SELECT * FROM t LIMIT 12000 OFFSET 50;", Dialect::Postgres, Some(12_000)),
            ("SELECT * FROM t LIMIT 50, 12000", Dialect::MySql, Some(12_000)),
            ("SELECT * FROM t LIMIT 50, 12000", Dialect::Sqlite, Some(12_000)),
            ("SELECT * FROM t OFFSET 5 FETCH FIRST 12000 ROWS ONLY", Dialect::Postgres, Some(12_000)),
            ("(SELECT 1) UNION (SELECT 2) LIMIT 12000", Dialect::Postgres, Some(12_000)),
        ] {
            assert_eq!(explicit_row_limits(sql, d), vec![want], "{sql}");
        }
    }

    #[test]
    fn each_statement_has_its_own_limit() {
        let sql = "SELECT * FROM a LIMIT 12000; SELECT * FROM b; SELECT * FROM c LIMIT 5";
        assert_eq!(explicit_row_limits(sql, Dialect::MySql), vec![Some(12_000), None, Some(5)]);
    }

    #[test]
    fn ignores_limits_that_do_not_bound_the_result() {
        for sql in [
            "SELECT * FROM t",
            "SELECT * FROM (SELECT * FROM t LIMIT 12000) x",
            "WITH x AS (SELECT * FROM t LIMIT 12000) SELECT * FROM x, y",
            "SELECT 'LIMIT 12000' -- LIMIT 12000",
            "SELECT * FROM t LIMIT ALL",
            "SELECT * FROM t LIMIT $1",
            "SELECT * FROM t LIMIT 99999999999999999999999999",
            "SELECT * FROM t LIMIT",
        ] {
            assert_eq!(explicit_row_limits(sql, Dialect::Postgres), vec![None], "{sql}");
        }
    }
}
