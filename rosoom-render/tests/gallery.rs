// SPDX-License-Identifier: MPL-2.0
#![cfg(feature = "bundled-fonts")]
#[path = "../../rosoom-core/tests/support/labels.rs"]
mod labels;
#[test]
fn starter_labels() {
    let mut issues = Vec::new();
    for t in rosoom_core::templates::BUILTINS {
        let doc = rosoom_core::edit::DiagramSession::from_drawio(t.source.as_bytes()).unwrap();
        for issue in labels::label_issues(&doc) {
            issues.push(format!("{} {issue}", t.id));
        }
    }
    assert!(issues.is_empty(), "{}", issues.join("\n"));
}
