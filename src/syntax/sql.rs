//! One byte-aligned pass for the document, Compare and bounded viewports.
//! No per-token allocations or grammar compilation on first use.
use super::NORMAL;

fn identifier(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 128
}

fn word(bytes: &[u8], call: bool) -> u8 {
    if bytes.len() > 20 || !bytes.is_ascii() {
        return if call { b'E' } else { NORMAL };
    }
    let mut buf = [0u8; 20];
    let key = &mut buf[..bytes.len()];
    key.copy_from_slice(bytes);
    key.make_ascii_uppercase();
    match &*key {
        b"SELECT" | b"FROM" | b"JOIN" | b"LEFT" | b"RIGHT" | b"OUTER" | b"INNER" | b"WHERE"
        | b"ORDER" | b"GROUP" | b"BY" | b"HAVING" | b"DISTINCT" | b"AS" | b"AND" | b"OR"
        | b"ON" | b"WITH" | b"NOT" | b"IN" | b"IS" | b"LIKE" | b"CASE" | b"WHEN" | b"THEN"
        | b"ELSE" | b"END" | b"ASC" | b"DESC" | b"UNION" | b"ALL" | b"LIMIT" | b"OFFSET"
        | b"INSERT" | b"INTO" | b"VALUES" | b"UPDATE" | b"DELETE" | b"SET" | b"TABLE"
        | b"CREATE" | b"ALTER" | b"DROP" | b"ADD" | b"RENAME" | b"TRUNCATE" | b"REPLACE"
        | b"UNIQUE" | b"PRIMARY" | b"KEY" | b"FOREIGN" | b"REFERENCES" | b"DEFAULT" | b"CHECK"
        | b"CONSTRAINT" | b"SCHEMA" | b"DATABASE" | b"INDEX" | b"COLUMN" | b"CASCADE" | b"VIEW"
        | b"TRIGGER" | b"TEMP" | b"TEMPORARY" | b"MATERIALIZED" | b"RECURSIVE" | b"FULL"
        | b"CROSS" | b"NATURAL" | b"LATERAL" | b"USING" | b"EXCEPT" | b"INTERSECT" | b"EXISTS"
        | b"ANY" | b"BETWEEN" | b"ILIKE" | b"ESCAPE" | b"MERGE" | b"MATCHED" | b"OVER"
        | b"PARTITION" | b"WINDOW" | b"ROWS" | b"RANGE" | b"PRECEDING" | b"FOLLOWING"
        | b"UNBOUNDED" | b"FILTER" | b"NULLS" | b"FIRST" | b"LAST" | b"FETCH" | b"NEXT"
        | b"ONLY" | b"TOP" | b"GRANT" | b"REVOKE" | b"TO" | b"LOCK" | b"CONFLICT" | b"DO"
        | b"NOTHING" | b"BEGIN" | b"TRANSACTION" | b"COMMIT" | b"ROLLBACK" | b"SAVEPOINT"
        | b"FUNCTION" | b"PROCEDURE" | b"PACKAGE" | b"BODY" | b"RETURN" | b"RETURNS"
        | b"RETURNING" | b"DECLARE" | b"CURSOR" | b"OPEN" | b"CLOSE" | b"CALL" | b"EXECUTE"
        | b"IMMEDIATE" | b"FOR" | b"LOOP" | b"IF" | b"ELSIF" | b"WHILE" | b"EXIT" | b"RAISE"
        | b"EXCEPTION" | b"OTHERS" | b"EXPLAIN" | b"ANALYZE" | b"SHOW" | b"USE" | b"CAST" => b'B',
        b"INT" | b"SMALLINT" | b"INTEGER" | b"BIGINT" | b"TINYINT" | b"SERIAL" | b"BIGSERIAL"
        | b"DECIMAL" | b"NUMERIC" | b"NUMBER" | b"FLOAT" | b"DOUBLE" | b"REAL" | b"PRECISION"
        | b"TEXT" | b"VARCHAR" | b"NVARCHAR" | b"VARCHAR2" | b"CHAR" | b"CHARACTER"
        | b"VARYING" | b"DATE" | b"TIME" | b"TIMESTAMP" | b"TIMESTAMPTZ" | b"DATETIME"
        | b"INTERVAL" | b"BOOLEAN" | b"BOOL" | b"BIT" | b"BYTEA" | b"BLOB" | b"CLOB" | b"UUID"
        | b"JSON" | b"JSONB" | b"ARRAY" | b"XML" => b'E',
        b"TRUE" | b"FALSE" | b"NULL" | b"CURRENT_DATE" | b"CURRENT_TIME" | b"CURRENT_TIMESTAMP"
        | b"SYSDATE" => b'F',
        _ if call => b'E',
        _ => NORMAL,
    }
}

// Start just beyond the opening delimiter. A doubled delimiter is data.
fn quoted(bytes: &[u8], mut i: usize, end: u8) -> usize {
    while let Some(&c) = bytes.get(i) {
        i += 1;
        if c == end {
            if bytes.get(i) != Some(&end) {
                break;
            }
            i += 1;
        } else if c == b'\\'
            && end != b']'
            && matches!(bytes.get(i), Some(&b) if b == end || b == b'\\')
        {
            i += 1;
        }
    }
    i
}

fn block(bytes: &[u8], mut i: usize) -> usize {
    let mut depth = 1;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"*/") {
            depth -= 1;
            i += 2;
            if depth == 0 {
                break;
            }
        } else if bytes[i..].starts_with(b"/*") {
            depth += 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    i
}

// A valid dollar quote consumes through the closing tag or the remaining
// input. Never search the rest of the file once per positional parameter.
fn dollar(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    if bytes.get(i)?.is_ascii_digit() {
        return None;
    }
    while identifier(*bytes.get(i)?) {
        i += 1;
    }
    if bytes[i] != b'$' {
        return None;
    }
    let tag = &bytes[start..=i];
    i += 1;
    Some(memchr::memmem::find(&bytes[i..], tag).map_or(bytes.len(), |n| i + n + tag.len()))
}

// Oracle alternative quoting, including paired delimiters in PL/SQL.
fn alternative_quote(bytes: &[u8], start: usize) -> usize {
    let end = match bytes[start] {
        b'[' => b']',
        b'{' => b'}',
        b'(' => b')',
        b'<' => b'>',
        other => other,
    };
    let body = start + 1;
    memchr::memmem::find(&bytes[body..], &[end, b'\'']).map_or(bytes.len(), |n| body + n + 2)
}

fn number(bytes: &[u8], mut i: usize) -> usize {
    if matches!(&bytes[i..], [b'0', b'x' | b'X', c, ..] if c.is_ascii_hexdigit()) {
        i += 2;
        while bytes.get(i).is_some_and(u8::is_ascii_hexdigit) {
            i += 1;
        }
        return i;
    }
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    if bytes.get(i) == Some(&b'.') && bytes.get(i + 1) != Some(&b'.') {
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let exponent = i + 1 + usize::from(matches!(bytes.get(i + 1), Some(b'+' | b'-')));
        if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
            i = exponent + 1;
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
    }
    i
}

pub(super) fn paint(text: &str, styles: &mut [u8]) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let first = b[i];
        i += 1;
        let next = b.get(i).copied();
        let style = match first {
            b'/' if next == Some(b'*') => {
                i = block(b, i + 1);
                b'D'
            }
            // Keep SQL Server #temp tables and PostgreSQL #> operators intact.
            b'-' | b'#'
                if (first == b'-' && next == Some(b'-'))
                    || (first == b'#' && next.is_none_or(|c| c.is_ascii_whitespace())) =>
            {
                i += memchr::memchr2(b'\r', b'\n', &b[i..]).unwrap_or(b.len() - i);
                b'D'
            }
            b'\'' | b'"' | 96 => {
                i = quoted(b, i, first);
                b'C'
            }
            b'[' if start == 0 || !identifier(b[start - 1]) => {
                i = quoted(b, i, b']');
                b'C'
            }
            b'q' | b'Q'
                if next == Some(b'\'') && b.get(i + 1).is_some_and(u8::is_ascii_punctuation) =>
            {
                i = alternative_quote(b, i + 1);
                b'C'
            }
            b'$' => {
                if let Some(end) = dollar(b, start) {
                    i = end;
                    b'C'
                } else {
                    while b.get(i).is_some_and(|&c| identifier(c)) {
                        i += 1;
                    }
                    b'G'
                }
            }
            b':' if next == Some(b':') => {
                i += 1;
                continue;
            }
            b':' | b'@' | b'#' if next.is_some_and(identifier) => {
                while b.get(i).is_some_and(|&c| identifier(c)) {
                    i += 1;
                }
                b'G'
            }
            b'?' => b'G',
            b'0'..=b'9' | b'.' if first != b'.' || next.is_some_and(|c| c.is_ascii_digit()) => {
                i = number(b, start);
                b'F'
            }
            _ if identifier(first) => {
                while b.get(i).is_some_and(|&c| identifier(c) || c == b'$') {
                    i += 1;
                }
                let call = b[i..].iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'(');
                if start > 0 && b[start - 1] == b'.' {
                    if call { b'E' } else { NORMAL }
                } else {
                    word(&b[start..i], call)
                }
            }
            _ => continue,
        };
        if style != NORMAL {
            styles[start..i].fill(style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        languages,
        syntax::{self, Highlighter},
    };

    fn check(input: &str, spans: &[(&str, u8)]) {
        let mut worker = Highlighter::default();
        for lang in ["SQL", "PL/SQL"] {
            let styles = worker.compute(1, lang, input);
            assert_eq!(styles.len(), input.len());
            assert_eq!(
                styles,
                syntax::viewport::colors(input, languages::named(lang).unwrap())
            );
            for &(text, role) in spans {
                let start = input.find(text).unwrap();
                assert!(
                    styles[start..start + text.len()].iter().all(|&s| s == role),
                    "{lang} {text:?}"
                );
            }
        }
    }

    #[test]
    fn identifiers_numbers_and_parameters() {
        check(
            "sEleCt p.price, p.order, कुल, select名, SUM (cost), .75, 1.2e-4, 0x1F,\n\
        $1::numeric, @id, :limit, ? FROM #orders WHERE active IS TRUE AND n IS NOT NULL",
            &[
                ("sEleCt", b'B'),
                ("p.price", NORMAL),
                ("p.order", NORMAL),
                ("कुल", NORMAL),
                ("select名", NORMAL),
                ("SUM", b'E'),
                (".75", b'F'),
                ("1.2e-4", b'F'),
                ("0x1F", b'F'),
                ("$1", b'G'),
                ("numeric", b'E'),
                ("@id", b'G'),
                (":limit", b'G'),
                ("?", b'G'),
                ("#orders", b'G'),
                ("WHERE", b'B'),
                ("TRUE", b'F'),
                ("NULL", b'F'),
            ],
        );
    }

    #[test]
    fn nested_comments_quoted_names_and_dialects() {
        let input = r#"/* outer /* inner */
        SELECT */ SELECT "FROM", [a]]b], `GROUP`, 'don''t --', E'it\'s', q'[it's /* data */]',
        $msg$BEGIN '例' -- /* $other$
        END$msg$, $$/*$$, x #>> '{0}' FROM t -- 'unclosed
        # SELECT
        WHERE x = 2"#;
        check(
            input,
            &[
                ("/* outer /* inner */\n        SELECT */", b'D'),
                ("\"FROM\"", b'C'),
                ("[a]]b]", b'C'),
                ("`GROUP`", b'C'),
                ("'don''t --'", b'C'),
                ("'it\\'s'", b'C'),
                ("q'[it's /* data */]'", b'C'),
                ("$msg$BEGIN '例' -- /* $other$\n        END$msg$", b'C'),
                ("$$/*$$", b'C'),
                (" #>> ", NORMAL),
                ("-- 'unclosed", b'D'),
                ("# SELECT", b'D'),
                ("WHERE", b'B'),
            ],
        );
    }

    #[test]
    fn every_edit_prefix_keeps_utf8_aligned() {
        let input = "SELECT '😄\\界', \"東京\", [ع], /*हिंदी*/ .1e+5, 0xF, :名, q'{a'c}', $例$λ$例$; -- x\r\n";
        for end in (0..=input.len()).filter(|&i| input.is_char_boundary(i)) {
            let styles = syntax::highlight(&input[..end], "SQL");
            assert_eq!(styles.len(), end);
            for i in 1..end {
                assert!(styles[i - 1] == styles[i] || input.is_char_boundary(i));
            }
        }
    }

    #[test]
    fn long_inserts_and_dollar_quotes_keep_following_statements_visible() {
        let text = format!(
            "INSERT INTO plans VALUES {}($1, $2); SELECT $part$ {} $part$; DROP TABLE plans;",
            "($1, $2),".repeat(10_000),
            "/*名*/".repeat(12_000)
        );
        check(
            &text,
            &[
                ("$1", b'G'),
                ("SELECT", b'B'),
                ("/*名*/", b'C'),
                ("DROP", b'B'),
            ],
        );
    }
}
