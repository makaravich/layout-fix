//! The XKB layout registry (rules/evdev.xml): human-readable layout names
//! such as "English (US)" or "Belarusian (Latin)", which some compositors
//! report instead of layout codes.

use std::{fs, path::PathBuf, sync::OnceLock};

/// (layout, variant, description) for every layout and variant.
pub type Entries = Vec<(String, String, String)>;

fn entries() -> &'static Entries {
    static ENTRIES: OnceLock<Entries> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let root = std::env::var_os("XKB_CONFIG_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/usr/share/X11/xkb"));
        fs::read_to_string(root.join("rules/evdev.xml"))
            .map(|t| parse(&t))
            .unwrap_or_default()
    })
}

/// The layout and variant with this description, e.g. "Russian" -> ("ru", "").
pub fn by_description(description: &str) -> Option<(String, String)> {
    entries()
        .iter()
        .find(|(_, _, d)| d == description)
        .map(|(l, v, _)| (l.clone(), v.clone()))
}

/// The description of a layout and variant, e.g. ("us", "") -> "English (US)".
pub fn description(layout: &str, variant: &str) -> Option<String> {
    entries()
        .iter()
        .find(|(l, v, _)| l == layout && v == variant)
        .map(|(_, _, d)| d.clone())
}

/// Parse the <layoutList> of evdev.xml. A plain scan is enough: the file is
/// machine-generated and regular.
pub fn parse(xml: &str) -> Entries {
    let Some(start) = xml.find("<layoutList>") else {
        return Vec::new();
    };
    let xml = &xml[start..];
    let mut out = Vec::new();
    let mut layout = String::new();
    // What the next <name> belongs to.
    let mut next_is_layout = false;
    let mut in_variant = false;
    let mut pending_name: Option<String> = None;

    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        rest = &rest[i..];
        let tag_end = rest.find('>').map_or(rest.len(), |e| e + 1);
        let tag = &rest[..tag_end];
        match tag {
            "<layout>" => {
                next_is_layout = true;
                in_variant = false;
            }
            "<variant>" => in_variant = true,
            "</variant>" => in_variant = false,
            "<name>" | "<description>" => {
                let body_start = tag_end;
                let close = if tag == "<name>" {
                    "</name>"
                } else {
                    "</description>"
                };
                if let Some(len) = rest[body_start..].find(close) {
                    let text = unescape(rest[body_start..body_start + len].trim());
                    if tag == "<name>" {
                        if next_is_layout {
                            layout = text.clone();
                            next_is_layout = false;
                            pending_name = Some(String::new());
                        } else if in_variant {
                            pending_name = Some(text);
                        }
                    } else if let Some(v) = pending_name.take() {
                        out.push((layout.clone(), v, text));
                    }
                }
            }
            _ => {}
        }
        rest = &rest[tag_end.min(rest.len())..];
        if rest.starts_with("</layoutList>") {
            break;
        }
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"
<xkbConfigRegistry>
  <modelList><model><configItem><name>pc105</name><description>Generic 105-key PC</description></configItem></model></modelList>
  <layoutList>
    <layout>
      <configItem>
        <name>by</name>
        <!-- Keyboard indicator -->
        <shortDescription>be</shortDescription>
        <description>Belarusian</description>
      </configItem>
      <variantList>
        <variant>
          <configItem>
            <name>latin</name>
            <description>Belarusian (Latin)</description>
          </configItem>
        </variant>
      </variantList>
    </layout>
    <layout>
      <configItem>
        <name>us</name>
        <description>English (US)</description>
      </configItem>
      <variantList>
        <variant>
          <configItem>
            <name>dvp</name>
            <description>English (programmer Dvorak) &amp; more</description>
          </configItem>
        </variant>
      </variantList>
    </layout>
  </layoutList>
</xkbConfigRegistry>"#;

    #[test]
    fn parses_registry() {
        assert_eq!(
            parse(XML),
            vec![
                ("by".into(), "".into(), "Belarusian".into()),
                ("by".into(), "latin".into(), "Belarusian (Latin)".into()),
                ("us".into(), "".into(), "English (US)".into()),
                (
                    "us".into(),
                    "dvp".into(),
                    "English (programmer Dvorak) & more".into()
                ),
            ]
        );
    }

    #[test]
    fn system_registry() {
        // Only where xkeyboard-config is installed (CI installs xkb-data).
        if entries().is_empty() {
            return;
        }
        assert_eq!(by_description("Russian"), Some(("ru".into(), "".into())));
        assert_eq!(description("us", "").as_deref(), Some("English (US)"));
        assert_eq!(
            by_description("Belarusian (Latin)"),
            Some(("by".into(), "latin".into()))
        );
    }
}
