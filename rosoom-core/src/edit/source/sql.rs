// SPDX-License-Identifier: MPL-2.0
use super::*;

// Keep quoted tokens intact so keywords and commas inside them are inert.
fn tokens(mut s: &str) -> Result<Vec<&str>> {
    let mut out = Vec::new();
    while !s.is_empty() {
        s = s.trim_start();
        if s.starts_with("--") || s.starts_with('#') {
            s = s.split_once('\n').map_or("", |x| x.1);
            continue;
        }
        if let Some(rest) = s.strip_prefix("/*") {
            s = rest.split_once("*/").context("comment")?.1;
            continue;
        }
        let Some(c) = s.chars().next() else { break };
        let len = match c {
            '\'' | '"' | '[' | '\x60' => {
                let end = if c == '[' { ']' } else { c };
                let mut i = 1;
                loop {
                    i += s[i..].find(end).context("quote")? + 1;
                    if !s[i..].starts_with(end) {
                        break;
                    }
                    i += 1;
                }
                i
            }
            '(' | ')' | ',' | ';' | '.' => 1,
            _ => s
                .find(|c: char| c.is_whitespace() || "(),;.'\"[\x60".contains(c))
                .unwrap_or(s.len()),
        };
        out.push(&s[..len]);
        s = &s[len..];
    }
    Ok(out)
}

fn take(t: &mut &[&str], word: &str) -> bool {
    if t.first().is_some_and(|v| v.eq_ignore_ascii_case(word)) {
        *t = &t[1..];
        true
    } else {
        false
    }
}
fn name(t: &mut &[&str]) -> Result<String> {
    let mut parts = Vec::new();
    loop {
        let v = *t.first().context("identifier")?;
        ensure!(!matches!(v, "(" | ")" | "," | ";" | "."), "identifier");
        parts.push(v.trim_matches(['[', ']', '"', '\x60']));
        *t = &t[1..];
        if !take(t, ".") {
            break;
        }
    }
    Ok(parts.join("."))
}

fn column(
    g: &mut Graph,
    idx: usize,
    mut t: &[&str],
    refs: &mut Vec<(usize, String, String)>,
) -> Result<()> {
    if take(&mut t, "constraint") {
        name(&mut t)?;
    }
    let foreign = take(&mut t, "foreign");
    let key = if foreign {
        ensure!(take(&mut t, "key"), "key");
        if t.first() != Some(&"(") {
            name(&mut t)?;
        }
        ensure!(take(&mut t, "("), "foreign key");
        let end = t.iter().position(|v| *v == ")").context("foreign key")?;
        let fields = t[..end].join(" ");
        t = &t[end + 1..];
        fields
    } else {
        if ["key", "unique", "index", "check", "exclude"]
            .iter()
            .any(|k| take(&mut t, k))
        {
            return Ok(());
        }
        let field = name(&mut t)?;
        let end = t
            .iter()
            .position(|v| {
                ["default", "references", "check", "constraint"]
                    .iter()
                    .any(|k| v.eq_ignore_ascii_case(k))
            })
            .unwrap_or(t.len());
        g.nodes[idx]
            .2
            .push_str(&format!("\n{field} {}", t[..end].join(" ")));
        field
    };
    if let Some(i) = t.iter().position(|v| v.eq_ignore_ascii_case("references")) {
        t = &t[i + 1..];
        let target = name(&mut t)?;
        let mut label = key;
        if take(&mut t, "(") {
            let end = t.iter().position(|v| *v == ")").context("reference")?;
            label.push_str(&format!(" → {}", t[..end].join(" ")));
        }
        refs.push((idx, target, label));
    } else {
        ensure!(!foreign, "missing reference")
    }
    Ok(())
}

pub(super) fn parse(g: &mut Graph, text: &str) -> Result<()> {
    let words = tokens(text)?;
    let mut t = &words[..];
    let mut refs = Vec::new();
    while !t.is_empty() {
        // pg_dump writes constraints after the tables, often with ONLY.
        if take(&mut t, "alter") && take(&mut t, "table") {
            take(&mut t, "only");
            let table = name(&mut t)?;
            let end = t.iter().position(|v| *v == ";").unwrap_or(t.len());
            let mut definition = &t[..end];
            t = &t[end..];
            if take(&mut definition, "add")
                && definition.iter().any(|v| v.eq_ignore_ascii_case("foreign"))
            {
                let index = g
                    .nodes
                    .iter()
                    .position(|n| n.0.eq_ignore_ascii_case(&table))
                    .context("alter table")?;
                column(g, index, definition, &mut refs)?;
            }
            continue;
        }
        if !take(&mut t, "create") {
            t = &t[1..];
            continue;
        }
        for word in ["temporary", "temp", "unlogged"] {
            take(&mut t, word);
        }
        if !take(&mut t, "table") {
            continue;
        }
        if take(&mut t, "if") {
            ensure!(take(&mut t, "not") && take(&mut t, "exists"), "table")
        }
        let table = name(&mut t)?;
        let index = g.nodes.len();
        ensure!(
            g.node(&table, NodeKind::Rectangle, &table)? == index && take(&mut t, "("),
            "table"
        );
        loop {
            let mut depth = 0;
            let end = t
                .iter()
                .position(|v| {
                    match *v {
                        ")" | "," if depth == 0 => return true,
                        "(" => depth += 1,
                        ")" => depth -= 1,
                        _ => (),
                    }
                    false
                })
                .context("unfinished definition")?;
            column(g, index, &t[..end], &mut refs)?;
            t = &t[end..];
            if take(&mut t, ")") {
                break;
            }
            t = &t[1..];
        }
    }
    for (from, target, label) in refs {
        let exact = g
            .nodes
            .iter()
            .position(|n| n.0.eq_ignore_ascii_case(&target));
        let mut matches = g.nodes.iter().enumerate().filter(|(_, n)| {
            n.0.rsplit('.')
                .next()
                .is_some_and(|v| v.eq_ignore_ascii_case(&target))
        });
        let to = if let Some(i) = exact {
            i
        } else if let Some((i, _)) = matches.next() {
            ensure!(matches.next().is_none(), "ambiguous reference");
            i
        } else {
            g.node(&target, NodeKind::Rectangle, &target)?
        };
        g.link(from, to, &label)?;
    }
    Ok(())
}
