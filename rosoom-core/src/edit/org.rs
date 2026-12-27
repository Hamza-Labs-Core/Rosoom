// SPDX-License-Identifier: MPL-2.0
//! A list owns its generated pages. Only an explicit refresh replaces them.
use super::*;
use crate::photo::Photo;
use calamine::{Data, Reader, Xlsx};
use std::io::Cursor;

const CHART: &str = "rosoomOrgChart";
const LIMIT: usize = 1000;
const COLUMNS: usize = 64;

fn rows(bytes: &[u8], xlsx: bool) -> Result<Vec<Vec<String>>> {
    ensure!(bytes.len() <= 8 * 1024 * 1024, "list too large");
    let mut rows: Vec<Vec<String>> = Vec::new();
    if xlsx {
        // Stream sparse cells. A stray formatted cell at the end of the sheet
        // must never allocate a rectangular range spanning the whole workbook.
        let archive = zip::ZipArchive::new(Cursor::new(bytes))?;
        ensure!(
            archive
                .decompressed_size()
                .is_some_and(|size| size <= 64 * 1024 * 1024),
            "workbook too large"
        );
        let mut book = Xlsx::new(Cursor::new(bytes))?;
        let name = book.sheet_names().into_iter().next().context("no sheet")?;
        let mut cells = book.worksheet_cells_reader(&name)?;
        let mut previous = None;
        let mut total = 0;
        while let Some(cell) = cells.next_cell()? {
            let (r, c) = cell.get_position();
            let v = Data::from(cell.get_value().clone());
            ensure!(!matches!(v, Data::Error(_)), "cell error");
            let value = v.to_string();
            if value.trim().is_empty() {
                continue;
            }
            total += value.len();
            ensure!(
                total <= 8 * 1024 * 1024 && c < COLUMNS as u32,
                "sheet too large"
            );
            if previous != Some(r) {
                ensure!(rows.len() <= LIMIT, "too many rows");
                rows.push(Vec::new());
                previous = Some(r);
            }
            let row = rows.last_mut().context("row")?;
            ensure!(row.len() <= c as usize, "unordered cells");
            row.resize(c as usize, String::new());
            row.push(value);
        }
    } else {
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .trim(csv::Trim::All)
            .from_reader(bytes);
        for record in reader.records() {
            let record = record?;
            ensure!(
                record.len() <= COLUMNS && rows.len() <= LIMIT,
                "list too large"
            );
            if record.iter().any(|v| !v.is_empty()) {
                rows.push(record.iter().map(String::from).collect());
            }
        }
    }
    ensure!(rows.len() > 1, "no people");
    Ok(rows)
}

#[derive(Default)]
struct Person {
    name: String,
    title: String,
    manager: String,
    photo: String,
    page: String,
    shape: String,
    assistant: bool,
    hide: bool,
    children: Vec<usize>,
}

fn flag(value: &str) -> Result<bool> {
    match value.to_ascii_lowercase().as_str() {
        "" | "0" | "false" | "no" | "لا" => Ok(false),
        "1" | "true" | "yes" | "نعم" => Ok(true),
        _ => bail!("expected yes or no"),
    }
}

fn people(rows: Vec<Vec<String>>) -> Result<Vec<Person>> {
    let mut columns = HashMap::new();
    for (i, v) in rows[0].iter().enumerate() {
        let key = v.trim().to_ascii_lowercase();
        let key = match key.as_str() {
            "الاسم" => "name",
            "المسمى الوظيفي" | "المسمى" => "title",
            "المدير" => "manager",
            "الصورة" => "photo",
            "مساعد" => "assistant",
            "إخفاء" => "hide",
            "الشكل" => "shape",
            "الصفحة" => "page",
            "" => continue,
            other => other,
        };
        ensure!(
            columns.insert(key.to_owned(), i).is_none(),
            "duplicate column"
        );
    }
    ensure!(
        columns.contains_key("name") && columns.contains_key("manager"),
        "missing columns"
    );
    let mut people = Vec::new();
    let mut names = HashMap::new();
    for row in &rows[1..] {
        let get = |key: &str| {
            columns
                .get(key)
                .and_then(|&i| row.get(i))
                .map_or("", |s| s.trim())
        };
        let p = Person {
            name: get("name").into(),
            title: get("title").into(),
            manager: get("manager").into(),
            photo: get("photo").into(),
            page: get("page").into(),
            shape: get("shape").to_ascii_lowercase(),
            assistant: flag(get("assistant"))?,
            hide: flag(get("hide"))?,
            ..Default::default()
        };
        ensure!(
            !p.name.is_empty() && names.insert(p.name.clone(), people.len()).is_none(),
            "missing or duplicate person"
        );
        ensure!(
            [&p.name, &p.manager, &p.title, &p.page, &p.photo, &p.shape]
                .iter()
                .all(|s| s.len() <= 1024
                    && s.chars()
                        .all(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))),
            "invalid field"
        );
        ensure!(
            p.photo.is_empty()
                || (!p.photo.contains(['/', '\\', ':']) && !matches!(p.photo.as_str(), "." | "..")),
            "expected a local photo name"
        );
        people.push(p);
    }
    for i in 0..people.len() {
        if !people[i].manager.is_empty() {
            let parent = *names.get(&people[i].manager).context("unknown manager")?;
            people[parent].children.push(i);
        }
    }
    Ok(people)
}

impl Person {
    fn kind(&self) -> Result<NodeKind> {
        Ok(match self.shape.as_str() {
            "" | "rounded" | "مستدير" => NodeKind::RoundedRect,
            "rectangle" | "مستطيل" => NodeKind::Rectangle,
            "ellipse" | "بيضاوي" => NodeKind::Ellipse,
            _ => bail!("unknown shape"),
        })
    }
    fn label(&self, rtl: bool) -> String {
        let mut label = self.name.clone();
        if !self.title.is_empty() {
            label.push('\n');
            label.push_str(&self.title);
        }
        if self.assistant {
            label.push_str(if rtl { "\nمساعد" } else { "\nAssistant" });
        }
        label
    }
    fn data(&self, rtl: bool) -> CellData {
        let entries: [(&str, &str); 8] = [
            ("name", &self.name),
            ("title", &self.title),
            ("manager", &self.manager),
            ("photo", &self.photo),
            ("shape", &self.shape),
            ("page", &self.page),
            ("assistant", if self.assistant { "yes" } else { "no" }),
            ("hide", if self.hide { "yes" } else { "no" }),
        ];
        let mut entries: Vec<(String, String)> = entries
            .into_iter()
            .map(|(k, v)| (k.into(), v.to_owned()))
            .collect();
        if !self.manager.is_empty() {
            let relation = if rtl { "المدير" } else { "Reports to" };
            entries.push(("description".into(), format!("{relation} {}", self.manager)));
        }
        CellData {
            fills: false,
            entries,
        }
    }
}

// Walk from roots in source order. Validate even collapsed branches, and
// inherit a page from the manager unless the row starts another page.
fn forest(people: &mut [Person], default: &str) -> Result<Vec<String>> {
    let mut queue = VecDeque::new();
    for (i, p) in people.iter_mut().enumerate() {
        if p.manager.is_empty() {
            if p.page.is_empty() {
                p.page = default.into();
            }
            queue.push_back((i, false));
        }
    }
    let mut seen = 0;
    let mut pages = Vec::new();
    while let Some((i, hidden)) = queue.pop_front() {
        seen += 1;
        let page = people[i].page.clone();
        if hidden {
            people[i].page.clear();
        } else if !pages.contains(&page) {
            pages.push(page.clone());
        }
        let mut children = std::mem::take(&mut people[i].children);
        children.sort_by_key(|&j| !people[j].assistant);
        for &j in &children {
            if people[j].page.is_empty() {
                people[j].page = page.clone();
            }
            queue.push_back((j, hidden || people[i].hide));
        }
        people[i].children = children;
    }
    ensure!(seen == people.len(), "reporting cycle");
    Ok(pages)
}

impl DiagramPage {
    fn chart(&self) -> Option<&str> {
        self.data.as_ref()?.value(CHART).filter(|v| !v.is_empty())
    }
    /// Select only people. Moving a card already moves its attached photo.
    pub fn org_team(&self, id: u64) -> Option<Vec<u64>> {
        self.chart()?;
        let mut children: HashMap<&str, Vec<(&str, u64)>> = HashMap::new();
        let mut root = None;
        for node in &self.nodes {
            let Some(data) = &node.data else { continue };
            let Some(name) = data.value("name") else {
                continue;
            };
            if node.id == id {
                root = Some(name);
            }
            if let Some(manager) = data.value("manager") {
                children.entry(manager).or_default().push((name, node.id));
            }
        }
        let mut team = vec![id];
        let mut queue = vec![root?];
        while let Some(name) = queue.pop() {
            for (child, id) in children.remove(name).unwrap_or_default() {
                if !team.contains(&id) {
                    team.push(id);
                    queue.push(child);
                }
            }
        }
        Some(team)
    }
}

type Placement = (Vec<(usize, Box2)>, f32, f32);

/// Give each leaf a row, then centre each manager on their reports. Keep
/// different branches contiguous even when the input is sorted by name.
fn positions(people: &[Person], page: &str, rtl: bool) -> Result<Placement> {
    let mut stack = Vec::new();
    for (i, p) in people.iter().enumerate().rev() {
        if p.page == page
            && !people
                .iter()
                .any(|parent| parent.page == page && parent.name == p.manager)
        {
            stack.push((i, 0usize, false));
        }
    }
    let mut y = vec![0.; people.len()];
    let mut row = 0.;
    let mut slots = Vec::new();
    let mut widths = vec![0f32; people.len()];
    let mut order = Vec::new();
    while let Some((i, depth, done)) = stack.pop() {
        let p = &people[i];
        let mut reports = p
            .children
            .iter()
            .copied()
            .filter(|&j| people[j].page == page);
        if done {
            y[i] = if let Some(first) = reports.next() {
                (y[first] + y[reports.next_back().unwrap_or(first)]) / 2.
            } else {
                let top = row;
                row += 176.;
                top
            };
            continue;
        }
        let chars = p
            .label(rtl)
            .lines()
            .map(|s| s.chars().count())
            .max()
            .unwrap_or(0);
        let width = (chars as f32 * 17. + 52.).max(210.);
        widths[depth] = widths[depth].max(width);
        order.push((i, depth, width));
        stack.push((i, depth, true));
        stack.extend(reports.rev().map(|j| (j, depth + 1, false)));
    }
    let mut width = 32.;
    for w in widths.into_iter().take_while(|&w| w > 0.) {
        slots.push(width);
        width += w + 72.;
    }
    let height = row + 32.;
    validate_size(width, height)?;
    let boxes = order
        .into_iter()
        .map(|(i, d, w)| {
            let x = if rtl { width - slots[d] - w } else { slots[d] };
            (i, Box2::new(x, y[i] + 32., w, 92.))
        })
        .collect();
    Ok((boxes, width, height))
}

impl DiagramSession {
    /// The caller chooses the list again on refresh. No absolute paths are
    /// saved, and opening a diagram never performs any external file reads.
    pub fn org_chart(
        &mut self,
        page: usize,
        bytes: &[u8],
        xlsx: bool,
        rtl: bool,
        refresh: bool,
        mut read: impl FnMut(&str) -> Result<Photo>,
    ) -> Result<usize> {
        ensure!(!self.locked(), "locked diagram");
        let current = self.pages.get(page).context("page")?;
        let mut people = people(rows(bytes, xlsx)?)?;
        let pages = forest(
            &mut people,
            if rtl {
                "الهيكل التنظيمي"
            } else {
                "Organization"
            },
        )?;
        let mut trial = self.without_history();
        let mut index = trial.pages.len();
        let key = if refresh {
            let key = current.chart().context("select a chart page")?;
            for (i, p) in self
                .pages
                .iter()
                .enumerate()
                .filter(|(_, p)| p.chart() == Some(key))
            {
                ensure!(
                    !p.has_locked()
                        && p.layers.iter().all(Layer::editable)
                        && p.hidden_cells() == 0,
                    "protected page"
                );
                index = index.min(i);
            }
            trial.pages.retain(|p| p.chart() != Some(key));
            key.to_owned()
        } else {
            (1..=MAX_PAGES + 1)
                .map(|n| n.to_string())
                .find(|k| self.pages.iter().all(|p| p.chart() != Some(k.as_str())))
                .context("chart identifier")?
        };
        ensure!(trial.pages.len() + pages.len() <= MAX_PAGES, "page limit");
        let start = trial.pages.len();
        let (out_port, in_port) = if rtl {
            crate::layout::Layout::RightToLeft
        } else {
            crate::layout::Layout::LeftToRight
        }
        .ports();
        for name in pages {
            let (boxes, w, h) = positions(&people, &name, rtl)?;
            let idx = trial.add_page(&name, w, h)?;
            trial.pages[idx].data = Some(
                CellData {
                    fills: false,
                    entries: vec![(CHART.into(), key.clone())],
                }
                .into(),
            );
            let mut ids = HashMap::<&str, u64>::new();
            for (i, b) in boxes {
                let p = &people[i];
                let id = trial.alloc_id();
                let mut node = DiagramNode::fresh(id, p.kind()?, b, p.label(rtl), 0);
                node.data = Some(p.data(rtl).into());
                if p.assistant {
                    node.stroke = [111, 78, 178, 255];
                    node.fill = Some([243, 238, 255, 255]);
                }
                trial.pages[idx].nodes.push(node);
                ids.insert(p.name.as_str(), id);
                if !p.photo.is_empty() {
                    let photo = read(&p.photo)?.portrait()?;
                    let (pw, ph) = photo.placed();
                    let scale = 64. / pw.max(ph);
                    let (pw, ph) = (pw * scale, ph * scale);
                    let mut picture = photo.document()?.pages.remove(0).nodes.remove(0);
                    picture.id = trial.alloc_id();
                    picture.group_id = Some(id);
                    picture.local_position = None;
                    picture.bounds = Box2::new(b.x + (b.w - pw) / 2., b.y + b.h + 4., pw, ph);
                    trial.pages[idx].nodes.push(picture);
                }
                if let Some(&manager) = ids.get(p.manager.as_str()) {
                    let mut edge = trial.pages[idx].draft(
                        0,
                        Terminal::Node(manager, out_port),
                        Terminal::Node(id, in_port),
                        RouteKind::RightAngled,
                    );
                    edge.id = trial.alloc_id();
                    trial.pages[idx].edges.push(edge);
                }
            }
        }
        let count = trial.pages.len() - start;
        trial.pages[index..].rotate_right(count);
        ensure!(
            session_text_bytes(&trial.pages) <= MAX_SESSION_TEXT_BYTES,
            "text budget"
        );
        // Validate the combined picture and reader limits before committing.
        crate::write::write_drawio(&trial)?;
        self.checkpoint();
        self.pages = trial.pages;
        self.next_id = trial.next_id;
        Ok(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn assistants_first_and_hidden_branches_do_not_load_photos() {
        let mut session = DiagramSession::new_blank(800., 600.).unwrap();
        let csv = b"name,manager,assistant,hide,photo\nBoss,,,,\nA,Boss,,yes,\nB,Boss,yes,,\nC,A,,,ignored.png";
        session
            .org_chart(0, csv, false, false, false, |_| panic!())
            .unwrap();
        let nodes = &session.pages()[1].nodes;
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[1].label, "B\nAssistant");
        assert!(nodes[1].bounds.y < nodes[2].bounds.y);
    }
    #[test]
    fn long_names_expand_their_column_and_mirror_without_truncation() {
        let name = "عبد الرحمن ".repeat(12);
        let input = format!("name,manager\n{name},\nAli,{name}");
        let mut list = people(rows(input.as_bytes(), false).unwrap()).unwrap();
        forest(&mut list, "Chart").unwrap();
        let (left, w, _) = positions(&list, "Chart", false).unwrap();
        let (right, _, _) = positions(&list, "Chart", true).unwrap();
        assert!(left[0].1.w > 1000.);
        assert_eq!(left[0].1.x + left[0].1.w + right[0].1.x, w);
        assert_eq!(list[0].label(true), name.trim());
    }
}
