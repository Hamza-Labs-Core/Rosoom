// SPDX-License-Identifier: MPL-2.0
//! Why a draw.io drawing can be shown but not edited, in words for the person
//! who opened it.
use std::fmt;

/// What keeps a draw.io drawing out of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A hidden or collapsed cell that is no shape, connector or layer.
    Hidden,
    /// A connector ends at a shape attached to another connector.
    OnConnector,
    /// A shape with a place that follows the size of another one.
    Relative,
    /// A hidden, locked or collapsed group without a size.
    Sizeless,
    /// A part or a page without a size, too large or too far away.
    Far,
    /// Groups in groups without an end.
    Nested,
    LayerName,
    SameId,
    /// A connector to a shape that is not there, or to no place at all.
    NoEnd,
    /// A connector to a group whose size is not in the file.
    BareEnd,
    /// The label of such a group, where an edit could lose it.
    BareLabel,
    LongStyle,
    /// A size of letters or lines that the editor has not, or a long label.
    Unusual,
    Large,
    /// Something is damaged or left out.
    Broken,
}

impl Refusal {
    /// Every one, for the tests of those who show them.
    pub const ALL: [Self; 15] = [
        Self::Hidden,
        Self::OnConnector,
        Self::Relative,
        Self::Sizeless,
        Self::Far,
        Self::Nested,
        Self::LayerName,
        Self::SameId,
        Self::NoEnd,
        Self::BareEnd,
        Self::BareLabel,
        Self::LongStyle,
        Self::Unusual,
        Self::Large,
        Self::Broken,
    ];

    /// The reason in this error, if the file is a draw.io drawing.
    pub fn of(error: &anyhow::Error) -> Option<Self> {
        error.downcast_ref().copied()
    }

    /// The same error with a reason in it.
    pub(crate) fn given(error: anyhow::Error) -> anyhow::Error {
        if Self::of(&error).is_some() || error.to_string() == crate::FILE_TOO_LARGE {
            error
        } else if crate::formats::is_too_much(&error) {
            error.context(Self::Large)
        } else {
            error.context(Self::Broken)
        }
    }

    /// One sentence, in English or in Arabic.
    pub fn reason(self, arabic: bool) -> &'static str {
        let (english, in_arabic) = match self {
            Self::Hidden => (
                "A hidden or collapsed part is not a shape, a connector or a layer.",
                "فيه جزء مخفي أو مطوي ليس شكلًا ولا موصلًا ولا طبقة.",
            ),
            Self::OnConnector => (
                "A connector ends at a shape attached to another connector.",
                "ينتهي موصل عند شكل مرتبط بموصل آخر.",
            ),
            Self::Relative => (
                "The place of a shape depends on the size of another shape.",
                "فيه شكل يعتمد موضعه على مقاس شكل آخر.",
            ),
            Self::Sizeless => (
                "A hidden, locked or collapsed group has no size.",
                "فيه مجموعة مخفية أو مقفلة أو مطوية بلا مقاس.",
            ),
            Self::Far => (
                "A part has no size, is too large, or is too far from the page.",
                "فيه جزء بلا مقاس، أو أكبر من اللازم، أو بعيد جدًا عن الصفحة.",
            ),
            Self::Nested => (
                "Too many groups are inside each other.",
                "فيه مجموعات كثيرة بعضها داخل بعض.",
            ),
            Self::LayerName => (
                "The name of a layer is too long.",
                "اسم إحدى الطبقات أطول من اللازم.",
            ),
            Self::SameId => ("Two parts have the same ID.", "فيه جزآن لهما المعرّف نفسه."),
            Self::NoEnd => (
                "One end of a connector is missing.",
                "فيه موصل ينقصه أحد طرفيه.",
            ),
            Self::BareEnd => (
                "A connector ends at a group that has no size of its own.",
                "فيه موصل ينتهي عند مجموعة ليس لها مقاس خاص بها.",
            ),
            Self::BareLabel => (
                "A group with a label has no size of its own, so an edit could lose the label.",
                "فيه مجموعة لها تسمية وليس لها مقاس خاص بها، وقد يضيّع التحرير تسميتها.",
            ),
            Self::LongStyle => (
                "The style of a shape is too long.",
                "نمط أحد الأشكال أطول من اللازم.",
            ),
            Self::Unusual => (
                "A label is too long, or its letters or a line have an unusual size.",
                "فيه تسمية طويلة جدًا، أو نص أو خط بمقاس غير معتاد.",
            ),
            Self::Large => (
                "The drawing is too large or too complex to edit.",
                "المخطط أكبر أو أعقد من أن يُحرَّر.",
            ),
            Self::Broken => (
                "A part of the file is damaged or missing.",
                "في الملف جزء تالف أو ناقص.",
            ),
        };
        if arabic { in_arabic } else { english }
    }
}

/// For the log.
impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Large => "expanded scene, cell, page or text limit",
            _ => self.reason(false),
        })
    }
}
impl std::error::Error for Refusal {}
