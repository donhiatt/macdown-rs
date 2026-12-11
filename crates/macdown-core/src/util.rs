//! Utilities (port of the portable parts of `MPUtilities`).

use serde_json::Value;

/// Extracts the value assigned to a top-level `var|let|const <name> = ...;`
/// in `code` when that value is a JavaScript *literal* (object, array,
/// string, number, ...). Replaces `MPGetObjectFromJavaScript`, which ran the
/// code in JavaScriptCore; here nothing is evaluated, so computed values are
/// not supported. That is enough for Prism's `components.js`.
pub fn get_object_from_javascript(code: &str, name: &str) -> Option<Value> {
    let start = find_assignment(code, name)?;
    let literal = take_expression(&code[start..])?;
    json5::from_str(literal).ok()
}

fn find_assignment(code: &str, name: &str) -> Option<usize> {
    let bytes = code.as_bytes();
    for kw in ["var", "let", "const"] {
        let mut from = 0;
        while let Some(i) = code[from..].find(kw) {
            let at = from + i;
            from = at + kw.len();
            let boundary_before = at == 0 || !is_ident(bytes[at - 1]);
            if !boundary_before {
                continue;
            }
            let rest = code[from..].trim_start();
            let Some(after_name) = rest.strip_prefix(name) else { continue };
            if after_name.as_bytes().first().is_some_and(|&b| is_ident(b)) {
                continue;
            }
            if let Some(value) = after_name.trim_start().strip_prefix('=') {
                return Some(code.len() - value.len());
            }
        }
    }
    None
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// Returns the expression text at the start of `s`, ending at the first `;`,
/// newline-free top level end, or the close of the outermost bracket.
fn take_expression(s: &str) -> Option<&str> {
    let s = s.trim_start();
    let (mut depth, mut quote, mut escaped) = (0i32, None::<char>, false);
    let mut skip_to = 0; // Byte index until which we're inside a comment.
    for (i, c) in s.char_indices() {
        if i < skip_to {
            continue;
        }
        if quote.is_none() && c == '/' {
            let rest = &s[i..];
            if rest.starts_with("//") {
                skip_to = i + rest.find('\n').unwrap_or(rest.len());
                continue;
            } else if let Some(after) = rest.strip_prefix("/*") {
                skip_to = i + after.find("*/").map_or(rest.len(), |p| p + 4);
                continue;
            }
        }
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&s[..i + 1]);
                }
            }
            ';' if depth == 0 => return Some(s[..i].trim_end()),
            _ => {}
        }
    }
    let t = s.trim_end();
    (!t.is_empty()).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_object_literals() {
        let code = "var obj = { foo: 'bar', baz: 42 };var arr = [0, null, {}];";
        assert_eq!(get_object_from_javascript(code, "obj"), Some(json!({"foo": "bar", "baz": 42})));
        assert_eq!(get_object_from_javascript(code, "arr"), Some(json!([0, null, {}])));
    }

    #[test]
    fn missing_or_prefixed_names() {
        let code = "var object = {a: 1};\nvar obj2 = 3;";
        assert_eq!(get_object_from_javascript(code, "obj"), None);
        assert_eq!(get_object_from_javascript(code, "obj2"), Some(json!(3)));
    }

    #[test]
    fn handles_comments_strings_and_trailing_commas() {
        let code = "// header\nvar components = {\n  /* c */ \"a;b\": { require: [\"x\", 'y'], },\n};\nvar other = 1;";
        assert_eq!(
            get_object_from_javascript(code, "components"),
            Some(json!({"a;b": {"require": ["x", "y"]}}))
        );
    }
}
