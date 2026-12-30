// SPDX-License-Identifier: MPL-2.0
//! Keep the association between the Visio sheets and the painted items.
//! The viewer sees the original paint order. Hidden ink is only used for copies.
use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisioPage {
    /// Foreground page ID, independent of the order of the manifest.
    pub(crate) page_id: Option<u32>,
    pub(crate) glue: HashMap<(usize, u32, bool), (u32, Option<u32>)>,
    pub background: bool,
    pub backgrounds: Vec<String>,
    pub scale: f64,
    pub layers: Vec<VisioLayer>,
    pub shapes: Vec<VisioShape>,
    /// Index of the source page's first layer for each comment.
    pub(crate) note_sources: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VisioLayer {
    pub index: Option<u32>,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub print: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VisioShape {
    pub(crate) parent: Option<usize>,
    pub(crate) group: bool,
    pub id: Option<u32>,
    pub layer: usize,
    pub bounds: Box2,
    pub data: crate::edit::CellData,
    pub(crate) ink: Vec<usize>,
    pub(crate) hidden: Vec<Item>,
    pub(crate) source: usize,
    pub(crate) connections: BTreeMap<u32, (f32, f32)>,
    pub(crate) route: Option<connectors::Route>,
}

fn value<'a>(n: Node<'a, '_>, key: &str) -> Option<&'a str> {
    field(n, key).or_else(|| {
        n.children()
            .find(|c| field(*c, "N") == Some(key) || tag(*c) == key)
            .and_then(|c| field(c, "V").or_else(|| c.text()))
    })
}

pub(super) fn layers(sheet: Option<Node>) -> Vec<VisioLayer> {
    let mut result = vec![];
    for section in sheet.into_iter().flat_map(|s| s.children()) {
        let rows = section.children().filter(|r| {
            tag(*r) == "Layer" || (field(section, "N") == Some("Layer") && tag(*r) == "Row")
        });
        for row in std::iter::once(section)
            .filter(|s| tag(*s) == "Layer")
            .chain(rows)
        {
            let Some(index) = field(row, "IX").and_then(|s| s.parse().ok()) else {
                continue;
            };
            let on = |key, default| {
                value(row, key).map_or(default, |s| !matches!(s, "0" | "false" | "FALSE"))
            };
            result.push(VisioLayer {
                index: Some(index),
                name: value(row, "Name")
                    .or_else(|| value(row, "NameU"))
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Layer {index}")),
                visible: on("Visible", true),
                locked: on("Lock", false),
                print: on("Print", true),
            });
        }
    }
    result
}

impl State {
    pub(super) fn begin_source(&mut self, page: &PageInfo, behind: bool) {
        self.layer_map.clear();
        self.default_layer = self.records.layers.len();

        if behind {
            self.records
                .backgrounds
                .push(page.name.chars().take(128).collect());
        }
        self.records.layers.push(VisioLayer {
            index: None,
            name: if behind {
                page.name.chars().take(128).collect()
            } else {
                String::new()
            },
            visible: true,
            locked: behind,
            print: true,
        });
        for layer in &page.layers {
            if self.records.layers.len() >= 1024
                || self.metadata_bytes + layer.name.len() > TEXT_BYTES
            {
                self.name(Part::VisioData, "");
                break;
            }
            self.metadata_bytes += layer.name.len();
            let index = self.records.layers.len();
            self.layer_map.insert(layer.index.unwrap(), index);
            self.records.layers.push(layer.clone());
        }
    }

    pub(super) fn record(
        &mut self,
        node: Node,
        sheet: &Sheet,
        members: &str,
        parent: Option<usize>,
        place: &Place,
    ) {
        let Place {
            map,
            size: (w, h),
            names,
            ..
        } = *place;
        let mut assigned = members
            .split(';')
            .filter_map(|s| self.layer_map.get(&s.trim().parse::<u32>().ok()?).copied());
        // Visio paints a member if any of its layers is visible. Choose
        // that layer as the draw.io parent and keep the entire membership.
        let first = assigned.next().unwrap_or(self.default_layer);
        let layer = if let Some(p) =
            parent.filter(|&p| !self.records.layers[p].visible || members.is_empty())
        {
            p
        } else if self.records.layers[first].visible {
            first
        } else {
            assigned
                .find(|&i| self.records.layers[i].visible)
                .unwrap_or(first)
        };
        let corners = [(0., 0.), (w, 0.), (0., h), (w, h)].map(|point| map.at(point));
        let (mut x, mut y) = corners[0];
        let (mut right, mut bottom) = (x, y);
        for (u, v) in corners {
            x = x.min(u);
            y = y.min(v);
            right = right.max(u);
            bottom = bottom.max(v);
        }
        let mut lost = false;
        let mut rows_lost = false;
        let mut link_lost = false;
        let mut data = crate::edit::CellData::default();
        let mut put = |key: &str, s: &str| {
            if !s.is_empty()
                && s.len() <= 16384
                && self.metadata_bytes + s.len() + key.len() <= TEXT_BYTES
                && data.entries.len() < 200
            {
                self.metadata_bytes += s.len() + key.len();
                data.entries.push((key.into(), s.into()));
            } else if !s.is_empty() {
                lost = true;
            }
        };
        put("visioLayers", members);
        put("visioShape", field(node, "ID").unwrap_or_default());
        put("visioName", sheet.name);
        if let Some(text) = sheet.text {
            put("description", &written(text, 4096, Some(sheet)).text);
        }
        let mut property = 0;
        let mut links = 0;
        let mut seen = HashSet::new();
        for (source, _) in &sheet.chain {
            for section in source.children().filter(|s| s.is_element()) {
                let kind = field(section, "N")
                    .filter(|_| tag(section) == "Section")
                    .unwrap_or_else(|| tag(section));
                if !matches!(kind, "Property" | "Hyperlink" | "Hyperlinks") {
                    continue;
                }
                let direct = tag(section) == "Hyperlink";
                let rows = std::iter::once(section).filter(|_| direct).chain(
                    section
                        .children()
                        .filter(|r| matches!(tag(*r), "Row" | "Hyperlink")),
                );
                for (at, row) in rows.enumerate() {
                    if at >= 200 {
                        rows_lost = true;
                        break;
                    }
                    self.work += row.children().count() + 1;
                    if self.work >= WORK {
                        rows_lost = true;
                        break;
                    }
                    if let Some(key) = field(row, "N").or_else(|| field(row, "IX"))
                        && !seen.insert((kind, key))
                    {
                        continue;
                    }
                    if field(row, "Del") == Some("1") {
                        continue;
                    }
                    let get = |key| value(row, key).unwrap_or_default();
                    if kind == "Property" {
                        property += 1;
                        let label = value(row, "Label")
                            .or_else(|| field(row, "N"))
                            .unwrap_or_default();
                        put(&format!("visioLabel{property}"), label);
                        put(&format!("visioPrompt{property}"), get("Prompt"));
                        put(&format!("visioValue{property}"), get("Value"));
                    } else {
                        let (address, sub, hint) = (
                            get("Address").trim(),
                            get("SubAddress").trim(),
                            get("Description"),
                        );
                        if address.is_empty() && sub.is_empty() && hint.is_empty() {
                            continue;
                        }
                        links += 1;
                        put(&format!("visioAddress{links}"), address);
                        put(&format!("visioSubAddress{links}"), sub);
                        if links > 1 {
                            put(&format!("visioHint{links}"), hint);
                            continue;
                        }
                        put("tooltip", hint);
                        let page = sub
                            .trim_start_matches('#')
                            .split('!')
                            .next()
                            .unwrap_or("")
                            .trim_matches(['\'', '"']);
                        if address.is_empty() {
                            if let Some(at) = self.destinations.get(page) {
                                put("link", &format!("data:page/id,visio-{at}"));
                            } else if !sub.is_empty() {
                                link_lost = true;
                            }
                        } else if address.len() <= 4096
                            && (address.starts_with("https://")
                                || address.starts_with("http://")
                                || address.starts_with("mailto:"))
                        {
                            put("link", address);
                        } else {
                            link_lost = true;
                        }
                    }
                }
            }
        }
        if lost || rows_lost {
            self.name(Part::VisioData, sheet.name);
        }
        if link_lost {
            self.name(Part::VisioLink, sheet.name);
        }
        // Normalize before rounding to canvas precision. Subtracting two
        // rounded page coordinates can turn a side midpoint into a custom port.
        let width = (right - x).max(1.);
        let height = (bottom - y).max(1.);
        let bounds = Box2::new(x as f32, y as f32, width as f32, height as f32);
        let connections = sheet
            .connections()
            .filter_map(|(&ix, row)| {
                let read = |key: &str| row.cells.get(key)?.length(names);
                let p = map.at((read("X")?, read("Y")?));
                // The editable copy uses the transformed box, including flips and groups.
                in_reach(p).then_some((ix, single(((p.0 - x) / width, (p.1 - y) / height))))
            })
            .collect();
        self.records.shapes.push(VisioShape {
            group: false,
            parent: None,
            id: field(node, "ID").and_then(|s| s.parse().ok()),
            layer,
            bounds,
            connections,
            route: None,
            data,
            ink: vec![],
            hidden: vec![],
            source: self.default_layer,
        });
    }

    pub(super) fn finish_page(&mut self, page: &mut Page) {
        for (item, owner) in self.items.drain(..).zip(self.owners.drain(..)) {
            if let Some(shape) = self.records.shapes.get_mut(owner) {
                if !self.records.layers[shape.layer].visible {
                    shape.hidden.push(item);
                    continue;
                }
                shape.ink.push(page.items.len());
            }
            page.items.push(item);
        }
        for (i, shape) in self.records.shapes.iter().enumerate() {
            if !self.records.layers[shape.layer].visible {
                continue;
            }
            let link = shape.data.value("link").unwrap_or_default();
            let hint = shape.data.value("tooltip").unwrap_or_default();
            if !link.is_empty() || !hint.is_empty() {
                page.targets.push(CellTarget {
                    id: format!("s{i}"),
                    bounds: shape.bounds,
                    line: vec![],
                    link: link.into(),
                    hint: hint.into(),
                });
                if !link.is_empty() {
                    page.links.push((shape.bounds, link.into()));
                }
            }
        }
        page.visio = Some(Arc::new(std::mem::take(&mut self.records)));
    }
}
