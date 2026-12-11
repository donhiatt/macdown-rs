//! Full-page HTML assembly from the Handlebars template (port of `MPGetHTML`).

use crate::asset::{Asset, AssetOption};
use handlebars::{html_escape, Handlebars};
use serde_json::json;

/// The bundled default template (`resources/Templates/Default.handlebars`).
pub const DEFAULT_TEMPLATE: &str = include_str!("../../../resources/Templates/Default.handlebars");

pub fn render_page(
    template: &str,
    title: &str,
    body: &str,
    styles: &[Asset],
    style_option: AssetOption,
    scripts: &[Asset],
    script_option: AssetOption,
) -> Result<String, handlebars::RenderError> {
    let tags = |assets: &[Asset], opt| -> Vec<String> {
        assets.iter().filter_map(|a| a.html(opt)).collect()
    };
    // The original interpolates the title unescaped (`<title>%@</title>`);
    // escaping is the safer behavior for titles taken from document text.
    let title_tag = if title.is_empty() {
        String::new()
    } else {
        format!("<title>{}</title>", html_escape(title))
    };
    let mut hb = Handlebars::new();
    hb.register_template_string("page", template)
        .map_err(|e| handlebars::RenderErrorReason::Other(e.to_string()))?;
    hb.render(
        "page",
        &json!({
            "title": title,
            "titleTag": title_tag,
            "styleTags": tags(styles, style_option),
            "body": body,
            "scriptTags": tags(scripts, script_option),
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembles_page() {
        let styles = [Asset::new(
            crate::AssetKind::StyleSheet,
            Some(crate::AssetSource::Remote("https://x/a.css".into())),
            None,
        )];
        let scripts = [Asset::remote_script("https://x/a.js")];
        let html = render_page(
            DEFAULT_TEMPLATE,
            "A <b> title",
            "<p>hi</p>",
            &styles,
            AssetOption::FullLink,
            &scripts,
            AssetOption::FullLink,
        )
        .unwrap();
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<title>A &lt;b&gt; title</title>"));
        assert!(html.contains("<link rel=\"stylesheet\" type=\"text/css\" href=\"https:&#x2F;&#x2F;x&#x2F;a.css\">")
            || html.contains("href=\"https://x/a.css\""), "{html}");
        assert!(html.contains("<p>hi</p>"), "body must not be escaped");
        assert!(html.contains("a.js"));
    }

    #[test]
    fn no_title_means_no_title_tag() {
        let html = render_page(DEFAULT_TEMPLATE, "", "", &[], AssetOption::None, &[], AssetOption::None).unwrap();
        assert!(!html.contains("<title>"));
    }
}
