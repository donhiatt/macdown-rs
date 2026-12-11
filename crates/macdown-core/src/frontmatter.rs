//! Jekyll-style YAML front matter detection and HTML tabularization
//! (ports of `-[NSString frontMatter:]` and `NSObject+HTMLTabularize`).

use handlebars::html_escape;
use regex::Regex;
use serde_yaml::Value;
use std::sync::OnceLock;

/// Splits leading `---` YAML front matter off `text`.
///
/// Returns the parsed value and the **byte offset** where the Markdown body
/// begins. Returns `None` (offset 0 implied) if there is no valid front matter.
pub fn parse(text: &str) -> Option<(Value, usize)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?s)^-{3}[\r\n]+(.*?[\r\n]+)(?:-{3}|\.{3})").unwrap());
    let caps = re.captures(text)?;
    let value: Value = serde_yaml::from_str(&caps[1]).ok()?;
    if value.is_null() {
        return None; // Empty document: the original treats it as no front matter.
    }
    Some((value, caps.get(0).unwrap().end()))
}

/// Renders a YAML value as nested HTML tables. Scalars are HTML-escaped.
pub fn html_table(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => html_escape(s),
        Value::Sequence(items) => {
            let cells: String = items
                .iter()
                .map(|v| format!("<td>{}</td>", html_table(v)))
                .collect();
            format!("<table><tbody><tr>{cells}</tr></tbody></table>")
        }
        Value::Mapping(map) => {
            let heads: String = map
                .keys()
                .map(|k| format!("<th>{}</th>", html_table(k)))
                .collect();
            let cells: String = map
                .values()
                .map(|v| format!("<td>{}</td>", html_table(v)))
                .collect();
            format!(
                "<table><thead><tr>{heads}</tr></thead><tbody><tr>{cells}</tr></tbody></table>"
            )
        }
        Value::Tagged(t) => html_table(&t.value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yaml(s: &str) -> Value {
        serde_yaml::from_str(s).unwrap()
    }

    #[test]
    fn string_and_number() {
        assert_eq!(html_table(&yaml("Foobar")), "Foobar");
        assert_eq!(html_table(&yaml("10")), "10");
        assert_eq!(html_table(&yaml("3.14")), "3.14");
    }

    #[test]
    fn escapes_scalars() {
        assert_eq!(html_table(&yaml("\"<b>&\"")), "&lt;b&gt;&amp;");
    }

    #[test]
    fn array() {
        assert_eq!(
            html_table(&yaml("[Foo, 42, 2.71828, null]")),
            "<table><tbody><tr><td>Foo</td><td>42</td><td>2.71828</td><td></td></tr></tbody></table>"
        );
    }

    #[test]
    fn dictionary_keeps_document_order() {
        let v = yaml("Foo: Bar\nPi: 3.141592654\n2.72: e\nInfo: [Moo]\n");
        assert_eq!(
            html_table(&v),
            "<table><thead><tr><th>Foo</th><th>Pi</th><th>2.72</th><th>Info</th>\
             </tr></thead><tbody><tr><td>Bar</td><td>3.141592654</td><td>e</td>\
             <td><table><tbody><tr><td>Moo</td></tr></tbody></table></td></tr></tbody></table>"
        );
    }

    #[test]
    fn detects_front_matter() {
        let text = "---\ntitle: Hi\ntags: [a, b]\n---\n# Body\n";
        let (v, offset) = parse(text).unwrap();
        assert_eq!(v["title"], Value::String("Hi".into()));
        assert_eq!(&text[offset..], "\n# Body\n");
    }

    #[test]
    fn dots_close_front_matter() {
        let (_, offset) = parse("---\na: 1\n...\nrest").unwrap();
        assert_eq!(&"---\na: 1\n...\nrest"[offset..], "\nrest");
    }

    #[test]
    fn no_front_matter() {
        assert!(parse("# Just a doc\n").is_none());
        assert!(parse("text\n---\na: 1\n---\n").is_none(), "must start the document");
        assert!(parse("---\n---\nbody").is_none(), "empty YAML is ignored");
        assert!(parse("---\na: [unclosed\n---\n").is_none(), "invalid YAML");
    }
}
