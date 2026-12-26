// SPDX-License-Identifier: MPL-2.0
use super::*;
use NodeKind::*;

fn endpoint(g: &mut Graph, s: &str) -> Result<usize> {
    let s = s.trim();
    if let Some(name) = s.strip_prefix(':').and_then(|v| v.strip_suffix(':')) {
        return g.node(name, RoundedRect, name);
    }
    for (open, close, kind) in [
        ("((", "))", Ellipse),
        ("(", ")", Ellipse),
        ("[", "]", Rectangle),
        ("{", "}", Diamond),
    ] {
        if let Some((id, rest)) = s.split_once(open) {
            let label = rest.strip_suffix(close).context("shape")?.trim_matches('"');
            let key = if id.is_empty() { label } else { id.trim() };
            return g.node(key, kind, label);
        }
    }
    let name = s.trim_matches('"');
    g.node(name, Rectangle, name)
}

fn activity(
    g: &mut Graph,
    prev: &mut Vec<(usize, String)>,
    kind: NodeKind,
    label: &str,
) -> Result<usize> {
    g.vertical = true;
    let id = g.node(&format!("#{}", g.nodes.len()), kind, label)?;
    for (from, text) in prev.drain(..) {
        g.link(from, id, &text)?;
    }
    prev.push((id, String::new()));
    Ok(id)
}

const ARROWS: [&str; 20] = [
    "<|--", "--|>", "<|..", "..|>", "-->>", "->>", "-->", "<--", "..>", "<..", "*--", "o--", "--*",
    "--o", "-.->", "==>", "->", "<-", "--", "..",
];

pub(super) fn parse(g: &mut Graph, text: &str) -> Result<&'static str> {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with(['\'', '%']));
    let head = lines.next().context("header")?;
    let plant = head.starts_with("@startuml");
    let mut body = Vec::new();
    let mut ended = false;
    if !plant {
        let (language, rest) = head.split_once(';').unwrap_or((head, ""));
        let mut header = language.split_whitespace();
        match header.next() {
            Some("flowchart" | "graph") => {
                let dir = header.next().unwrap_or("TD");
                g.vertical = matches!(dir, "TD" | "TB" | "BT");
                g.reverse = dir == "BT";
                g.rtl = dir == "RL";
            }
            Some("sequenceDiagram") => g.sequence = true,
            Some("classDiagram") => (),
            _ => bail!("header"),
        }
        body.extend(rest.split(';'));
    }
    for l in lines {
        if plant && l == "@enduml" {
            ended = true;
            break;
        }
        if plant {
            body.push(l)
        } else {
            body.extend(l.split(';'))
        }
    }
    ensure!(!plant || ended, "unfinished diagram");
    // Expand a Mermaid chain into pairs. Reusing the middle id keeps a
    // single shape and lets later edges refer to its original label.
    let mut expanded = Vec::new();
    for mut line in body {
        if !plant && !g.sequence {
            while let Some((_, tail)) = line.split_once("-->") {
                let skip = if let Some(rest) = tail.trim_start().strip_prefix('|') {
                    rest.split_once('|').context("edge label")?.1
                } else {
                    tail
                };
                let Some((middle, last)) = skip.split_once("-->") else {
                    break;
                };
                ensure!(!middle.trim().is_empty(), "missing shape");
                expanded.push(&line[..line.len() - last.len() - 3]);
                line = skip;
            }
        }
        expanded.push(line);
    }
    let mut class: Option<usize> = None;
    let mut prev = Vec::new();
    let mut branches = Vec::new();
    let mut structural = false;
    for l in expanded
        .into_iter()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        ensure!(!l.starts_with('!'), "unsupported directive");
        if let Some(i) = class {
            let part = l.trim_end_matches('}').trim();
            if !part.is_empty() {
                g.nodes[i].2.push('\n');
                g.nodes[i].2.push_str(part);
            }
            if l.ends_with('}') {
                class = None
            }
            continue;
        }
        if l.starts_with("title ") || l == "left to right direction" {
            continue;
        }
        if l.starts_with("if ") || l.starts_with("if(") {
            let (test, yes) = l[2..].split_once("then").context("decision")?;
            let id = activity(g, &mut prev, Diamond, test.trim().trim_matches(['(', ')']))?;
            branches.push((id, None));
            prev[0].1 = yes.trim().trim_matches(['(', ')']).into();
            continue;
        }
        if let Some(no) = l.strip_prefix("else") {
            let (id, first) = branches.last_mut().context("else")?;
            ensure!(first.is_none(), "duplicate else");
            *first = Some(std::mem::take(&mut prev));
            prev.push((*id, no.trim().trim_matches(['(', ')']).into()));
            continue;
        }
        if l == "endif" {
            let (id, first) = branches.pop().context("endif")?;
            if let Some((last, _)) = first.as_ref().and_then(|path| path.last()) {
                g.branches.extend(last + 1..g.nodes.len());
            }
            prev.extend(first.unwrap_or_else(|| vec![(id, String::new())]));
            continue;
        }
        if matches!(l, "start" | "stop" | "end") || (l.starts_with(':') && l.ends_with(';')) {
            let action = l.starts_with(':');
            activity(
                g,
                &mut prev,
                if action { RoundedRect } else { Ellipse },
                l.trim_matches([':', ';']),
            )?;
            if matches!(l, "stop" | "end") {
                prev.clear()
            }
            continue;
        }
        let (word, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
        if matches!(
            word,
            "class"
                | "interface"
                | "enum"
                | "actor"
                | "usecase"
                | "participant"
                | "database"
                | "boundary"
                | "control"
                | "entity"
        ) {
            structural |= matches!(word, "class" | "interface" | "enum" | "usecase");
            g.sequence |= word == "participant";
            let (decl, members) = rest
                .split_once('{')
                .map_or((rest, None), |(a, b)| (a, Some(b)));
            let (visible, key) = decl
                .trim()
                .split_once(" as ")
                .unwrap_or((decl.trim(), decl.trim()));
            let (visible, key) = if !plant || key.starts_with('"') {
                (key, visible)
            } else {
                (visible, key)
            };
            let kind = match word {
                "usecase" => Ellipse,
                "actor" => RoundedRect,
                "database" => Cylinder,
                _ => Rectangle,
            };
            let visible = visible.trim_matches(['"', '(', ')']);
            let id = g.node(key.trim_matches(['"', '(', ')']), kind, visible)?;
            if let Some(members) = members {
                let part = members.trim_end_matches('}').trim();
                if !part.is_empty() {
                    g.nodes[id].2.push('\n');
                    g.nodes[id].2.push_str(part);
                }
                if !members.ends_with('}') {
                    class = Some(id)
                }
            }
            continue;
        }
        let Some((pos, arrow)) = ARROWS
            .iter()
            .filter_map(|&a| l.find(a).map(|p| (p, a)))
            .filter(|(p, a)| *a != "o--" || l[..*p].ends_with(char::is_whitespace))
            .min_by_key(|x| x.0)
        else {
            ensure!(!plant, "unknown statement");
            endpoint(g, l)?;
            continue;
        };
        let mut a = l[..pos].trim();
        let mut b = l[pos + arrow.len()..].trim();
        let mut label = "";
        if let Some(rest) = b.strip_prefix('|') {
            (label, b) = rest.split_once('|').context("edge label")?;
        } else if (plant || g.sequence)
            && !b.starts_with(':')
            && let Some((target, msg)) = b.split_once(':')
        {
            b = target.trim();
            label = msg;
            if plant && !structural && matches!(arrow, "->" | "-->" | "->>" | "-->>") {
                g.sequence = true
            }
        }
        // Multiplicities belong to the association, not the class names.
        let mut relation = String::new();
        if let Some((key, n)) = a.split_once(" \"") {
            a = key;
            relation.push_str(n.trim_matches('"'));
        }
        if b.starts_with('"')
            && let Some((n, key)) = b.split_once("\" ")
        {
            b = key;
            relation.push_str(" … ");
            relation.push_str(n.trim_matches('"'));
        }
        let from = endpoint(g, a)?;
        let to = endpoint(g, b)?;
        if !relation.is_empty() {
            relation.push(' ')
        }
        relation.push_str(label);
        if arrow.starts_with('<') || matches!(arrow, "--*" | "--o") {
            g.link(to, from, &relation)?
        } else {
            g.link(from, to, &relation)?
        }
        g.links.last_mut().context("link")?.3 = match arrow {
            "--" | ".." => UmlLine::Association,
            "<|--" | "--|>" => UmlLine::Generalization,
            "<|.." | "..|>" => UmlLine::Realization,
            "o--" | "--o" => UmlLine::Aggregation,
            "*--" | "--*" => UmlLine::Composition,
            "..>" | "<.." | "-.->" => UmlLine::Dependency,
            "-->" | "-->>" if g.sequence => UmlLine::Reply,
            _ if g.sequence => UmlLine::Call,
            _ => UmlLine::Directed,
        };
    }
    ensure!(class.is_none() && branches.is_empty(), "incomplete block");
    Ok(if plant { "PlantUML" } else { "Mermaid" })
}
