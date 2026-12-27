// SPDX-License-Identifier: MPL-2.0
//! Offline native page insertion. No directives or external resources.
use super::*;
use crate::layout::{Direction, Layout, LayoutOptions};
use NodeKind::*;

#[derive(Default)]
struct Input {
    graph: Graph,
    line: usize,
    shapes: HashMap<usize, &'static str>,
    thick: Vec<usize>,
    groups: Vec<(String, std::ops::Range<usize>)>,
    notes: Vec<(usize, usize, String)>,
    times: Vec<usize>,
}

fn fields(s: &str, sep: char) -> Result<Vec<String>> {
    let mut chars = (if sep == '|' {
        s.trim().trim_matches('|')
    } else {
        s
    })
    .chars()
    .peekable();
    let mut row = Vec::new();
    loop {
        ensure!(row.len() < 64, "columns");
        let mut v = String::new();
        if chars.next_if_eq(&'"').is_some() {
            loop {
                match chars.next().context("quote")? {
                    '"' if chars.next_if_eq(&'"').is_none() => break,
                    c => v.push(c),
                }
            }
            while chars.next_if_eq(&' ').is_some() {}
            ensure!(chars.peek().is_none_or(|c| *c == sep), "quote");
        } else {
            while let Some(c) = chars.next_if(|c| *c != sep) {
                v.push(c);
            }
        }
        row.push(v.trim().to_owned());
        if chars.next().is_none() {
            break;
        }
    }
    Ok(row)
}

impl Input {
    fn table(&mut self, text: &str) -> Result<()> {
        let mut lines = text
            .lines()
            .enumerate()
            .filter(|(_, s)| !s.trim().is_empty());
        let (i, head) = lines.next().context("header")?;
        self.line = i + 1;
        let sep = ['\t', '|', ',', '،', ';']
            .into_iter()
            .find(|&c| head.contains(c))
            .context("delimiter")?;
        let h = fields(&head.to_lowercase(), sep)?;
        let find = |names: &[&str]| h.iter().position(|v| names.contains(&v.as_str()));
        let from = find(&["from", "source", "من", "المصدر", "مصدر"]);
        let a = from
            .or_else(|| find(&["id", "معرف", "المعرف", "رقم", "المعرّف"]))
            .context("id")?;
        let b = if from.is_some() {
            find(&["to", "target", "إلى", "الى", "الهدف", "هدف"])
        } else {
            find(&[
                "manager",
                "parent",
                "parent_id",
                "manager_id",
                "مدير",
                "المدير",
                "الأب",
                "أب",
                "الرئيس",
                "المسؤول",
                "معرف المدير",
            ])
        }
        .context("target")?;
        let label = find(&[
            "label",
            "name",
            "title",
            "الاسم",
            "اسم",
            "العنوان",
            "تسمية",
            "التسمية",
            "النص",
        ]);
        let mut defined = HashSet::new();
        let mut parents = HashMap::new();
        let g = &mut self.graph;
        for (i, s) in lines {
            self.line = i + 1;
            let cells = fields(s, sep)?;
            ensure!(cells.len() == h.len(), "columns");
            if sep == '|'
                && cells
                    .iter()
                    .all(|v| v.contains('-') && v.trim_matches([':', '-']).is_empty())
            {
                continue;
            }
            let key = &cells[a];
            let target = &cells[b];
            let name = label.map_or("", |j| cells[j].as_str());
            let id = g.node(key, Rectangle, key)?;
            if from.is_some() {
                let to = g.node(target, Rectangle, target)?;
                g.link(id, to, name)?;
            } else {
                ensure!(defined.insert(id), "duplicate");
                if !name.is_empty() {
                    g.nodes[id].2 = name.into();
                }
                if !target.is_empty() {
                    let parent = g.node(target, Rectangle, target)?;
                    parents.insert(id, (parent, i + 1));
                    g.link(parent, id, "")?;
                }
            }
        }
        for (&child, &(parent, line)) in &parents {
            self.line = line;
            ensure!(defined.contains(&parent), "missing parent");
            let mut at = child;
            for _ in 0..=parents.len() {
                let Some(&(next, _)) = parents.get(&at) else {
                    break;
                };
                ensure!(next != child, "cycle");
                at = next;
            }
        }
        Ok(())
    }

    fn vertex(&mut self, s: &str) -> Result<usize> {
        let s = s.trim();
        let split = s.find(['[', '(', '{']).unwrap_or(s.len());
        let key = s[..split].trim();
        ensure!(
            key.chars()
                .all(|c| c.is_alphanumeric()
                    || matches!(c, '_' | '-' | '.' | '\u{064b}'..='\u{065f}')),
            "identifier"
        );
        let tail = &s[split..];
        if tail.is_empty() {
            return self.graph.node(key, Rectangle, key);
        }
        for (open, close, kind, style) in [
            ("([", "])", RoundedRect, "stadium"),
            ("[[", "]]", Rectangle, "shape=process;"),
            ("[(", ")]", Cylinder, ""),
            ("((", "))", Ellipse, "circle"),
            ("{{", "}}", Rectangle, "shape=hexagon;"),
            ("[", "]", Rectangle, ""),
            ("(", ")", RoundedRect, ""),
            ("{", "}", Diamond, ""),
        ] {
            if let Some(body) = tail.strip_prefix(open) {
                let label = body
                    .strip_suffix(close)
                    .context("shape")?
                    .trim()
                    .trim_matches('"');
                let id = self.graph.node(key, kind, label)?;
                self.shapes.insert(id, style);
                return Ok(id);
            }
        }
        bail!("shape")
    }

    fn flow(&mut self, mut s: &str) -> Result<()> {
        let mut prev: Option<(usize, &str, &str)> = None;
        loop {
            let mut depth = 0usize;
            let mut arrow = None;
            for (i, c) in s.char_indices() {
                match c {
                    '[' | '{' | '(' => depth += 1,
                    ']' | '}' | ')' => depth = depth.checked_sub(1).context("bracket")?,
                    '-' | '=' if depth == 0 => {
                        if let Some(op) = ["-->", "---", "-.->", "==>", "-- "]
                            .into_iter()
                            .find(|op| s[i..].starts_with(*op))
                        {
                            arrow = Some((i, op));
                            break;
                        }
                    }
                    _ => (),
                }
            }
            ensure!(depth == 0, "bracket");
            let id = self.vertex(&s[..arrow.map_or(s.len(), |a| a.0)])?;
            if let Some((from, label, op)) = prev {
                let g = &mut self.graph;
                if op == "==>" {
                    self.thick.push(g.links.len());
                }
                g.link(from, id, label)?;
                g.links.last_mut().context("link")?.3 = match op {
                    "---" => UmlLine::Association,
                    "-.->" => UmlLine::Dependency,
                    _ => UmlLine::Directed,
                };
            }
            let Some((i, op)) = arrow else { return Ok(()) };
            s = s[i + op.len()..].trim_start();
            let (label, rest) = if op == "-- " {
                s.split_once("-->").context("arrow")?
            } else if let Some(t) = s.strip_prefix('|') {
                t.split_once('|').context("label")?
            } else {
                ("", s)
            };
            prev = Some((id, label, op));
            s = rest;
        }
    }

    fn mermaid(&mut self, text: &str) -> Result<()> {
        let mut lines = text
            .lines()
            .enumerate()
            .flat_map(|(i, l)| l.split(';').map(move |v| (i + 1, v.trim())))
            .filter(|(_, s)| !s.is_empty() && !s.starts_with("%%"));
        let (line, head) = lines.next().context("header")?;
        self.line = line;
        let mut words = head.split_whitespace();
        match words.next() {
            Some("flowchart" | "graph") => {
                let dir = words.next().unwrap_or("TD");
                ensure!(matches!(dir, "TD" | "TB" | "BT" | "LR" | "RL"), "direction");
                self.graph.vertical = matches!(dir, "TD" | "TB" | "BT");
                self.graph.reverse = dir == "BT";
                self.graph.rtl = dir == "RL";
            }
            Some("sequenceDiagram") => self.graph.sequence = true,
            Some("classDiagram") => {
                uml::parse(&mut self.graph, text)?;
                return Ok(());
            }
            _ => bail!("header"),
        }
        ensure!(words.next().is_none(), "header");
        let mut group = None;
        let mut blocks = Vec::new();
        for (line, s) in lines {
            self.line = line;
            if self.graph.sequence {
                let time = self.notes.len() + self.times.len() + 1;
                ensure!(time <= 256, "sequence");
                let (word, rest) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
                match word {
                    "actor" | "participant" => {
                        let (key, name) = rest.split_once(" as ").unwrap_or((rest, rest));
                        self.graph.node(
                            key.trim(),
                            if word == "actor" {
                                RoundedRect
                            } else {
                                Rectangle
                            },
                            name.trim(),
                        )?;
                    }
                    "Note" | "note" => {
                        let (where_, msg) = rest.split_once(':').context("note")?;
                        let who = ["over ", "left of ", "right of "]
                            .iter()
                            .find_map(|p| where_.strip_prefix(*p))
                            .context("participant")?
                            .split(',')
                            .next()
                            .context("name")?;
                        let id = self.vertex(who)?;
                        self.notes.push((time, id, msg.trim().into()));
                    }
                    "alt" | "loop" | "opt" | "else" | "end" => {
                        match word {
                            "end" => {
                                blocks.pop().context("end")?;
                                continue;
                            }
                            "else" => ensure!(blocks.last() == Some(&"alt"), "else"),
                            _ => blocks.push(word),
                        }
                        self.notes.push((time, 0, s.into()));
                    }
                    _ => {
                        let (pair, msg) = s.split_once(':').context("message")?;
                        let (a, b, op) = ["-->>", "->>", "-->", "->"]
                            .into_iter()
                            .find_map(|op| pair.split_once(op).map(|(a, b)| (a, b, op)))
                            .context("arrow")?;
                        let a = self.vertex(a)?;
                        let b = self.vertex(b)?;
                        self.graph.link(a, b, msg)?;
                        self.graph.links.last_mut().context("message")?.3 = match op {
                            "-->>" | "-->" => UmlLine::Reply,
                            "->" => UmlLine::Async,
                            _ => UmlLine::Call,
                        };
                        self.times.push(time);
                    }
                }
            } else if let Some(title) = s.strip_prefix("subgraph ") {
                ensure!(group.is_none(), "nested group");
                let title = title
                    .split_once('[')
                    .map_or(title, |(_, t)| t.trim_end_matches(']'))
                    .trim();
                ensure!(!title.is_empty(), "title");
                group = Some((title.to_owned(), self.graph.nodes.len()));
            } else if s == "end" {
                let (title, start) = group.take().context("group")?;
                ensure!(start < self.graph.nodes.len(), "empty group");
                self.groups.push((title, start..self.graph.nodes.len()));
            } else {
                self.flow(s)?;
            }
        }
        ensure!(blocks.is_empty() && group.is_none(), "end");
        Ok(())
    }

    fn parse(text: &str, table: bool, ar: bool) -> Result<Self> {
        let mut input = Self {
            line: 1,
            ..Default::default()
        };
        ensure!(
            text.len() <= LIMIT,
            "{}",
            if ar {
                "الحد الأقصى ١٢ كيلوبايت"
            } else {
                "Maximum input is 12 KiB"
            }
        );
        let text = text.trim_start_matches('\u{feff}');
        let result = if let Some(i) = text.lines().position(|l| {
            l.chars()
                .any(|c| (c < ' ' && c != '\t') || matches!(c, '\u{fffe}' | '\u{ffff}'))
        }) {
            input.line = i + 1;
            Err(anyhow::anyhow!("character"))
        } else if table {
            input.table(text)
        } else {
            input.mermaid(text)
        };
        if result.is_err()
            || input.graph.nodes.is_empty()
            || input
                .graph
                .nodes
                .iter()
                .any(|n| n.2.len() > MAX_LABEL_BYTES)
            || input
                .graph
                .links
                .iter()
                .any(|e| e.2.len() > MAX_LABEL_BYTES)
            || input.groups.iter().any(|g| g.0.len() > MAX_LABEL_BYTES)
            || input.notes.iter().any(|n| n.2.len() > MAX_LABEL_BYTES)
            || input.graph.nodes.len() + input.groups.len() + input.notes.len() > 128
        {
            let line = input.line;
            let reason = result
                .as_ref()
                .err()
                .map(ToString::to_string)
                .unwrap_or_default();
            let (en, arabic) = match reason.as_str() {
                "columns" => ("Check the number of columns", "راجع عدد الأعمدة"),
                "missing parent" => ("Manager ID is missing", "معرف المدير غير موجود"),
                "cycle" => ("Circular reporting line", "تسلسل إداري دائري"),
                "duplicate" => ("Duplicate ID", "معرف مكرر"),
                "end" => ("Check the closing end", "راجع نهاية المجموعة end"),
                "bracket" | "shape" => ("Check shape brackets", "راجع أقواس الشكل"),
                "direction" => (
                    "Expected TD, TB, BT, LR or RL",
                    "اختر TD أو TB أو BT أو LR أو RL",
                ),
                "header" | "delimiter" | "id" | "target" => ("Check the header", "راجع العنوان"),
                "missing name" | "identifier" => ("Expected a node ID", "أدخل معرف الشكل"),
                _ => (
                    "Check syntax and limits (128 shapes, 256 links)",
                    "راجع الصياغة والحدود (١٢٨ شكلاً و٢٥٦ وصلة)",
                ),
            };
            if ar {
                bail!("السطر {line} — {arabic}")
            }
            bail!("Line {line} — {en}")
        }
        Ok(input)
    }
}

impl DiagramSession {
    pub fn preview_input(text: &str, table: bool, ar: bool) -> Result<(usize, usize)> {
        let input = Input::parse(text, table, ar)?;
        Ok((input.graph.nodes.len(), input.graph.links.len()))
    }

    /// Render into a disposable session so even a layout failure leaves history intact.
    pub fn insert_input(
        &mut self,
        text: &str,
        table: bool,
        right_to_left: Option<bool>,
        ar: bool,
    ) -> Result<usize> {
        let Input {
            graph,
            shapes,
            thick,
            groups,
            notes,
            times,
            ..
        } = Input::parse(text, table, ar)?;
        ensure!(!self.locked(), "locked");
        let rtl = right_to_left
            .unwrap_or_else(|| graph.rtl || graph.nodes.iter().any(|n| label_rtl(None, &n.2)));
        let direction = if right_to_left.is_none() && graph.vertical {
            if graph.reverse {
                Direction::Up
            } else {
                Direction::Down
            }
        } else if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        };
        let sequence = graph.sequence;
        let count = graph.nodes.len();
        let mut trial = self.without_history();
        let page = trial.add_page(if table { "Table" } else { "Mermaid" }, 800., 600.)?;
        graph.draw_timed(&mut trial, page, rtl, &times, notes.len())?;
        let p = &mut trial.pages[page];
        for i in thick {
            p.edges[i].stroke.line_width = Some(4.);
        }
        for (i, style) in shapes {
            let node = &mut p.nodes[i];
            match style {
                "circle" => {
                    node.bounds.h = node.bounds.h.max(100.);
                    node.bounds.w = node.bounds.h;
                }
                "stadium" => node.radius = Some(node.bounds.h / 2.),
                "" => (),
                _ => node.source_style = style.to_owned().into(),
            }
        }
        if sequence {
            let slots = (notes.len() + times.len() + 1) as f32;
            for (time, i, label) in notes {
                let b = trial.pages[page].nodes[count + i].bounds;
                let id = trial.alloc_id();
                let bounds =
                    Box2::new(b.x - 119., b.y + b.h * time as f32 / slots - 25., 240., 50.);
                let mut note = DiagramNode::fresh(id, Rectangle, bounds, label, 0);
                note.fill = Some([255, 244, 186, 255]);
                trial.pages[page].nodes.push(note);
            }
        } else {
            for (title, range) in groups {
                let id = trial.alloc_id();
                let p = &mut trial.pages[page];
                let mut frame =
                    DiagramNode::fresh(id, RoundedRect, Box2::new(32., 32., 300., 144.), title, 0);
                frame.frame = Some(false);
                frame.fill = Some([113, 158, 200, 20]);
                for node in &mut p.nodes[range] {
                    node.bounds.x = 56.;
                    node.bounds.y = 84.;
                    node.group_id = Some(id);
                    frame.bounds.h = frame.bounds.h.max(node.bounds.h + 76.);
                }
                p.nodes.push(frame);
            }
            trial.layout_with_options(
                page,
                Layout::Layered,
                &[],
                None,
                LayoutOptions {
                    direction,
                    spacing: 64.,
                    arrange_contents: true,
                    ..Default::default()
                },
            )?;
            let p = &mut trial.pages[page];
            p.width = p
                .nodes
                .iter()
                .map(|n| n.bounds.x + n.bounds.w + 48.)
                .fold(400., f32::max);
            p.height = p
                .nodes
                .iter()
                .map(|n| n.bounds.y + n.bounds.h + 48.)
                .fold(300., f32::max);
            validate_size(p.width, p.height)?;
        }
        ensure!(
            session_text_bytes(&trial.pages) <= MAX_SESSION_TEXT_BYTES,
            "text budget"
        );
        self.checkpoint();
        self.pages = trial.pages;
        self.next_id = trial.next_id;
        Ok(page)
    }
}
