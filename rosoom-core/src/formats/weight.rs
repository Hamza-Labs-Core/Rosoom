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
}

/// Right for XML that can be parsed. Of a damaged one it is right up to the
/// damage, where the parser stops too.
pub(super) fn weigh(xml: &str) -> Weight {
    let mut out = Weight::default();
    let mut open = 0_usize;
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
            open = open.saturating_sub(1);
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
            let mut quote = None;
            let mut before = b'<';
            let end = rest.bytes().position(|c| {
                match (quote, c) {
                    (Some(q), _) if q == c => quote = None,
                    (Some(_), _) => {}
                    (None, b'"' | b'\'') => quote = Some(c),
                    (None, b'=') => own += 1,
                    (None, b'>') => return true,
                    _ => {}
                }
                before = c;
                false
            });
            out.attributes += own;
            out.crowded = out.crowded.max(own);
            out.depth = out.depth.max(open + 1);
            open += usize::from(before != b'/');
            at = end.map_or(xml.len(), |end| at + end + 1);
        }
    }
    out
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
}
