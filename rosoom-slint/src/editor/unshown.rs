// SPDX-License-Identifier: MPL-2.0
//! The names of what a view-only drawing has and Rosoom does not show.
use rosoom_core::{Part, Unshown};

fn kind(part: &Part, rtl: bool) -> String {
    let (en, ar) = match part {
        Part::Picture(format) if format.is_empty() => ("pictures", "صور"),
        Part::Picture(format) => {
            return if rtl {
                format!("صور بصيغة {format}")
            } else {
                format!("{format} pictures")
            };
        }
        Part::Object => ("objects of other programs", "كائنات من برامج أخرى"),
        Part::Ink => ("ink drawings", "رسوم بالحبر"),
        Part::Outline(kind) => {
            return if rtl {
                format!("خطوط من نوع {kind}")
            } else {
                format!("lines of the kind {kind}")
            };
        }
        Part::VisioData => ("data over the limit", "بيانات زائدة على الحد"),
        Part::VisioLink => (
            "unresolved or unsupported link destinations",
            "وجهات روابط غير معروفة أو غير مدعومة",
        ),
        Part::Background => (
            "missing, repeated or excessive background references",
            "مراجع خلفيات مفقودة أو مكررة أو زائدة على الحد",
        ),
        Part::Shape => ("damaged shapes", "أشكال تالفة"),
        Part::Master => ("missing masters", "أشكال رئيسية مفقودة"),
        Part::Page => ("pages", "صفحات"),
        Part::Large { together: false } => (
            "pages over 32 MB or 3 million values",
            "صفحات أكبر من 32 MB أو 3 ملايين قيمة",
        ),
        Part::Large { together: true } => (
            "pages after the first 256 MB or 12 million values",
            "صفحات بعد أول 256 MB أو 12 مليون قيمة",
        ),
        Part::Theme => ("theme colors", "ألوان السمة"),
        Part::Rest => ("shapes over the limit", "أشكال زائدة على الحد"),
        Part::Shadows => ("shadows over the limit", "ظلال زائدة على الحد"),
    };
    if rtl { ar } else { en }.into()
}

/// One line for the parts that a page leaves out, or nothing. One or two are
/// called by name, more are counted.
pub(super) fn line(parts: &[&Unshown], rtl: bool) -> String {
    let mut kinds: Vec<(&Part, Vec<&str>)> = vec![];
    for one in parts {
        match kinds.iter_mut().find(|(part, _)| *part == &one.part) {
            Some((_, names)) => names.push(&one.name),
            None => kinds.push((&one.part, vec![&one.name])),
        }
    }
    let list: Vec<String> = kinds
        .into_iter()
        .map(|(part, names)| {
            let kind = kind(part, rtl);
            if matches!(part, Part::Rest | Part::Shadows | Part::Theme) {
                kind
            } else if names.len() > 2 || names.iter().any(|name| name.trim().is_empty()) {
                format!("{kind} ({})", names.len())
            } else if rtl {
                format!("{kind} («{}»)", names.join("»، «"))
            } else {
                format!("{kind} (“{}”)", names.join("”, “"))
            }
        })
        .collect();
    match (list.is_empty(), rtl) {
        (true, _) => String::new(),
        (_, true) => format!("لا يظهر هنا: {}", list.join("، ")),
        (_, false) => format!("Not shown: {}", list.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_parts_are_named_or_counted() {
        let one = |part, name: &str| Unshown {
            page: 0,
            part,
            name: name.into(),
        };
        let parts = [
            one(Part::Picture("EMF".into()), "Logo"),
            one(Part::Object, "Budget"),
            one(Part::Object, "Plan"),
            one(Part::Object, "Notes"),
        ];
        let parts: Vec<_> = parts.iter().collect();
        assert_eq!(
            line(&parts, false),
            "Not shown: EMF pictures (“Logo”), objects of other programs (3)"
        );
        assert_eq!(
            line(&parts[..3], true),
            "لا يظهر هنا: صور بصيغة EMF («Logo»)، كائنات من برامج أخرى («Budget»، «Plan»)"
        );
        // A theme has no name that says anything.
        let theme = one(Part::Theme, "");
        assert_eq!(line(&[&theme], false), "Not shown: theme colors");
        assert_eq!(line(&[&theme], true), "لا يظهر هنا: ألوان السمة");
        let shadows = one(Part::Shadows, "");
        assert_eq!(
            line(&[&shadows], false),
            "Not shown: shadows over the limit"
        );
        assert_eq!(line(&[&shadows], true), "لا يظهر هنا: ظلال زائدة على الحد");
        assert_eq!(line(&[], true), "");
        let unresolved = one(Part::VisioLink, "Plan");
        assert!(line(&[&unresolved], false).contains("unsupported link destinations"));
        assert!(line(&[&unresolved], true).contains("وجهات روابط"));
        let cycle = one(Part::Background, "8");
        assert!(line(&[&cycle], false).contains("background references"));
        assert!(line(&[&cycle], true).contains("خلفيات"));
    }
}
