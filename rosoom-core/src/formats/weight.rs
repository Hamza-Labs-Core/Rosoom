// SPDX-License-Identifier: MPL-2.0
//! What an XML text will ask of the parser, before it is parsed. The parser
//! keeps every node and every attribute, compares each attribute of an element
//! with all others of it, and has no limit for them.

#[derive(Debug, Default, PartialEq)]
pub(super) struct Weight {
    /// Elements, texts, comments and instructions.
    pub nodes: usize,
    pub attributes: usize,
    /// The most attributes that one element has.
    pub crowded: usize,
    /// The most elements inside each other.
    pub depth: usize,
    /// The most prefixes that are known at one place. The parser copies all of
    /// them for each element that declares one.
    pub namespaces: usize,
}

/// More than any program writes. The rest is not weighed.
pub(super) const NAMESPACES: usize = 64;

/// Right for XML that can be parsed. Of a damaged one it is right up to the
/// damage, where the parser stops too.
pub(super) fn weigh(xml: &str) -> Weight {
    let mut out = Weight::default();
    // The prefixes, and how many of them each open element brought.
    let mut known: Vec<&str> = vec![];
    let mut open: Vec<usize> = vec![];
    let mut at = 0;
    let after = |from: usize, end: &str| {
        let rest = xml.get(from..).unwrap_or("");
        rest.find(end)
            .map_or(xml.len(), |found| from + found + end.len())
    };
    while let Some(found) = xml[at..].find('<') {
        out.nodes += usize::from(found > 0);
        at += found;
        let rest = &xml[at..];
        if rest.starts_with("</") {
            known.truncate(known.len() - open.pop().unwrap_or(0));
            at = after(at, ">");
            continue;
        }
        out.nodes += 1;
        if rest.starts_with("<!--") {
            at = after(at + 4, "-->");
        } else if rest.starts_with("<![CDATA[") {
            at = after(at, "]]>");
        } else if rest.starts_with("<?") {
            at = after(at, "?>");
        } else {
            let mut own = 0;
            let outside = known.len();
            let mut quote = None;
            let mut before = b'<';
            let end = rest.bytes().enumerate().position(|(i, c)| {
                match (quote, c) {
                    (Some(q), _) if q == c => quote = None,
                    (Some(_), _) => {}
                    (None, b'"' | b'\'') => quote = Some(c),
                    (None, b'=') => {
                        own += 1;
                        let new = declared(&rest[..i]).filter(|name| !known.contains(name));
                        known.extend(new);
                        if known.len() > NAMESPACES {
                            return true;
                        }
                    }
                    (None, b'>') => return true,
                    _ => {}
                }
                before = c;
                false
            });
            out.attributes += own;
            out.crowded = out.crowded.max(own);
            out.depth = out.depth.max(open.len() + 1);
            out.namespaces = out.namespaces.max(known.len());
            if known.len() > NAMESPACES {
                return out;
            }
            if before == b'/' {
                known.truncate(outside);
            } else {
                open.push(known.len() - outside);
            }
            at = end.map_or(xml.len(), |end| at + end + 1);
        }
    }
    out
}

/// The prefix that an attribute declares, whose name ends here.
fn declared(before: &str) -> Option<&str> {
    let end = |c: char| c.is_ascii_whitespace() || matches!(c, '"' | '\'' | '=');
    let name = before.trim_end().rsplit(end).next()?;
    let prefix = name.strip_prefix("xmlns")?;
    if prefix.is_empty() {
        return Some("");
    }
    prefix.strip_prefix(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_weighed_as_the_parser_reads_it() {
        let xml = "<?xml version='1.0'?><a x='1' y=\"a>b='c'\"><!-- <b z='1'> --><b/>one<c><d w='/'></d></c><![CDATA[<e v='1'>]]></a>";
        let weight = weigh(xml);
        let doc = roxmltree::Document::parse(xml).unwrap();
        // The parser makes one text of what stands together.
        let nodes = doc.descendants().filter(|n| !n.is_root()).count();
        assert!((nodes..=nodes + 2).contains(&weight.nodes), "{weight:?}");
        assert_eq!((weight.attributes, weight.crowded), (3, 2));
        assert_eq!(weight.depth, 3);
        for damaged in [
            "",
            "<",
            "<a",
            "<a x='",
            "<!-",
            "<!--",
            "</",
            "<![CDATA[",
            "ب<",
        ] {
            weigh(damaged);
        }
    }

    #[test]
    fn known_prefixes_are_counted_and_not_declarations() {
        let mut nested = String::new();
        for level in 0..100 {
            let names = (0..256).map(|i| format!(" xmlns:p{level}_{i}='u'"));
            nested += &format!("<a{}>", names.collect::<String>());
        }
        nested += "<a xmlns:q='q'/>";
        nested += &"</a>".repeat(100);
        assert!(weigh(&nested).namespaces > NAMESPACES);

        let each = "<b xmlns='u' xmlns:r='r'/>".repeat(10_000);
        assert_eq!(weigh(&format!("<a>{each}</a>")).namespaces, 2);
        // The same ones again inside each other.
        let again = "<b xmlns='u' xmlns:r = \"r\">".repeat(100) + &"</b>".repeat(100);
        assert_eq!(weigh(&again).namespaces, 2);
        // They end with their element, and a value is not a name.
        let after = "<a><b xmlns:x='1'><c xmlns:y='2'/></b><d xmlns:z='3' e=\" xmlns:w='4'\"/></a>";
        assert_eq!(weigh(after).namespaces, 2);
    }
}
