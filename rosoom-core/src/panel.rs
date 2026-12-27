// SPDX-License-Identifier: MPL-2.0
//! The window requests previews only for visible rows. Providers retain their
//! own icon data and handle installation outside the embedded viewer.
use crate::{
    Box2, Item, Page,
    shapes::{LIBRARY, geometry},
};
use anyhow::{Result, ensure};

use crate::{Fill, Transform, cloud::Icon, preset};
pub struct AvailableSet<'a> {
    pub id: &'a str,
    pub en: &'a str,
    pub ar: &'a str,
}
pub enum Row<'a> {
    Shape(&'static crate::shapes::Entry),
    Cloud(&'a Icon),
    GetOfficialSet(&'a AvailableSet<'a>),
}
pub(crate) fn normalize(s: &str) -> String {
    s.trim()
        .chars()
        .take(4096)
        .filter(|c| !matches!(c, 'ـ' | 'ً'..='ٟ' | '\u{0670}'))
        .map(|c| match c {
            'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
            'ة' => 'ه',
            'ى' => 'ي',
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}
fn aliases(key: &str) -> &'static str {
    match key {
        "cloud" => "network شبكة",
        "netWireless" => "wifi wi-fi لاسلكي",
        "netPrinter" | "netPhone" => "office مكتب",
        "netRack" | "netRackAr" => "rack units رف وحدات",
        k if crate::shapes::mockups::lines(k).is_some() => "wireframe mock-up ui واجهة نموذج",
        "c4Person" | "c4System" | "c4Container" | "c4Component" | "c4Boundary" | "c4Relation" => {
            "software architecture معمارية البرمجيات"
        }
        "dfdEntity" | "dfdProcess" | "dfdStore" | "dfdFlow" => "dfd threat model نمذجة التهديدات",
        "star" => "mxgraph.basic.star",
        "rectangle" => "box square rounded",
        "ellipse" => "circle oval",
        "rhombus" => "flowchart decision مخططات التدفق قرار",
        "cylinder3" => "db storage database قاعدة بيانات",
        "umlActor" => "uml actor user stickman",
        "umlClass" | "umlInterface" | "umlEnumeration" => {
            "class members methods attributes فئات خصائص دوال"
        }
        "umlActorLife" | "umlControlLife" | "umlBoundaryLife" | "umlEntityLife" | "umlSequence"
        | "umlLifeline" | "umlActivation" | "umlDestroy" => {
            "sequence message participant تسلسل تتابع رسالة"
        }
        "umlUseCase" | "umlSystem" => "use case حالات الاستخدام",
        "umlChoice" => "activity state decision merge نشاط حالة قرار",
        "umlFork" | "umlJoin" | "umlInitial" | "endState" | "umlFlowFinal" => {
            "activity state نشاط حالة"
        }
        "module" | "umlPort" | "requiredInterface" | "umlProvided" => "component مكونات",
        "umlNode" | "note2" | "umlSpecification" => "deployment device artifact نشر جهاز",
        k if k.starts_with("mxgraph.uml25.") => "activity نشاط",
        "callout" => "speech bubble",
        "note" => "sticky",
        "swimlane" => "pool lane container",
        "pool" | "poolVertical" => {
            "pool swimlane process department cross-functional bpmn عملية قسم أقسام"
        }
        "mxgraph.er.entity"
        | "mxgraph.er.weak_entity"
        | "mxgraph.er.attribute"
        | "mxgraph.er.relationship" => "erd database قاعدة بيانات",
        "table" => {
            "erd entity relationship database columns rows fields pk fk primary key foreign key قاعدة بيانات كيان علاقة صفوف أعمدة حقول مفتاح"
        }
        "process" => "عملية",
        "cube" => "box 3d server node صندوق",
        "step" => "chevron process arrow سهم مرحلة",
        "datastore" => "database storage قاعدة بيانات bpmn data store مخزن بيانات",
        "dataStorage" => "database storage",
        "ext" => "box double border",
        "doubleEllipse" => "circle double state دائرة",
        "lineEllipse" => "circle line دائرة",
        "actor" => "user human مستخدم",
        "cross" => "plus add medical صليب",
        "corner" => "l shape",
        "switch" => "network x",
        "or" => "logic and منطق",
        "xor" => "logic or منطق",
        "curlyBracket" => "brace قوس",
        "line" => "divider separator rule فاصل",
        "singleArrow" => "direction right اتجاه يمين",
        "doubleArrow" => "both directions اتجاهين",
        "mxgraph.arrows2.arrow" => "transfer نقل",
        "internalStorage" => "memory ذاكرة",
        "mxgraph.flowchart.multi-document" => "multi document pages",
        "tape" => "paper wave flag علم موجة",
        "display" => "screen monitor شاشة",
        "loopLimit" => "repeat",
        "mxgraph.flowchart.manual_operation" => "trapezoid hand شبه منحرف",
        "mxgraph.flowchart.stored_data" => "storage",
        "mxgraph.flowchart.direct_data" => "drum disk cylinder قرص أسطوانة",
        "mxgraph.flowchart.sequential_data" => "tape magnetic شريط مغناطيسي",
        "mxgraph.flowchart.extract_or_measurement" => "triangle measurement مثلث قياس",
        "mxgraph.flowchart.merge_or_storage" => "triangle storage مثلث",
        "collate" => "hourglass ساعة رملية",
        "orEllipse" => "circle plus junction",
        "sumEllipse" => "circle cross x",
        "mxgraph.flowchart.on-page_reference" => "circle reference دائرة مرجع",
        "mxgraph.flowchart.annotation_1" => "bracket comment note قوس ملاحظة",
        "mxgraph.flowchart.annotation_2" => "bracket comment note قوس ملاحظة",
        "wedgeCallout" => "callout chat message pointer رسالة تعليق",
        "mxgraph.basic.roundRectCallout" => "speech bubble chat message رسالة فقاعة",
        "mxgraph.basic.oval_callout" => "speech bubble chat message رسالة فقاعة",
        "mxgraph.basic.cloud_callout" => "callout cloud think سحابة فكرة",
        "mxgraph.basic.loud_callout" => "speech bubble shout explosion صراخ انفجار",
        "mxgraph.basic.donut" => "circle ring donut دائرة",
        "mxgraph.basic.pie" => "chart sector",
        "mxgraph.basic.partConcEllipse" => "arc progress قوس تقدم",
        "mxgraph.basic.heart" => "love حب",
        "mxgraph.basic.moon" => "night ليل",
        "mxgraph.basic.flash" => "flash bolt electricity power كهرباء صاعقة",
        "mxgraph.basic.tick" => "tick done yes approve نعم موافقة تم",
        "mxgraph.basic.x" => "cross no delete wrong لا حذف",
        "mxgraph.basic.no_symbol" => "forbidden stop prohibited منع قف",
        "mxgraph.basic.banner" => "ribbon award وشاح",
        "mxgraph.basic.wave2" => "flag علم",
        "mxgraph.basic.document" => "document sheet dog ear مستند ورقة",
        "mxgraph.basic.layered_rect" => "layers copies طبقات نسخ",
        "mxgraph.basic.drop" => "water liquid ماء",
        k if k.starts_with("arch") => {
            "archimate archimate3 archimate 3 archimate 4 enterprise architecture معمارية المؤسسات أرشيميت"
        }
        k if k.starts_with("mxgraph.sysml.") => {
            "sysml systems engineering mbse parametric requirement port هندسة النظم متطلبات منافذ"
        }
        k if k.starts_with("mxgraph.lean_mapping.") => {
            "vsm lean value stream mapping kaizen kanban inventory supermarket timeline تدفق القيمة اللين كايزن كانبان مخزون سلم الزمن"
        }
        k if k.starts_with("mxgraph.floorplan.") => {
            "floorplan architecture office room wall door window furniture stairs scale مسقط أفقي غرفة جدار باب نافذة أثاث درج أبعاد"
        }
        k if k.starts_with("mxgraph.electrical.") || k.starts_with("el") => {
            "circuit schematic electronics resistor capacitor inductor diode transistor mosfet opamp source ground logic دائرة كهربائية إلكترونيات مقاومة مكثف ملف ثنائي ترانزستور تأريض"
        }
        k if k.starts_with("mxgraph.pid") || k.starts_with("pid") => {
            "pid piping instrumentation valve pump compressor vessel tank column heat exchanger condenser أنابيب صمام مضخة ضاغط خزان برج تقطير مبادل حراري أجهزة قياس"
        }
        k if k.starts_with("mxgraph.fluid_power.") => {
            "hydraulics pneumatics iso 1219 fluid power directional valve cylinder pump motor filter reservoir accumulator هيدروليك نيوماتيك قدرة الموائع صمام توجيهي أسطوانة هيدروليكية مرشح"
        }
        _ => "",
    }
}
pub fn group_name(group: &str, rtl: bool) -> &str {
    if !rtl {
        return group;
    }
    match group {
        "ArchiMate" => "أرشيميت ArchiMate",
        "SysML" => "نمذجة الأنظمة SysML",
        "Value stream" => "تدفق القيمة اللين",
        "Floor plan" => "المساقط الأفقية",
        "Electrical" => "الدوائر الكهربائية",
        "Pipes and P&ID" => "الأنابيب والأجهزة الدقيقة",
        "Fluid power" => "قدرة الموائع",
        "BPMN" => "نمذجة العمليات BPMN",
        "Mockups" => "نماذج الواجهات",
        "Data flow" => "تدفق البيانات",
        "Threat model" => "نمذجة التهديدات",
        "Integration patterns" => "أنماط التكامل",
        "General" => "عام",
        "Flowchart" => "مخططات التدفق",
        "Callouts" => "وسائل الشرح",
        "Network" => "الشبكات",
        "Containers" => "الحاويات",
        "Chen" => "تشين",
        "Tables" => "الجداول",
        "Arrows" => "الأسهم",
        "Infographics" => "رسوم معلوماتية",
        "Signs" => "لافتات",
        "Advanced" => "أشكال متقدمة",
        "Basic" => "أشكال أساسية",
        _ => group,
    }
}

pub fn search<'a>(
    query: &str,
    group: Option<&str>,
    icons: &'a [&'a Icon],
    available: &'a [AvailableSet<'a>],
) -> Vec<Row<'a>> {
    let q = normalize(query);
    let matches = |set: &str, fields: &[&str]| {
        if group.is_some_and(|g| g != set) {
            return false;
        }
        if q.is_empty() {
            return true;
        }
        let searchable = std::iter::once(set)
            .chain(fields.iter().copied())
            .map(normalize)
            .collect::<Vec<_>>();
        q.split_whitespace()
            .all(|word| searchable.iter().any(|v| v.contains(word)))
    };
    let mut rows: Vec<_> = LIBRARY
        .iter()
        .filter(|e| !matches!(e.key, "tableRow" | "flexArrow"))
        .filter(|e| {
            matches(
                e.group,
                &[e.en, e.ar, e.key, group_name(e.group, true), aliases(e.key)],
            )
        })
        .map(Row::Shape)
        .collect();
    for &icon in icons {
        let mut fields = vec![
            icon.id.as_ref(),
            icon.en.as_ref(),
            icon.ar.as_ref(),
            icon.keywords.as_ref(),
        ];
        fields.extend(icon.drawio.iter().map(|s| s.as_ref()));
        if matches(&icon.set, &fields) {
            rows.push(Row::Cloud(icon))
        }
    }
    for set in available {
        if matches(set.id, &[set.id, set.en, set.ar]) {
            rows.push(Row::GetOfficialSet(set))
        }
    }
    rows
}
pub(crate) fn uml_style(key: &str) -> Option<String> {
    let native = match key {
        "umlActorLife" => {
            "umlLifeline;participant=umlActor;perimeter=lifelinePerimeter;container=1;collapsible=0;recursiveResize=0;outlineConnect=0;verticalAlign=top;spacingTop=42;size=40;"
        }
        "umlControlLife" => {
            "umlLifeline;participant=umlControl;perimeter=lifelinePerimeter;container=1;collapsible=0;recursiveResize=0;outlineConnect=0;verticalAlign=top;spacingTop=42;size=40;"
        }
        "umlBoundaryLife" => {
            "umlLifeline;participant=umlBoundary;perimeter=lifelinePerimeter;container=1;collapsible=0;recursiveResize=0;outlineConnect=0;verticalAlign=top;spacingTop=42;size=40;"
        }
        "umlEntityLife" => {
            "umlLifeline;participant=umlEntity;perimeter=lifelinePerimeter;container=1;collapsible=0;recursiveResize=0;outlineConnect=0;verticalAlign=top;spacingTop=42;size=40;"
        }
        "component" => "component;",
        "providedRequiredInterface" => "providedRequiredInterface;",
        "umlBlock" => "rectangle;",
        "umlProperty" => "rectangle;align=left;",
        "umlQualifier" => "rectangle;",
        "umlTrigger" => "rectangle;rounded=1;",
        "umlOpaque" => "rectangle;rounded=1;",
        "umlCallOperation" => "rectangle;rounded=1;",
        "umlValue" => "rectangle;rounded=1;",
        "umlStructured" => "rectangle;rounded=1;container=1;dashed=1;verticalAlign=top;",
        "umlComment" => "note2;size=18;",
        "umlStereotype" => "rectangle;dashed=1;",
        "umlExecution" => "rectangle;points=[];perimeter=orthogonalPerimeter;",
        "umlComposite" => "umlState;rounded=1;umlStateSymbol=collapseState;container=1;",

        "umlClass" => {
            "swimlane;startSize=30;container=1;childLayout=stackLayout;horizontalStack=0;resizeParent=1;resizeParentMax=0;resizeLast=0;collapsible=1;fontStyle=1;"
        }
        "umlInterface" => {
            "swimlane;startSize=30;container=1;childLayout=stackLayout;horizontalStack=0;resizeParent=1;resizeLast=0;collapsible=1;fontStyle=1;"
        }
        "umlEnumeration" => {
            "swimlane;startSize=30;container=1;childLayout=stackLayout;horizontalStack=0;resizeParent=1;resizeLast=0;collapsible=1;fontStyle=1;"
        }
        "umlObject" => "rectangle;fontStyle=4;",
        "process2" => "process2;fixedSize=1;size=5;",
        "umlSequence" => {
            "umlLifeline;perimeter=lifelinePerimeter;container=1;collapsible=0;recursiveResize=0;outlineConnect=0;size=40;"
        }
        "umlLifeline" => {
            "umlLifeline;perimeter=lifelinePerimeter;container=1;collapsible=0;recursiveResize=0;outlineConnect=0;size=40;"
        }
        "umlActivation" => "rectangle;points=[];perimeter=orthogonalPerimeter;",
        "umlDestroy" => "umlDestroy;",
        "umlBoundary" => "umlBoundary;",
        "umlControl" => "umlControl;",
        "umlEntity" => "umlEntity;",
        "umlUseCase" => "ellipse;perimeter=ellipsePerimeter;",
        "umlSystem" => "rectangle;container=1;verticalAlign=top;",
        "umlInitial" => "startState;perimeter=ellipsePerimeter;aspect=fixed;",
        "endState" => "endState;",
        "umlFlowFinal" => "sumEllipse;",
        "umlChoice" => "rhombus;perimeter=rhombusPerimeter;",
        "umlFork" => "rectangle;",
        "umlJoin" => "rectangle;",
        "umlState" => "umlState;rounded=1;arcSize=15;",
        "umlHistory" => "ellipse;perimeter=ellipsePerimeter;",
        "umlDeepHistory" => "ellipse;perimeter=ellipsePerimeter;",
        "umlEntry" => "ellipse;perimeter=ellipsePerimeter;",
        "umlJunction" => "ellipse;perimeter=ellipsePerimeter;",
        "umlTime" => "collate;",
        "mxgraph.uml25.action" => "mxgraph.uml25.action;rounded=1;",
        "mxgraph.uml25.actionParams" => "mxgraph.uml25.actionParams;rounded=1;",
        "mxgraph.uml25.behaviorAction" => "mxgraph.uml25.behaviorAction;rounded=1;",
        "mxgraph.uml25.inputPin" => "mxgraph.uml25.inputPin;",
        "umlOutputPin" => "mxgraph.uml25.inputPin;flipH=1;",
        "umlSend" => "step;",
        "umlAccept" => "mxgraph.basic.indent;",
        "umlRegion" => "rectangle;rounded=1;dashed=1;container=1;",
        "umlPartition" => "swimlane;startSize=30;container=1;",
        "module" => "module;jettyWidth=20;jettyHeight=12;",
        "folder" => "folder;container=1;",
        "umlPort" => "rectangle;",
        "requiredInterface" => "requiredInterface;",
        "umlProvided" => "ellipse;perimeter=ellipsePerimeter;",
        "umlNode" => "cube;boundedLbl=1;container=1;",
        "note2" => "note2;size=18;",
        "umlSpecification" => "rectangle;",
        "umlTemplate" => "rectangle;dashed=1;",
        _ => return None,
    };
    Some(format!("shape={native}rosoomUml={key};whiteSpace=wrap;"))
}
/// Native draw.io outlines double as the shelf thumbnails. The two arrows
/// become connectors when placed on the page.
pub(crate) struct Architecture {
    pub native: &'static str,
    pub en: &'static str,
    pub ar: &'static str,
}
impl Architecture {
    pub fn style(&self, key: &str) -> String {
        format!(
            "shape={}rosoomArchitecture={key};whiteSpace=wrap;",
            self.native
        )
    }
}
pub(crate) fn architecture(key: &str) -> Option<Architecture> {
    let (native, en, ar) = match key {
        "c4Person" => (
            "actor;verticalLabelPosition=bottom;verticalAlign=top;",
            "Places an order",
            "يقدّم طلبًا",
        ),
        "c4System" => (
            "rectangle;rounded=1;arcSize=12;",
            "Manages customer orders",
            "يدير طلبات العملاء",
        ),
        "c4Container" => (
            "rectangle;rounded=1;arcSize=24;",
            "Serves the web application",
            "يشغّل تطبيق الويب",
        ),
        "c4Component" => (
            "module;jettyWidth=20;jettyHeight=12;",
            "Validates the order",
            "يتحقق من الطلب",
        ),
        "c4Boundary" => (
            "rectangle;dashed=1;verticalAlign=top;",
            "Order processing",
            "معالجة الطلبات",
        ),
        "c4Relation" => (
            "singleArrow;",
            "Requests orders over HTTPS",
            "يطلب البيانات عبر HTTPS",
        ),
        "dfdEntity" => ("rectangle;", "Receives the receipt", "يتلقى الإيصال"),
        "dfdProcess" => ("ellipse;", "Calculates the total", "يحسب المجموع"),
        "dfdStore" => ("cylinder3;size=12;", "Stores orders", "يحفظ الطلبات"),
        "dfdFlow" => (
            "singleArrow;arrowWidth=0.55;arrowSize=0.3;",
            "Order details",
            "تفاصيل الطلب",
        ),
        "threatBoundary" => (
            "rectangle;rounded=1;arcSize=8;dashed=1;dashPattern=3 3;verticalAlign=top;",
            "Internal network",
            "الشبكة الداخلية",
        ),
        "threatActor" => ("hexagon;", "Submits a forged request", "يرسل طلبًا مزورًا"),
        "threatRisk" => ("note;size=16;", "Order tampering", "التلاعب بالطلب"),
        "eipMessage" => ("note;size=18;", "Order created", "أُنشئ الطلب"),
        "eipQueue" => (
            "cylinder3;direction=south;size=12;",
            "Buffers incoming messages",
            "يحتفظ بالرسائل الواردة",
        ),
        "eipRouter" => ("rhombus;", "Selects a destination", "يختار الوجهة"),
        "eipTranslator" => ("process;", "Converts XML to JSON", "يحوّل XML إلى JSON"),
        _ => return None,
    };
    Some(Architecture { native, en, ar })
}

/// Library shapes that describe a single editable outline, without template children.
pub fn replacement(entry: &crate::shapes::Entry) -> bool {
    matches!(
        entry.group,
        "General"
            | "Basic"
            | "Flowchart"
            | "BPMN"
            | "UML"
            | "Chen"
            | "Arrows"
            | "ArchiMate"
            | "SysML"
            | "Value stream"
            | "Floor plan"
            | "Electrical"
            | "Pipes and P&ID"
            | "Fluid power"
    ) && !matches!(
        entry.key,
        "table"
            | "tableRow"
            | "flexArrow"
            | "pool"
            | "poolVertical"
            | "swimlane"
            | "line"
            | "umlClass"
            | "umlInterface"
            | "umlEnumeration"
            | "umlSequence"
            | "umlPartition"
            | "umlLifeline"
            | "umlActorLife"
            | "umlControlLife"
            | "umlBoundaryLife"
            | "umlEntityLife"
    )
}

fn style(key: &str) -> String {
    if let Some(s) = crate::shapes::bpmn::style(key) {
        return s;
    }
    if let Some(s) = crate::shapes::enterprise::archimate_style(key) {
        return s;
    }
    if let Some(s) = crate::shapes::engineering::style(key) {
        return s;
    }
    if crate::network::builtin(key) {
        let extra = if crate::network::rack(key) {
            "container=1;collapsible=0;"
        } else {
            ""
        };
        return format!(
            "shape={key};{extra}verticalLabelPosition=bottom;verticalAlign=top;whiteSpace=wrap;"
        );
    }
    if let Some(s) = crate::shapes::mockups::style(key) {
        return s;
    }
    if let Some(spec) = architecture(key) {
        return spec.style(key);
    }
    if let Some(style) = uml_style(key) {
        return style;
    }
    // Keep the diagram editable without a stencil library in draw.io.
    let chen = match key {
        "mxgraph.er.entity" => "rectangle;rounded=0;",
        "mxgraph.er.weak_entity" => "ext;double=1;margin=3;",
        "mxgraph.er.attribute" => "ellipse;perimeter=ellipsePerimeter;",
        "mxgraph.er.relationship" => "rhombus;perimeter=rhombusPerimeter;",
        _ => "",
    };
    if !chen.is_empty() {
        return format!("shape={chen}rosoomChen={key};whiteSpace=wrap;");
    }
    let options = match key {
        "table" => "startSize=12;container=1;",
        "swimlane" => return "swimlane;startSize=23;container=1;whiteSpace=wrap;".into(),
        // Placed as a title with lanes of its own. This is its picture.
        "pool" => return "swimlane;startSize=12;horizontal=0;container=1;whiteSpace=wrap;".into(),
        "poolVertical" => return "swimlane;startSize=16;container=1;whiteSpace=wrap;".into(),
        "star" => return "shape=mxgraph.basic.star;whiteSpace=wrap;".into(),
        "partialRectangle" => "left=0;right=0;",
        "cube" => "boundedLbl=1;darkOpacity=0.05;darkOpacity2=0.1;",
        "step" => "perimeter=stepPerimeter;fixedSize=1;",
        "dataStorage" => "fixedSize=1;",
        "ext" => "double=1;",
        "doubleEllipse" => return "ellipse;shape=doubleEllipse;whiteSpace=wrap;".into(),
        "lineEllipse" | "mxgraph.flowchart.sequential_data" => "perimeter=ellipsePerimeter;",
        "mxgraph.flowchart.on-page_reference" => "perimeter=ellipsePerimeter;",
        // Too narrow to break a label at its width.
        "curlyBracket" => {
            return "shape=curlyBracket;rounded=1;labelPosition=left;verticalLabelPosition=middle;align=right;verticalAlign=middle;whiteSpace=nowrap;".into();
        }
        "orEllipse" | "sumEllipse" => {
            return format!(
                "shape={key};perimeter=ellipsePerimeter;verticalLabelPosition=bottom;verticalAlign=top;whiteSpace=nowrap;"
            );
        }
        "line" => return "line;verticalLabelPosition=bottom;verticalAlign=top;".into(),
        "mxgraph.arrows2.twoWayArrow" => "dx=35;dy=0.6;",
        "mxgraph.arrows2.stylisedArrow" => "dx=32;dy=0.6;notch=12;feather=0.25;",
        "mxgraph.arrows2.sharpArrow" => "dx1=28;dy1=0.6;dx2=36;notch=8;",
        "mxgraph.infographic.ribbonSimple" => "notch1=16;notch2=28;",
        "mxgraph.infographic.flag" => "dx=30;dy=20;",
        "mxgraph.infographic.barCallout" => "dx=80;dy=20;",
        k if k.starts_with("mxgraph.signs.") => {
            "fillColor=#000000;strokeColor=none;verticalLabelPosition=bottom;verticalAlign=top;"
        }
        "mxgraph.arrows2.arrow" => "dy=0.6;dx=40;notch=15;",
        // Room for a name inside the arrow.
        "singleArrow" => "arrowWidth=0.5;",
        "mxgraph.flowchart.multi-document" => "boundedLbl=1;",
        "mxgraph.flowchart.annotation_1" => "align=left;",
        "mxgraph.flowchart.annotation_2" => "align=left;labelPosition=right;",
        "mxgraph.basic.roundRectCallout" => "dx=30;dy=15;size=5;boundedLbl=1;",
        "mxgraph.basic.octagon2" => "dx=15;",
        "mxgraph.floorplan.dimension" | "mxgraph.floorplan.dimensionBottom" => "rosoomDimAuto=1;",
        "mxgraph.sysml.port1"
        | "mxgraph.sysml.port2"
        | "mxgraph.sysml.port3"
        | "mxgraph.sysml.itemFlow"
        | "mxgraph.sysml.timeEvent"
        | "mxgraph.lean_mapping.inventory_box"
        | "mxgraph.lean_mapping.physical_pull"
        | "mxgraph.lean_mapping.operator" => "verticalLabelPosition=bottom;verticalAlign=top;",
        // Nothing fits inside these, so the label goes below as in draw.io.
        "mxgraph.basic.donut" | "mxgraph.basic.no_symbol" => {
            "perimeter=ellipsePerimeter;verticalLabelPosition=bottom;verticalAlign=top;"
        }
        "collate"
        | "sortShape"
        | "switch"
        | "mxgraph.flowchart.parallel_mode"
        | "mxgraph.basic.4_point_star_2"
        | "mxgraph.basic.6_point_star"
        | "mxgraph.basic.8_point_star"
        | "mxgraph.basic.acute_triangle"
        | "mxgraph.basic.banner"
        | "mxgraph.basic.cone2"
        | "mxgraph.basic.diag_stripe"
        | "mxgraph.basic.drop"
        | "mxgraph.basic.flash"
        | "mxgraph.basic.frame_corner"
        | "mxgraph.basic.half_circle"
        | "mxgraph.basic.heart"
        | "mxgraph.basic.isocube"
        | "mxgraph.basic.moon"
        | "mxgraph.basic.obtuse_triangle"
        | "mxgraph.basic.orthogonal_triangle"
        | "mxgraph.basic.partConcEllipse"
        | "mxgraph.basic.pie"
        | "mxgraph.basic.pyramid"
        | "mxgraph.basic.smiley"
        | "mxgraph.basic.sun"
        | "mxgraph.basic.tick"
        | "mxgraph.basic.wave2"
        | "mxgraph.basic.x" => "verticalLabelPosition=bottom;verticalAlign=top;",
        _ => "",
    };
    // A label inside these would run across their own lines.
    let place = match key {
        "actor"
        | "corner"
        | "cross"
        | "dataStorage"
        | "doubleArrow"
        | "internalStorage"
        | "lineEllipse"
        | "tape"
        | "tee"
        | "xor"
        | "mxgraph.arrows2.arrow"
        | "mxgraph.basic.pointed_oval"
        | "mxgraph.flowchart.extract_or_measurement"
        | "mxgraph.flowchart.merge_or_storage"
        | "mxgraph.flowchart.sequential_data" => "verticalLabelPosition=bottom;verticalAlign=top;",
        _ => "",
    };
    format!("shape={key};{options}{place}whiteSpace=wrap;")
}
/// The size a new shape gets when its usual one is not that of a box.
pub fn size(key: &str) -> Option<(f32, f32)> {
    if let Some(sz) = crate::shapes::enterprise::size(key) {
        return Some(sz);
    }
    if let Some(sz) = crate::shapes::floorplan::size(key) {
        return Some(sz);
    }
    if let Some(sz) = crate::shapes::engineering::size(key) {
        return Some(sz);
    }
    if let Some(style) = crate::shapes::bpmn::style(key) {
        return Some(match crate::shapes::key(&style) {
            "mxgraph.bpmn.event" => (36., 36.),
            "mxgraph.bpmn.gateway2" => (54., 54.),
            "mxgraph.bpmn.data2" => (48., 66.),
            _ => (128., 84.),
        });
    }
    if crate::network::rack(key) {
        return Some((200., 240.));
    }
    if crate::network::builtin(key) {
        return Some(match key {
            "netSwitch" | "netRouter" => (144., 40.),
            "netPhone" => (52., 84.),
            _ => (88., 64.),
        });
    }
    if architecture(key).is_some() {
        return Some(match key {
            "c4Person" => (140., 100.),
            "c4Boundary" | "threatBoundary" => (360., 240.),
            "c4Relation" | "dfdFlow" => (230., 40.),
            "eipRouter" => (240., 170.),
            _ => (210., 120.),
        });
    }
    Some(match key {
        "mxgraph.mockup.buttons.button" => (112., 40.),
        "mxgraph.mockup.text.textBox" => (176., 40.),
        "mxgraph.mockup.forms.comboBox" => (180., 40.),
        "mxgraph.mockup.text.bulletedList" => (180., 108.),
        "mockupTabs" => (252., 48.),
        "mockupTable" => (240., 132.),
        "mockupMenu" => (240., 44.),
        "mxgraph.mockup.containers.window" => (320., 216.),
        "mxgraph.mockup.containers.browserWindow" => (360., 240.),
        "mockupPhone" => (156., 312.),
        "mxgraph.signs.safety.high_voltage_1" => (40., 80.),
        "mxgraph.signs.safety.fragile" | "mxgraph.signs.safety.store_right_up_1" => (60., 80.),
        "mxgraph.signs.safety.no_entry" => (80., 80.),
        "umlActorLife" => (60., 300.),
        "umlControlLife" => (60., 300.),
        "umlBoundaryLife" => (60., 300.),
        "umlEntityLife" => (60., 300.),
        "component" => (130., 84.),
        "providedRequiredInterface" => (60., 40.),
        "umlBlock" => (120., 60.),
        "umlProperty" => (140., 30.),
        "umlQualifier" => (70., 28.),
        "umlTrigger" => (90., 36.),
        "umlOpaque" => (160., 56.),
        "umlCallOperation" => (150., 60.),
        "umlValue" => (110., 44.),
        "umlStructured" => (240., 160.),
        "umlComment" => (160., 88.),
        "umlStereotype" => (130., 34.),
        "umlExecution" => (14., 100.),
        "umlComposite" => (160., 90.),

        "umlClass" => (180., 90.),
        "umlInterface" => (200., 90.),
        "umlEnumeration" => (150., 90.),
        "umlObject" => (130., 52.),
        "process2" => (140., 50.),
        "umlSequence" => (320., 300.),
        "umlLifeline" => (100., 300.),
        "umlActivation" => (12., 90.),
        "umlDestroy" => (28., 28.),
        "umlBoundary" => (60., 50.),
        "umlControl" => (52., 60.),
        "umlEntity" => (52., 52.),
        "umlUseCase" => (140., 70.),
        "umlSystem" => (300., 210.),
        "umlInitial" => (24., 24.),
        "endState" => (32., 32.),
        "umlFlowFinal" => (30., 30.),
        "umlChoice" => (50., 50.),
        "umlFork" => (150., 10.),
        "umlJoin" => (10., 150.),
        "umlState" => (144., 60.),
        "umlHistory" => (40., 40.),
        "umlDeepHistory" => (48., 48.),
        "umlEntry" => (22., 22.),
        "umlJunction" => (16., 16.),
        "umlTime" => (36., 48.),
        "mxgraph.uml25.action" => (140., 56.),
        "mxgraph.uml25.actionParams" => (160., 72.),
        "mxgraph.uml25.behaviorAction" => (160., 64.),
        "mxgraph.uml25.inputPin" => (30., 30.),
        "umlOutputPin" => (30., 30.),
        "umlSend" => (152., 60.),
        "umlAccept" => (132., 60.),
        "umlRegion" => (220., 140.),
        "umlPartition" => (180., 240.),
        "module" => (140., 90.),
        "folder" => (160., 110.),
        "umlPort" => (20., 20.),
        "requiredInterface" => (24., 48.),
        "umlProvided" => (34., 34.),
        "umlNode" => (180., 120.),
        "note2" => (140., 80.),
        "umlSpecification" => (180., 70.),
        "umlTemplate" => (140., 36.),

        "mxgraph.er.entity" | "mxgraph.er.weak_entity" => (140., 60.),
        "mxgraph.er.attribute" => (120., 56.),
        "mxgraph.er.relationship" => (144., 88.),
        "line" => (160., 10.),
        "curlyBracket" => (20., 120.),
        "actor" => (60., 80.),
        "mxgraph.flowchart.annotation_1" => (120., 100.),
        "mxgraph.flowchart.annotation_2" => (50., 100.),
        "or" | "xor" | "datastore" => (80., 80.),
        "card" => (100., 80.),
        "mxgraph.flowchart.parallel_mode" => (95., 40.),
        "mxgraph.flowchart.on-page_reference" => (100., 100.),
        "orEllipse" | "sumEllipse" => (70., 70.),
        "cross"
        | "corner"
        | "tee"
        | "switch"
        | "lineEllipse"
        | "collate"
        | "sortShape"
        | "internalStorage"
        | "mxgraph.flowchart.sequential_data" => (80., 80.),
        "mxgraph.basic.banner" | "mxgraph.basic.half_circle" => (100., 50.),
        "mxgraph.basic.cloud_rect" => (120., 90.),
        "mxgraph.basic.6_point_star" | "mxgraph.basic.pentagon" => (100., 90.),
        "mxgraph.basic.drop" => (70., 100.),
        "mxgraph.basic.flash" => (60., 100.),
        "mxgraph.basic.moon" => (75., 100.),
        "mxgraph.basic.pointed_oval" => (50., 100.),
        "mxgraph.basic.tick" => (85., 100.),
        "mxgraph.basic.acute_triangle"
        | "mxgraph.basic.obtuse_triangle"
        | "mxgraph.basic.orthogonal_triangle" => (100., 70.),
        "mxgraph.basic.4_point_star_2"
        | "mxgraph.basic.8_point_star"
        | "mxgraph.basic.cone2"
        | "mxgraph.basic.document"
        | "mxgraph.basic.donut"
        | "mxgraph.basic.heart"
        | "mxgraph.basic.isocube"
        | "mxgraph.basic.no_symbol"
        | "mxgraph.basic.octagon2"
        | "mxgraph.basic.partConcEllipse"
        | "mxgraph.basic.pie"
        | "mxgraph.basic.pyramid"
        | "mxgraph.basic.smiley"
        | "mxgraph.basic.sun"
        | "mxgraph.basic.x" => (100., 100.),
        _ => return None,
    })
}
impl Row<'_> {
    pub fn preview(&self, dark: bool) -> Result<Option<Page>> {
        self.preview_for_locale(dark, false)
    }
    pub fn preview_for_locale(&self, dark: bool, rtl: bool) -> Result<Option<Page>> {
        let e = match self {
            Self::Cloud(icon) => {
                let tree = icon.preview(dark)?;
                let plate = dark && icon.dark.is_none();
                let size = tree.size();
                let scale = (48. / size.width()).min(36. / size.height());
                let mut page = Page::new(&icon.en, 64., 48.);
                if plate {
                    for mut s in preset("roundRect", Box2::new(3., 2., 58., 44.), &[])? {
                        s.fill = Some(Fill::Solid([255; 4]));
                        s.stroke = None;
                        page.items.push(Item::Shape(s));
                    }
                }
                page.items.push(Item::Group {
                    transform: Transform::from_row(
                        scale,
                        0.,
                        0.,
                        scale,
                        (64. - size.width() * scale) / 2.,
                        (48. - size.height() * scale) / 2.,
                    ),
                    items: vec![Item::Svg(tree)],
                    opacity: 1.,
                    clip: None,
                });
                return Ok(Some(page));
            }
            Self::GetOfficialSet(_) => return Ok(None),
            Self::Shape(e) => e,
        };
        let mut p = Page::new(e.en, 64., 48.);
        let b = match e.key {
            "umlActor" => Box2::new(22., 5., 20., 38.),
            "mxgraph.bpmn.event" | "mxgraph.bpmn.gateway2" | "star" => Box2::new(14., 6., 36., 36.),
            "archJunctionAnd" | "archJunctionOr" | "mxgraph.electrical.abstract.node" => {
                Box2::new(24., 16., 16., 16.)
            }
            // Room for the tail, which leaves the shape.
            "wedgeCallout" => Box2::new(7., 6., 50., 24.),
            key => match size(key) {
                Some((w, h)) => {
                    let k = (50. / w).min(36. / h);
                    let (w, h) = (w * k, (h * k).max(4.));
                    Box2::new(32. - w / 2., 24. - h / 2., w, h)
                }
                None => Box2::new(7., 8., 50., 32.),
            },
        };
        // The thumbnail is only 50 px wide. Preserve the default 30 px fold
        // on full-size notes and the saved size on imported drawings.
        let mut preview = if e.group == "Mockups" {
            format!("shape={};flipH={};", e.key, u8::from(rtl))
        } else {
            style(e.key)
        };
        // The same holds for other sizes that do not grow with the shape.
        preview.push_str(match e.key {
            "umlActorLife" | "umlControlLife" | "umlBoundaryLife" | "umlEntityLife"
            | "umlSequence" | "umlLifeline" => "size=9;",
            "umlClass" | "umlInterface" | "umlEnumeration" | "umlPartition" => "startSize=8;",
            "note" | "note2" | "card" => "size=12;",
            "cylinder3" => "size=5;",
            "cube" | "step" | "dataStorage" | "loopLimit" => "size=9;",
            "internalStorage" | "corner" | "tee" => "dx=9;dy=9;",
            "mxgraph.arrows2.arrow" | "mxgraph.arrows2.stylisedArrow" => "dx=18;notch=6;",
            "mxgraph.arrows2.twoWayArrow" => "dx=14;",
            "mxgraph.arrows2.sharpArrow" => "dx1=12;dx2=15;notch=4;",
            "mxgraph.infographic.ribbonSimple" => "notch1=6;notch2=11;",
            "mxgraph.infographic.flag" => "dx=12;dy=8;",
            "mxgraph.infographic.barCallout" => "dx=32;dy=8;",
            "wedgeCallout" => "base=9;tipY=0.95;",
            "mxgraph.basic.roundRectCallout" => "dx=14;dy=8;",
            "mxgraph.basic.donut" => "dx=9;",
            "mxgraph.basic.octagon2" => "dx=5;",
            "mxgraph.basic.layered_rect" => "dx=6;",
            "mxgraph.basic.frame"
            | "mxgraph.basic.rounded_frame"
            | "mxgraph.basic.plaque_frame"
            | "mxgraph.basic.frame_corner" => "dx=5;",
            "mxgraph.basic.diag_stripe" => "dx=5;",
            "mxgraph.floorplan.wallCorner"
            | "mxgraph.floorplan.wallU"
            | "mxgraph.floorplan.room" => "wallThickness=5;",
            _ => "",
        });
        for (i, mut layer) in geometry(&preview, b)?.layers.into_iter().enumerate() {
            layer.fill = None;
            if let Some(s) = &mut layer.stroke {
                s.width = 1.5;
                s.color = if dark {
                    [224, 232, 244, 255]
                } else {
                    [31, 43, 61, 255]
                };
                if e.group == "BPMN" {
                    crate::shapes::bpmn::ink(&preview, i, &mut layer);
                }
                let k = crate::shapes::key(&preview);
                crate::shapes::enterprise::ink(k, i, &mut layer);
                crate::shapes::floorplan::ink(k, i, &mut layer);
                crate::shapes::engineering::ink(k, i, &mut layer);
                p.items.push(Item::Shape(layer))
            }
        }
        ensure!(!p.items.is_empty(), "empty preview");
        Ok(Some(p))
    }
    pub fn style(&self) -> Option<String> {
        match self {
            Self::Shape(e) => Some(style(e.key)),
            Self::Cloud(icon) => Some(icon.style.to_string()),
            Self::GetOfficialSet(_) => None,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chen_uses_native_drawio_outlines_and_keeps_the_role_separate() {
        use crate::shapes::{entry, key};
        for query in ["Chen", "تشين", "ERD"] {
            assert_eq!(search(query, Some("Chen"), &[], &[]).len(), 4);
        }
        for (query, primitive) in [
            ("Entity", "rectangle"),
            ("كيان ضعيف", "ext"),
            ("Attribute", "ellipse"),
            ("علاقة", "rhombus"),
        ] {
            let rows = search(query, Some("Chen"), &[], &[]);
            let row = rows.first().unwrap();
            let Row::Shape(e) = row else { panic!() };
            let style = row.style().unwrap();
            assert_eq!(key(&style), primitive);
            assert_eq!(entry(&style).unwrap().key, e.key);
            assert_eq!(entry(&format!("shape={};", e.key)).unwrap().key, e.key);
            assert_eq!(key(e.key), primitive);
            assert_eq!(entry(e.key).unwrap().key, e.key);
            if primitive == "ext" {
                assert!(style.contains("double=1;"));
            }
        }
        assert_eq!(entry("shape=rectangle;").unwrap().en, "Rectangle");
    }

    #[test]
    fn bilingual_flowchart_search() {
        let keys = |q: &str| {
            search(q, None, &[], &[])
                .into_iter()
                .filter_map(|row| {
                    if let Row::Shape(e) = row {
                        Some(e.key)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(keys("flowchart"), keys("مخطط"));
        assert_eq!(keys("decision"), vec!["rhombus", "umlChoice"]);
        assert_eq!(keys("قَرَار"), keys("decision"));
    }
    #[test]
    fn search_never_loads_artwork() {
        let icon = Icon {
            set: "storage".into(),
            id: "bucket".into(),
            en: "Bucket".into(),
            ar: "حاوية".into(),
            keywords: "S3".into(),
            size: (64, 64),
            style: "shape=example;".into(),
            drawio: vec!["mxgraph.storage.bucket".into()],
            light: crate::cloud::Artwork::Bundled(|| panic!("eager art")),
            dark: None,
        };
        let icons = [&icon];
        assert_eq!(search("mxgraph.storage.bucket", None, &icons, &[]).len(), 1);
        assert!(matches!(
            search("s3", None, &icons, &[]).as_slice(),
            [Row::Cloud(_)]
        ));
        assert!(matches!(
            search("حاوية", None, &icons, &[]).as_slice(),
            [Row::Shape(entry), Row::Cloud(found)] if entry.key == "c4Container" && found.id == icon.id
        ));
        let sets = [AvailableSet {
            id: "storage",
            en: "Storage",
            ar: "تخزين",
        }];
        assert!(matches!(
            search("تخزين", Some("storage"), &[], &sets).as_slice(),
            [Row::GetOfficialSet(_)]
        ));
    }
    #[test]
    fn catalog_rows_have_distinct_names_and_styles() {
        let mut names = std::collections::HashSet::new();
        let mut arabic = std::collections::HashSet::new();
        let mut styles = std::collections::HashSet::new();
        for row in search("", None, &[], &[]) {
            if let Row::Shape(e) = row {
                assert!(
                    names.insert(e.en)
                        && arabic.insert(e.ar)
                        && styles.insert(row.style().unwrap()),
                    "{}",
                    e.key
                );
            }
        }
    }
    #[test]
    fn full_rack_refuses_another_device_without_changing_history() {
        use crate::edit::DiagramSession;
        let mut doc = DiagramSession::new_blank(800., 800.).unwrap();
        let rows = search("123", Some("Network"), &[], &[]);
        doc.insert_panel_node(0, 0, &rows[0], Box2::new(0., 0., 200., 240.), "")
            .unwrap();
        let rows = search("Firewall", Some("Network"), &[], &[]);
        let b = Box2::new(50., 50., 80., 40.);
        let mut units = std::collections::HashSet::new();
        for _ in 0..8 {
            let id = doc.insert_panel_node(0, 0, &rows[0], b, "").unwrap();
            assert!(units.insert(doc.pages()[0].rack_unit(id).unwrap()));
        }
        assert!(doc.insert_panel_node(0, 0, &rows[0], b, "").is_err());
        assert_eq!(doc.pages()[0].nodes.len(), 9);
        assert!(doc.undo());
        assert_eq!(doc.pages()[0].nodes.len(), 8);
    }

    #[test]
    fn network_rack_round_trip() {
        use crate::edit::DiagramSession;
        let mut doc = DiagramSession::new_blank(800., 800.).unwrap();
        let mut add = |q: &str, b| {
            let rows = search(q, Some("Network"), &[], &[]);
            assert_eq!(rows.len(), 1, "{q}");
            doc.insert_panel_node(0, 0, &rows[0], b, "").unwrap()
        };
        let rack = add("١٢٣", Box2::new(10., 10., 200., 240.));
        let device = add("Network switch", Box2::new(60., 203., 80., 30.));
        // Aim just above the center of occupied unit 2 so unit 3 is closer than 1.
        let router = add("موجّه", Box2::new(60., 185., 80., 30.));
        let page = &doc.pages()[0];
        assert_eq!(page.nodes[1].group_id, Some(rack));
        assert_eq!(page.rack_unit(device), Some(2));
        assert_eq!(page.rack_unit(router), Some(3));
        doc.move_node(0, device, 0., 30.).unwrap();
        assert_eq!(doc.pages()[0].rack_unit(device), Some(1));
        assert!(doc.undo());
        let xml = crate::write::write_drawio(&doc).unwrap();
        assert_eq!(xml.matches("shape=stencil(").count(), 3);
        let again = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let page = &again.pages()[0];
        assert_eq!(page.rack_unit(page.nodes[1].id), Some(2));
        let svg = crate::write::write_svg(&again, 0).unwrap();
        assert!(svg.matches("<path ").count() >= 3);
        let before = doc.pages()[0].nodes[1].bounds;
        doc.move_node(0, rack, 30., 20.).unwrap();
        let after = doc.pages()[0].nodes[1].bounds;
        assert_eq!((after.x, after.y), (before.x + 30., before.y + 20.));
    }

    #[test]
    fn every_shape_is_saved_and_opened_unchanged() {
        use crate::edit::DiagramSession;
        let mut doc = DiagramSession::new_blank(2000., 2000.).unwrap();
        let mut placed = 0;
        for (i, row) in search("", None, &[], &[]).iter().enumerate() {
            let Row::Shape(e) = row else { continue };
            let (w, h) = size(e.key).unwrap_or((120., 80.));
            let (x, y) = ((i % 12) as f32 * 160., (i / 12) as f32 * 140.);
            doc.insert_panel_node(0, 0, row, Box2::new(x, y, w, h), e.en)
                .unwrap();
            placed += 1;
        }
        let saved = crate::write::write_drawio(&doc).unwrap();
        let again = DiagramSession::from_drawio(saved.as_bytes()).unwrap();
        // Only the indentation may differ.
        let resaved = crate::write::write_drawio(&again).unwrap();
        let lines = |xml: &str| xml.lines().map(|l| l.trim().to_owned()).collect::<Vec<_>>();
        assert_eq!(lines(&resaved), lines(&saved));
        let (before, after) = (&doc.pages()[0].nodes, &again.pages()[0].nodes);
        assert_eq!((before.len(), after.len()), (placed, placed));
        for (a, b) in before.iter().zip(after) {
            let draw = |n: &crate::edit::DiagramNode| geometry(&n.source_style, n.bounds).unwrap();
            assert_eq!(draw(a), draw(b), "{}", a.label);
            let name = crate::shapes::entry(&b.source_style).map(|e| e.en);
            // In a file a pool is a swimlane like its lanes.
            let wanted = match a.label.as_str() {
                "Horizontal lanes" | "Vertical lanes" => "Swimlane",
                name => name,
            };
            assert_eq!(name, Some(wanted));
        }
    }
    #[test]
    fn grouped() {
        assert_eq!(search("إِطَار", Some("UML"), &[], &[]).len(), 1);
        assert!(
            matches!(search("mxgraph.basic.star",None,&[],&[]).as_slice(),[Row::Shape(e)] if e.key == "star")
        );
        assert_eq!(search("AcTor", Some("UML"), &[], &[]).len(), 2);
        for row in search("", None, &[], &[]) {
            for dark in [false, true] {
                assert!(row.preview(dark).unwrap().is_some())
            }
        }
    }
}
