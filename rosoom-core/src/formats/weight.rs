// SPDX-License-Identifier: MPL-2.0
//! What an XML text will ask of the parser, before it is parsed. The parser
//! keeps every node and every attribute, compares each attribute of an element
//! with all others of it, and has no limit for them.

use memchr::{memchr, memchr_iter, memmem, memrchr};

/// Attributes of one element in an XML text that is not a Visio drawing.
const ATTRIBUTES: usize = 4096;
/// Half of the least room that more attributes than that take: ` a=''`, or
/// without the space.
const BLOCK: usize = ATTRIBUTES * 4 / 2;

/// Whether no element has too many attributes, and no place too many prefixes.
/// Nearly every text can be told by a fast search. Only one that could have
/// too many is weighed.
pub(super) fn can_be_parsed(xml: &str) -> bool {
    if is_surely_light(xml.as_bytes()) {
        return true;
    }
    let weight = weigh(xml);
    weight.crowded <= ATTRIBUTES && weight.namespaces <= NAMESPACES
}

fn is_surely_light(xml: &[u8]) -> bool {
    let declared = memmem::find_iter(xml, b"xmlns").take(NAMESPACES + 1);
    declared.count() <= NAMESPACES && !has_crowded_gap(xml)
}

/// An element with too many attributes is a long stretch without a `<`, so a
/// whole block has none. A block of an ordinary file has one near its start.
fn has_crowded_gap(xml: &[u8]) -> bool {
    let mut at = 0;
    while let Some(block) = xml.get(at..at + BLOCK) {
        if memchr(b'<', block).is_some() {
            at += BLOCK;
            continue;
        }
        // Often a picture, which has few of these.
        let from = memrchr(b'<', &xml[..at]).unwrap_or(0);
        let end = at + BLOCK;
        let to = memchr(b'<', &xml[end..]).map_or(xml.len(), |more| end + more);
        if memchr_iter(b'=', &xml[from..to]).count() > ATTRIBUTES {
            return true;
        }
        at = to;
    }
    false
}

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

    #[test]
    fn only_a_text_that_could_be_too_heavy_is_weighed() {
        let light = |xml: &str| is_surely_light(xml.as_bytes());
        let cell = "<mxCell id='2' style='rounded=1;html=1;' vertex='1' parent='1'/>";
        assert!(light(&format!("<root>{}</root>", cell.repeat(20_000))));
        // A picture in a style is long, and is not counted as attributes.
        let picture = format!(
            "<root><mxCell style='{}=='/></root>",
            "iVBO".repeat(100_000)
        );
        assert!(light(&picture));

        // Just over what the search can tell, and still harmless.
        let words = format!("<root><mxCell value='{}'/></root>", "a=b ".repeat(5_000));
        let spaces = format!("<root>{}</root>", "<b xmlns='u'/>".repeat(NAMESPACES + 1));
        for xml in [&words, &spaces] {
            assert!(!light(xml) && can_be_parsed(xml));
        }
        let least = format!("<root>{}</root>", "<b xmlns='u'/>".repeat(NAMESPACES));
        assert!(light(&least));
    }

    #[test]
    fn a_crowded_element_is_found_wherever_it_is() {
        let crowd = |count: usize| -> String { (0..count).map(|_| "a=''").collect() };
        for before in [0, 1, BLOCK - 7, BLOCK, BLOCK + 1, 3 * BLOCK - 1] {
            let before = "<b/>".repeat(before / 4) + &" ".repeat(before % 4);
            let xml = |count| format!("{before}<a {}/><c/>", crowd(count));
            assert!(!can_be_parsed(&xml(ATTRIBUTES + 1)), "{}", before.len());
            assert!(can_be_parsed(&xml(ATTRIBUTES)), "{}", before.len());
        }
    }

    #[test]
    fn a_harmless_drawing_just_over_the_search_opens() {
        let cells: String = (2..100)
            .map(|id| {
                let place = "<mxGeometry width='80' height='40' as='geometry'/>";
                format!("<mxCell xmlns='u' id='{id}' vertex='1' parent='1'>{place}</mxCell>")
            })
            .collect();
        let file = |root: &str| {
            format!(
                "<mxGraphModel{root}><root><mxCell id='0'/><mxCell id='1' parent='0'/>{cells}</root></mxGraphModel>"
            )
        };
        assert!(!is_surely_light(file("").as_bytes()));
        let doc = crate::parse(file("").as_bytes()).unwrap();
        assert!(doc.pages[0].items.len() >= 98);
        let many = |name: &str, count: usize| -> String {
            (0..count).map(|i| format!(" {name}{i}='u'")).collect()
        };
        assert!(crate::parse(file(&many("xmlns:p", 65)).as_bytes()).is_err());
        assert!(crate::parse(file(&many("a", 5_000)).as_bytes()).is_err());
    }
}
