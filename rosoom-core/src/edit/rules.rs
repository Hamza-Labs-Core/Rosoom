// SPDX-License-Identifier: MPL-2.0
//! Built-in diagram rule checker for Flowcharts and BPMN (#124):
//! detects unconnected connectors, steps without entry or exit, decisions and
//! gateways without branch labels or with a single branch, start events with
//! incoming edges, end events with outgoing edges, and unlabelled shapes.
//!
//! BPMN 2.0 also says which flows go where: sequence flows stay in their pool
//! and message flows leave it, an event-based gateway leads to events, and a
//! boundary event only starts a flow. Those checks look at BPMN alone, so that
//! dashed lines and lanes of other diagrams stay free.
//!
//! Per-cell and per-rule ignores persist cleanly in `.drawio` `<object>`
//! attributes without breaking draw.io compatibility.
use super::state::Hidden;
use super::*;
use crate::formats::drawio;
use std::collections::{BTreeSet, HashMap, HashSet};

pub(crate) const PAGE_IGNORED_KEY: &str = "rosoomIgnoredRules";
pub(crate) const CELL_IGNORED_KEY: &str = "rosoomIgnore";

/// Built-in Flowchart and BPMN validation rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagramRule {
    LooseConnector,
    StepWithoutEntry,
    StepWithoutExit,
    GatewayMissingBranchLabels,
    GatewaySingleBranch,
    StartWithIncoming,
    EndWithOutgoing,
    UnlabelledShape,
    SequenceFlowAcrossPools,
    MessageFlowInsidePool,
    EventGatewayTarget,
    BoundaryWithIncoming,
    CompensationSequenceFlow,
    EmptyContainer,
}

impl DiagramRule {
    pub const ALL: [Self; 14] = [
        Self::LooseConnector,
        Self::StepWithoutEntry,
        Self::StepWithoutExit,
        Self::GatewayMissingBranchLabels,
        Self::GatewaySingleBranch,
        Self::StartWithIncoming,
        Self::EndWithOutgoing,
        Self::UnlabelledShape,
        Self::SequenceFlowAcrossPools,
        Self::MessageFlowInsidePool,
        Self::EventGatewayTarget,
        Self::BoundaryWithIncoming,
        Self::CompensationSequenceFlow,
        Self::EmptyContainer,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::LooseConnector => "loose-connector",
            Self::StepWithoutEntry => "no-entry",
            Self::StepWithoutExit => "no-exit",
            Self::GatewayMissingBranchLabels => "gateway-labels",
            Self::GatewaySingleBranch => "gateway-branches",
            Self::StartWithIncoming => "start-incoming",
            Self::EndWithOutgoing => "end-outgoing",
            Self::UnlabelledShape => "unlabelled-shape",
            Self::SequenceFlowAcrossPools => "sequence-across-pools",
            Self::MessageFlowInsidePool => "message-inside-pool",
            Self::EventGatewayTarget => "event-gateway-target",
            Self::BoundaryWithIncoming => "boundary-incoming",
            Self::CompensationSequenceFlow => "compensation-sequence",
            Self::EmptyContainer => "empty-container",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        let trimmed = code.trim();
        Self::ALL.into_iter().find(|r| r.code() == trimmed)
    }

    pub fn name(self, rtl: bool) -> &'static str {
        match (self, rtl) {
            (Self::LooseConnector, false) => "Unconnected connector",
            (Self::LooseConnector, true) => "موصل غير متصل",
            (Self::StepWithoutEntry, false) => "Step without incoming connection",
            (Self::StepWithoutEntry, true) => "خطوة بلا موصل وارد",
            (Self::StepWithoutExit, false) => "Step without outgoing connection",
            (Self::StepWithoutExit, true) => "خطوة بلا موصل صادر",
            (Self::GatewayMissingBranchLabels, false) => "Decision branches missing labels",
            (Self::GatewayMissingBranchLabels, true) => "تفرعات قرار بلا تسميات",
            (Self::GatewaySingleBranch, false) => "Decision or gateway with only one branch",
            (Self::GatewaySingleBranch, true) => "قرار أو بوابة بفرع واحد فقط",
            (Self::StartWithIncoming, false) => "Start event with incoming connection",
            (Self::StartWithIncoming, true) => "حدث بداية له موصل وارد",
            (Self::EndWithOutgoing, false) => "End event with outgoing connection",
            (Self::EndWithOutgoing, true) => "حدث نهاية له موصل صادر",
            (Self::UnlabelledShape, false) => "Shape without a label",
            (Self::UnlabelledShape, true) => "شكل بلا تسمية",
            (Self::SequenceFlowAcrossPools, false) => "Sequence flow between pools",
            (Self::SequenceFlowAcrossPools, true) => "تدفق تسلسلي بين حوضين",
            (Self::MessageFlowInsidePool, false) => "Message flow inside one pool",
            (Self::MessageFlowInsidePool, true) => "تدفق رسائل داخل حوض واحد",
            (Self::EventGatewayTarget, false) => "Event-based gateway with a wrong target",
            (Self::EventGatewayTarget, true) => "بوابة أحداث تؤدي إلى هدف غير صالح",
            (Self::BoundaryWithIncoming, false) => "Boundary event with incoming flow",
            (Self::BoundaryWithIncoming, true) => "حدث حدّي له تدفق وارد",
            (Self::CompensationSequenceFlow, false) => "Compensation event with sequence flow",
            (Self::CompensationSequenceFlow, true) => "حدث تعويض يخرج منه تدفق تسلسلي",
            (Self::EmptyContainer, false) => "Empty pool or sub-process",
            (Self::EmptyContainer, true) => "حوض أو عملية فرعية بلا محتوى",
        }
    }
}

/// A single rule violation on a shape or connector, with bilingual EN/AR text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleFinding {
    pub page: usize,
    pub cell: Cell,
    pub rule: DiagramRule,
    pub subject: String,
    pub message_en: String,
    pub message_ar: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FlowRole {
    StartEvent,
    EndEvent,
    IntermediateEvent,
    BoundaryEvent,
    Terminator,
    Gateway { parallel: bool, is_start: bool },
    DataArtifact,
    Step,
}

fn parse_rule_list(raw: Option<&str>) -> BTreeSet<DiagramRule> {
    raw.into_iter()
        .flat_map(|s| s.split(|c: char| c == ',' || c.is_whitespace()))
        .filter_map(DiagramRule::from_code)
        .collect()
}

fn format_rule_list(set: &BTreeSet<DiagramRule>) -> Option<String> {
    if set.is_empty() {
        None
    } else {
        Some(set.iter().map(|r| r.code()).collect::<Vec<_>>().join(","))
    }
}

fn is_start_word(label: &str) -> bool {
    let t = label.trim().to_lowercase();
    matches!(t.as_str(), "start" | "begin" | "بداية" | "البداية" | "ابدأ")
}

fn is_end_word(label: &str) -> bool {
    let t = label.trim().to_lowercase();
    matches!(
        t.as_str(),
        "end" | "stop" | "finish" | "done" | "نهاية" | "النهاية" | "انتهاء"
    )
}

fn classify_node(node: &DiagramNode, container_ids: &HashSet<u64>) -> Option<FlowRole> {
    if node.group
        || steps::is_graphic_ornament(node)
        || steps::is_legend_node(node)
        || table::is_part(node)
        || node.kind == NodeKind::TextBox
    {
        return None;
    }
    let style: &str = if node.source_style.is_empty() {
        node.kind.drawio_style()
    } else {
        &node.source_style
    };
    let key = crate::shapes::key(style);
    if matches!(
        key,
        "text"
            | "group"
            | "note"
            | "note2"
            | "umlComment"
            | "curlyBracket"
            | "line"
            | "mxgraph.flowchart.annotation_1"
            | "mxgraph.flowchart.annotation_2"
    ) {
        return None;
    }
    // Exclude swimlanes, pools, frames, and actual parent containers, while keeping
    // leaf BPMN tasks (which carry `container=1` in draw.io's BPMN stencil).
    let is_bpmn_task = key.starts_with("mxgraph.bpmn.task");
    if node.frame.is_some()
        || node.takes_shapes()
        || node.source_style.lanes() != lane::Lanes::None
        || (container_ids.contains(&node.id) && (node.layout_container() || is_bpmn_task))
        || (!is_bpmn_task && style_value(&node.source_style, "container") == Some("1"))
    {
        return None;
    }

    let said = |k: &str| drawio::said(style, k).unwrap_or("");

    if key == "umlInitial" {
        return Some(FlowRole::StartEvent);
    }
    if matches!(key, "endState" | "umlFlowFinal") {
        return Some(FlowRole::EndEvent);
    }
    if key == "mxgraph.bpmn.event" {
        let outline = said("outline");
        let role = said("rosoomBpmn");
        if outline == "end" || matches!(role, "bpmnEnd" | "bpmnTerminate") {
            return Some(FlowRole::EndEvent);
        }
        if matches!(outline, "boundInt" | "boundNonint") {
            return Some(FlowRole::BoundaryEvent);
        }
        if matches!(outline, "" | "standard" | "eventInt" | "eventNonint")
            && role != "bpmnIntermediate"
        {
            return Some(FlowRole::StartEvent);
        }
        return Some(FlowRole::IntermediateEvent);
    }

    if node.kind == NodeKind::Diamond
        || matches!(
            key,
            "rhombus"
                | "mxgraph.bpmn.gateway2"
                | "umlChoice"
                | "umlFork"
                | "umlJoin"
                | "mxgraph.flowchart.parallel_mode"
        )
    {
        let role = said("rosoomBpmn");
        let gw = said("gwType");
        let outline = said("outline");
        let symbol = said("symbol");
        let parallel = matches!(
            key,
            "umlFork" | "umlJoin" | "mxgraph.flowchart.parallel_mode"
        ) || (key == "mxgraph.bpmn.gateway2"
            && (gw == "parallel"
                || symbol == "parallelMultiple"
                || (gw.is_empty()
                    && outline != "end"
                    && symbol.is_empty()
                    && !matches!(
                        role,
                        "bpmnXor" | "bpmnOr" | "bpmnComplex" | "bpmnBased" | "bpmnExclusiveStart"
                    ))));
        let is_start = matches!(role, "bpmnExclusiveStart" | "bpmnParallelStart")
            || (key == "mxgraph.bpmn.gateway2" && outline == "standard");
        return Some(FlowRole::Gateway { parallel, is_start });
    }

    if key == "mxgraph.flowchart.terminator" {
        if is_start_word(&node.label) {
            return Some(FlowRole::StartEvent);
        }
        if is_end_word(&node.label) {
            return Some(FlowRole::EndEvent);
        }
        return Some(FlowRole::Terminator);
    }
    if node.kind == NodeKind::Ellipse {
        if is_start_word(&node.label) {
            return Some(FlowRole::StartEvent);
        }
        if is_end_word(&node.label) {
            return Some(FlowRole::EndEvent);
        }
    }

    if matches!(key, "mxgraph.bpmn.data2" | "datastore") {
        return Some(FlowRole::DataArtifact);
    }

    Some(FlowRole::Step)
}

/// What a connector means in BPMN, by the way it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Sequence,
    Message,
    Association,
}

fn flow_of(edge: &DiagramEdge) -> Flow {
    match edge.stroke.dash[..] {
        [] => Flow::Sequence,
        // Dots, not dashes.
        [first, ..] if first <= edge.stroke.width.max(1.) * 1.6 => Flow::Association,
        _ => Flow::Message,
    }
}

/// The line starts with the circle that only a message flow has.
fn starts_as_message(edge: &DiagramEdge) -> bool {
    edge.stroke.start_arrow
        && matches!(
            edge.stroke.start_kind,
            crate::Arrow::Oval | crate::Arrow::Circle
        )
}

fn bpmn_key(node: &DiagramNode) -> Option<&str> {
    Some(crate::shapes::key(&node.source_style)).filter(|k| k.starts_with("mxgraph.bpmn."))
}

/// The pools of a page, and what is in them.
struct Pools<'a> {
    nodes: HashMap<u64, &'a DiagramNode>,
    /// The outermost lanes, each true once it is known to be a pool of BPMN.
    pools: HashMap<u64, bool>,
    /// Those that hold more than their own lanes.
    filled: HashSet<u64>,
}

impl<'a> Pools<'a> {
    fn of(page: &'a DiagramPage, hidden: &Hidden) -> Self {
        let mut out = Self {
            nodes: page.nodes.iter().map(|n| (n.id, n)).collect(),
            pools: HashMap::new(),
            filled: HashSet::new(),
        };
        for n in &page.nodes {
            if let Some(pool) = out.pool_of(n.id) {
                // A single lane can be a class or a list just as well.
                let lane = n.source_style.lanes() != lane::Lanes::None;
                let known = (lane && n.id != pool) || bpmn_key(n).is_some();
                *out.pools.entry(pool).or_default() |= known;
                if !lane && !n.group {
                    out.filled.insert(pool);
                }
            }
        }
        // A closed pool has nothing in it that tells what it is. What it sends
        // and receives does, and so do the steps at the other end, which can be
        // in a closed pool themselves.
        let mut closed = Vec::new();
        let mut linked: HashMap<u64, Vec<u64>> = HashMap::new();
        for e in &page.edges {
            let flow = flow_of(e);
            let (Some((from, _)), Some((to, _))) = (e.from_node, e.to_node) else {
                continue;
            };
            if flow == Flow::Association || page.layers[e.layer].hidden || e.hidden(hidden) {
                continue;
            }
            let mail = flow == Flow::Message && starts_as_message(e);
            for (id, other) in [(from, to), (to, from)] {
                if out.pools.get(&id) != Some(&false) || out.filled.contains(&id) {
                    continue;
                }
                if mail || out.side(other).is_some() {
                    closed.push(id);
                } else if let Some(pool) = out.pool_of(other) {
                    linked.entry(pool).or_default().push(id);
                }
            }
        }
        // Each one that is found tells about those that it is linked to.
        while let Some(id) = closed.pop() {
            out.pools.insert(id, true);
            closed.extend(linked.remove(&id).unwrap_or_default());
        }
        out
    }

    /// The outermost lane that a shape is in, or that it is.
    fn pool_of(&self, id: u64) -> Option<u64> {
        let (mut at, mut pool) = (Some(id), None);
        for _ in 0..64 {
            let Some(n) = at.and_then(|id| self.nodes.get(&id)) else {
                break;
            };
            if n.source_style.lanes() != lane::Lanes::None {
                pool = Some(n.id);
            }
            at = n.group_id;
        }
        pool
    }

    /// The pool of a step, or None inside when nobody has drawn one around it.
    /// None when this is no step of BPMN.
    fn side(&self, id: u64) -> Option<Option<u64>> {
        match self.pool_of(id) {
            Some(pool) => (self.pools.get(&pool) == Some(&true)).then_some(Some(pool)),
            None => bpmn_key(self.nodes.get(&id)?).map(|_| None),
        }
    }

    /// Are both ends steps of BPMN, of two different processes?
    fn apart(&self, from: u64, to: u64) -> bool {
        matches!((self.side(from), self.side(to)), (Some(a), Some(b)) if a != b)
    }

    /// A pool with nothing in it but lanes.
    fn is_closed(&self, id: u64) -> bool {
        self.pools.get(&id) == Some(&true) && !self.filled.contains(&id)
    }

    /// `pool_of` for both ends of a line, if both are in pools of BPMN.
    fn between(&self, from: u64, to: u64) -> Option<(u64, u64)> {
        let known = |id: u64| {
            self.pool_of(id)
                .filter(|pool| self.pools.get(pool) == Some(&true))
        };
        Some((known(from)?, known(to)?))
    }

    fn are_bpmn(&self, ids: [u64; 2]) -> bool {
        let steps = |id: &u64| self.nodes.get(id).is_some_and(|n| bpmn_key(n).is_some());
        ids.iter().all(steps)
    }
}

/// A gateway that waits for one of several events.
fn waits_for_events(node: &DiagramNode) -> bool {
    let said = |k: &str| drawio::said(&node.source_style, k).unwrap_or("");
    bpmn_key(node) == Some("mxgraph.bpmn.gateway2")
        && matches!(said("symbol"), "multiple" | "parallelMultiple")
        && matches!(said("gwType"), "" | "none")
}

fn is_receive_task(node: &DiagramNode) -> bool {
    bpmn_key(node) == Some("mxgraph.bpmn.task2")
        && drawio::said(&node.source_style, "taskMarker") == Some("receive")
}

/// Is this event on the border of the other shape?
fn is_attached(event: &DiagramNode, to: &DiagramNode) -> bool {
    let ((x, y), b) = (event.bounds.center(), to.bounds);
    let half = event.bounds.w.max(event.bounds.h) / 2.;
    let within =
        |by: f32| x >= b.x - by && x <= b.x + b.w + by && y >= b.y - by && y <= b.y + b.h + by;
    event.group_id == Some(to.id) || (within(half) && !within(-half))
}

/// Can an event-based gateway lead here?
fn can_be_awaited(node: &DiagramNode) -> bool {
    let said = |k: &str| drawio::said(&node.source_style, k).unwrap_or("");
    match bpmn_key(node) {
        Some("mxgraph.bpmn.event") => {
            said("outline") == "catching"
                && matches!(
                    said("symbol"),
                    "message" | "timer" | "conditional" | "signal" | "multiple"
                )
        }
        _ => is_receive_task(node),
    }
}

/// A sub-process that is drawn open. A closed one has a plus sign instead of
/// what is in it.
fn is_open_subprocess(node: &DiagramNode) -> bool {
    let said = |k: &str| drawio::said(&node.source_style, k).unwrap_or("");
    bpmn_key(node) == Some("mxgraph.bpmn.task2")
        && matches!(said("bpmnShapeType"), "subprocess" | "transaction")
        && said("isLoopSub") != "1"
}

fn is_closed_outline(edge: &DiagramEdge) -> bool {
    edge.from_node.is_none()
        && edge.to_node.is_none()
        && !edge.stroke.start_arrow
        && !edge.stroke.end_arrow
        && edge.from_point.is_some()
        && edge.from_point == edge.to_point
        && edge.waypoints.len() >= 2
}

fn short_subject(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect()
}

fn finding_messages(rule: DiagramRule, detail_count: usize) -> (String, String) {
    match rule {
        DiagramRule::LooseConnector => match detail_count {
            0 => (
                "Both ends of this connector are unattached.".into(),
                "طرفا هذا الموصل غير متصلين بأي شكل.".into(),
            ),
            1 => (
                "The start of this connector is unattached.".into(),
                "بداية هذا الموصل غير متصلة بشكل.".into(),
            ),
            _ => (
                "The target of this connector is unattached.".into(),
                "نهاية هذا الموصل غير متصلة بشكل.".into(),
            ),
        },
        DiagramRule::StepWithoutEntry => (
            "This step has no incoming connector.".into(),
            "ليس لهذه الخطوة موصل وارد.".into(),
        ),
        DiagramRule::StepWithoutExit => (
            "This step has no outgoing connector.".into(),
            "ليس لهذه الخطوة موصل صادر.".into(),
        ),
        DiagramRule::GatewayMissingBranchLabels => (
            format!("Outgoing decision branches need labels ({detail_count} missing)."),
            format!("تفرعات القرار الصادرة تحتاج إلى تسميات ({detail_count} بلا تسمية)."),
        ),
        DiagramRule::GatewaySingleBranch => (
            "This decision or gateway has only 1 outgoing branch.".into(),
            "لهذا القرار أو البوابة فرع صادر واحد فقط.".into(),
        ),
        DiagramRule::StartWithIncoming => (
            "A start event cannot have incoming connectors.".into(),
            "لا يجوز أن يدخل موصل وارد إلى حدث البداية.".into(),
        ),
        DiagramRule::EndWithOutgoing => (
            "An end event cannot have outgoing connectors.".into(),
            "لا يجوز أن يخرج موصل صادر من حدث النهاية.".into(),
        ),
        DiagramRule::UnlabelledShape => (
            "This shape has no label.".into(),
            "هذا الشكل بلا تسمية.".into(),
        ),
        DiagramRule::SequenceFlowAcrossPools => (
            "A sequence flow cannot leave its pool. Use a message flow between pools.".into(),
            "لا يخرج التدفق التسلسلي من حوضه. استخدم تدفق رسائل بين الأحواض.".into(),
        ),
        DiagramRule::MessageFlowInsidePool => (
            "A message flow connects two pools. Use a sequence flow inside one pool.".into(),
            "يربط تدفق الرسائل بين حوضين. استخدم تدفقًا تسلسليًا داخل الحوض الواحد.".into(),
        ),
        DiagramRule::EventGatewayTarget => (
            format!(
                "An event-based gateway leads to catching events, or to receive tasks in place of message events. Nothing else leads to them, and the tasks have no boundary events ({detail_count} wrong)."
            ),
            format!(
                "تؤدي بوابة الأحداث إلى أحداث التقاط، أو إلى مهام استقبال بدل أحداث الرسائل. ولا يؤدي إليها غير البوابة، ولا أحداث حدّية على المهام ({detail_count} مخالف)."
            ),
        ),
        DiagramRule::BoundaryWithIncoming => (
            "A boundary event cannot have incoming sequence flows.".into(),
            "لا يجوز أن يدخل تدفق تسلسلي إلى حدث حدّي.".into(),
        ),
        DiagramRule::CompensationSequenceFlow => (
            "A compensation event leads to its task by an association, not by a sequence flow."
                .into(),
            "يصل حدث التعويض إلى مهمته بارتباط، لا بتدفق تسلسلي.".into(),
        ),
        DiagramRule::EmptyContainer => (
            "This pool or sub-process has nothing in it.".into(),
            "لا يحتوي هذا الحوض أو العملية الفرعية على شيء.".into(),
        ),
    }
}

fn set_ignored_attr(entries: &mut Vec<(String, String)>, key: &str, rules: &BTreeSet<DiagramRule>) {
    match format_rule_list(rules) {
        Some(val) => {
            if let Some((_, existing)) = entries.iter_mut().find(|(k, _)| k == key) {
                *existing = val;
            } else {
                entries.push((key.to_owned(), val));
            }
        }
        None => entries.retain(|(k, _)| k != key),
    }
}

impl DiagramSession {
    /// Rules ignored across the entire `page`.
    pub fn ignored_rules(&self, page: usize) -> Vec<DiagramRule> {
        let Some(p) = self.pages.get(page) else {
            return Vec::new();
        };
        let raw = p.data.as_deref().and_then(|d| d.value(PAGE_IGNORED_KEY));
        parse_rule_list(raw).into_iter().collect()
    }

    /// Check `page` (or all pages when `None`) against Flowchart and BPMN rules,
    /// filtering out ignored rules and per-cell ignored findings.
    pub fn check_rules(&self, page: Option<usize>) -> Vec<RuleFinding> {
        let range = match page {
            Some(idx) if idx < self.pages.len() => idx..idx + 1,
            Some(_) => return Vec::new(),
            None => 0..self.pages.len(),
        };
        let mut findings = Vec::new();

        for p_idx in range {
            let shown = self.shown_page(p_idx);
            let page_ignored = parse_rule_list(
                shown
                    .data
                    .as_deref()
                    .and_then(|d| d.value(PAGE_IGNORED_KEY)),
            );
            let hidden = shown.hidden();
            let rtl = shown.is_rtl_flow();

            let visible_node_ids: HashSet<u64> = shown
                .nodes
                .iter()
                .filter(|n| !hidden.contains(&n.id))
                .map(|n| n.id)
                .collect();
            let container_ids: HashSet<u64> = shown
                .nodes
                .iter()
                .filter(|n| !hidden.contains(&n.id) && !steps::is_graphic_ornament(n))
                .filter_map(|n| n.group_id)
                .collect();

            let pools = Pools::of(&shown, &hidden);
            // Between two pools a message can come to a start and leave an end.
            let is_mail = |e: &&DiagramEdge| {
                flow_of(e) == Flow::Message
                    && e.from_node
                        .zip(e.to_node)
                        .is_some_and(|((from, _), (to, _))| pools.apart(from, to))
            };

            let mut incoming: HashMap<u64, Vec<&DiagramEdge>> = HashMap::new();
            let mut outgoing: HashMap<u64, Vec<&DiagramEdge>> = HashMap::new();

            // 1. Check visible connectors for loose/unattached endpoints.
            for edge in &shown.edges {
                if shown.layers[edge.layer].hidden
                    || edge.hidden(&hidden)
                    || is_closed_outline(edge)
                {
                    continue;
                }
                let cell_ignored =
                    parse_rule_list(edge.data.as_deref().and_then(|d| d.value(CELL_IGNORED_KEY)));
                let src = edge
                    .from_node
                    .map(|(id, _)| id)
                    .filter(|id| visible_node_ids.contains(id));
                let dst = edge
                    .to_node
                    .map(|(id, _)| id)
                    .filter(|id| visible_node_ids.contains(id));

                match (src, dst) {
                    (Some(u), Some(v)) => {
                        outgoing.entry(u).or_default().push(edge);
                        incoming.entry(v).or_default().push(edge);
                        let rule = match (flow_of(edge), pools.between(u, v)) {
                            (Flow::Sequence, Some((a, b))) if a != b => {
                                DiagramRule::SequenceFlowAcrossPools
                            }
                            // Also from a process that has no pool around it.
                            (Flow::Sequence, None)
                                if (pools.is_closed(u) || pools.is_closed(v))
                                    && pools.apart(u, v) =>
                            {
                                DiagramRule::SequenceFlowAcrossPools
                            }
                            (Flow::Message, Some((a, b)))
                                if a == b
                                    && (starts_as_message(edge) || pools.are_bpmn([u, v])) =>
                            {
                                DiagramRule::MessageFlowInsidePool
                            }
                            _ => continue,
                        };
                        if !page_ignored.contains(&rule) && !cell_ignored.contains(&rule) {
                            let (message_en, message_ar) = finding_messages(rule, 0);
                            findings.push(RuleFinding {
                                page: p_idx,
                                cell: Cell::Line(edge.id),
                                rule,
                                subject: short_subject(&edge.label),
                                message_en,
                                message_ar,
                            });
                        }
                    }
                    (s, t) => {
                        let rule = DiagramRule::LooseConnector;
                        if !page_ignored.contains(&rule) && !cell_ignored.contains(&rule) {
                            let which = match (s.is_some(), t.is_some()) {
                                (false, false) => 0,
                                (false, true) => 1,
                                _ => 2,
                            };
                            let (message_en, message_ar) = finding_messages(rule, which);
                            findings.push(RuleFinding {
                                page: p_idx,
                                cell: Cell::Line(edge.id),
                                rule,
                                subject: short_subject(&edge.label),
                                message_en,
                                message_ar,
                            });
                        }
                    }
                }
            }

            // 2. Check visible shapes in reading order.
            let mut ordered: Vec<&DiagramNode> = shown
                .nodes
                .iter()
                .filter(|n| !hidden.contains(&n.id))
                .collect();
            steps::sort_nodes_reading_order(&mut ordered, rtl);

            let on_borders: Vec<&DiagramNode> = ordered
                .iter()
                .copied()
                .filter(|n| classify_node(n, &container_ids) == Some(FlowRole::BoundaryEvent))
                .collect();
            let parents: HashSet<u64> = shown.nodes.iter().filter_map(|n| n.group_id).collect();
            for node in ordered {
                let role = classify_node(node, &container_ids);
                let in_edges = incoming.get(&node.id).map_or(&[][..], Vec::as_slice);
                let out_edges = outgoing.get(&node.id).map_or(&[][..], Vec::as_slice);
                // A pool that only sends and receives messages is a closed one.
                let is_pool = pools.pools.get(&node.id) == Some(&true);
                let empty = (is_pool
                    && !pools.filled.contains(&node.id)
                    && in_edges.is_empty()
                    && out_edges.is_empty())
                    || (is_open_subprocess(node) && !parents.contains(&node.id));
                if role.is_none() && !empty {
                    continue;
                }
                let cell_ignored =
                    parse_rule_list(node.data.as_deref().and_then(|d| d.value(CELL_IGNORED_KEY)));
                let subject = short_subject(&node.label);
                let mut emit = |rule: DiagramRule, detail: usize| {
                    if !page_ignored.contains(&rule) && !cell_ignored.contains(&rule) {
                        let (message_en, message_ar) = finding_messages(rule, detail);
                        findings.push(RuleFinding {
                            page: p_idx,
                            cell: Cell::Shape(node.id),
                            rule,
                            subject: subject.clone(),
                            message_en,
                            message_ar,
                        });
                    }
                };

                if empty {
                    emit(DiagramRule::EmptyContainer, 0);
                }
                let Some(role) = role else {
                    continue;
                };
                if node.label.trim().is_empty()
                    && node.picture.is_none()
                    && node.cloud_style.is_none()
                {
                    emit(DiagramRule::UnlabelledShape, 0);
                }

                let (in_n, out_n) = (in_edges.len(), out_edges.len());

                match role {
                    FlowRole::StartEvent => {
                        if !in_edges.iter().all(is_mail) {
                            emit(DiagramRule::StartWithIncoming, 0);
                        }
                        if out_n == 0 {
                            emit(DiagramRule::StepWithoutExit, 0);
                        }
                    }
                    FlowRole::EndEvent => {
                        if !out_edges.iter().all(is_mail) {
                            emit(DiagramRule::EndWithOutgoing, 0);
                        }
                        if in_n == 0 {
                            emit(DiagramRule::StepWithoutEntry, 0);
                        }
                    }
                    FlowRole::BoundaryEvent => {
                        if out_n == 0 {
                            emit(DiagramRule::StepWithoutExit, 0);
                        }
                        let sequence = |e: &&DiagramEdge| flow_of(e) == Flow::Sequence;
                        if in_edges.iter().any(sequence) {
                            emit(DiagramRule::BoundaryWithIncoming, 0);
                        }
                        if drawio::said(&node.source_style, "symbol") == Some("compensation")
                            && out_edges.iter().any(sequence)
                        {
                            emit(DiagramRule::CompensationSequenceFlow, 0);
                        }
                    }
                    FlowRole::Terminator => {
                        if in_n == 0 && out_n == 0 {
                            emit(DiagramRule::StepWithoutExit, 0);
                        }
                    }
                    FlowRole::DataArtifact => {}
                    FlowRole::Step | FlowRole::IntermediateEvent => {
                        if in_n == 0 {
                            emit(DiagramRule::StepWithoutEntry, 0);
                        }
                        // The task of a compensation event ends there.
                        let undoes = bpmn_key(node).is_some()
                            && in_n > 0
                            && in_edges.iter().all(|e| flow_of(e) == Flow::Association);
                        if out_n == 0 && !undoes {
                            emit(DiagramRule::StepWithoutExit, 0);
                        }
                    }
                    FlowRole::Gateway { parallel, is_start } => {
                        if is_start {
                            if in_n > 0 {
                                emit(DiagramRule::StartWithIncoming, 0);
                            }
                        } else if in_n == 0 {
                            emit(DiagramRule::StepWithoutEntry, 0);
                        }
                        if waits_for_events(node) {
                            let sequence = |e: &&&DiagramEdge| flow_of(e) == Flow::Sequence;
                            let next: BTreeSet<u64> = out_edges
                                .iter()
                                .filter(sequence)
                                .filter_map(|e| Some(e.to_node?.0))
                                .collect();
                            let next: Vec<&DiagramNode> = next
                                .iter()
                                .filter_map(|id| pools.nodes.get(id).copied())
                                .collect();
                            // The task and the event would wait for the same.
                            let messages = next.iter().any(|n| {
                                can_be_awaited(n)
                                    && drawio::said(&n.source_style, "symbol") == Some("message")
                                    && !is_receive_task(n)
                            });
                            let wrong = next
                                .iter()
                                .filter(|n| {
                                    let others = incoming
                                        .get(&n.id)
                                        .map_or(0, |all| all.iter().filter(sequence).count());
                                    let held = || on_borders.iter().any(|e| is_attached(e, n));
                                    !can_be_awaited(n)
                                        || others > 1
                                        || (is_receive_task(n) && (messages || held()))
                                })
                                .count();
                            if wrong > 0 {
                                emit(DiagramRule::EventGatewayTarget, wrong);
                            }
                        }
                        if out_n == 0 {
                            emit(DiagramRule::StepWithoutExit, 0);
                        } else if out_n == 1 && in_n <= 1 {
                            emit(DiagramRule::GatewaySingleBranch, 0);
                        } else if out_n >= 2 && !parallel && !waits_for_events(node) {
                            let missing = out_edges
                                .iter()
                                .filter(|e| {
                                    let labelled = !e.label.trim().is_empty()
                                        || e.labels.iter().any(|l| !l.text.trim().is_empty());
                                    let default_flow = e.stroke.start_arrow
                                        && matches!(
                                            e.stroke.start_kind,
                                            crate::Arrow::Dash | crate::Arrow::BaseDash
                                        );
                                    !labelled && !default_flow
                                })
                                .count();
                            if missing > 0 {
                                emit(DiagramRule::GatewayMissingBranchLabels, missing);
                            }
                        }
                    }
                }
            }
        }

        findings
    }

    /// Ignore a single `rule` violation on `cell`, persisting cleanly in `.drawio`.
    pub fn ignore_finding(&mut self, page: usize, cell: Cell, rule: DiagramRule) -> Result<bool> {
        ensure!(!self.locked(), "locked diagram");
        let id = match cell {
            Cell::Shape(id) | Cell::Line(id) => id,
        };
        let mut d = self.cell_data(page, id).context("no such cell")?;
        let mut rules = parse_rule_list(d.value(CELL_IGNORED_KEY));
        if !rules.insert(rule) {
            return Ok(false);
        }
        set_ignored_attr(&mut d.entries, CELL_IGNORED_KEY, &rules);
        self.set_data(
            page,
            DataChange {
                cell: Some((id, d)),
                ..Default::default()
            },
        )
    }

    /// Ignore an entire `rule` on `page`, persisting cleanly on cell `0` in `.drawio`.
    pub fn ignore_rule(&mut self, page: usize, rule: DiagramRule) -> Result<bool> {
        ensure!(!self.locked(), "locked diagram");
        ensure!(page < self.pages.len(), "page");
        let mut d = self.page_data(page);
        let mut rules = parse_rule_list(d.value(PAGE_IGNORED_KEY));
        if !rules.insert(rule) {
            return Ok(false);
        }
        set_ignored_attr(&mut d.entries, PAGE_IGNORED_KEY, &rules);
        self.set_data(
            page,
            DataChange {
                page: Some(d),
                ..Default::default()
            },
        )
    }

    /// Restore all ignored rules and per-cell ignored findings on `page` as one undo step.
    pub fn clear_ignored_rules(&mut self, page: usize) -> Result<bool> {
        ensure!(!self.locked(), "locked diagram");
        let p = self.pages.get(page).context("page")?;
        let mut trial = self.clone();
        let mut steps_count = 0usize;

        let mut p_data = trial.page_data(page);
        let before_len = p_data.entries.len();
        p_data.entries.retain(|(k, _)| k != PAGE_IGNORED_KEY);
        if p_data.entries.len() != before_len
            && trial.set_data(
                page,
                DataChange {
                    page: Some(p_data),
                    ..Default::default()
                },
            )?
        {
            steps_count += 1;
        }

        let cell_ids: Vec<u64> = p
            .nodes
            .iter()
            .map(|n| n.id)
            .chain(p.edges.iter().map(|e| e.id))
            .collect();
        for id in cell_ids {
            let Some(mut d) = trial.cell_data(page, id) else {
                continue;
            };
            let len = d.entries.len();
            d.entries.retain(|(k, _)| k != CELL_IGNORED_KEY);
            if d.entries.len() != len
                && trial.set_data(
                    page,
                    DataChange {
                        cell: Some((id, d)),
                        ..Default::default()
                    },
                )?
            {
                if steps_count > 0 {
                    trial.join_undo();
                }
                steps_count += 1;
            }
        }

        if steps_count > 0 {
            *self = trial;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}
