// SPDX-License-Identifier: MPL-2.0
//! draw.io style keys mapped to our existing ECMA geometry and local line work.
use super::*;
pub mod bpmn;
mod bytecode;
pub(crate) mod engineering;
pub(crate) mod enterprise;
pub mod floorplan;
pub(crate) mod mockups;
pub(crate) mod outline;
use anyhow::Context;

pub struct Entry {
    pub key: &'static str,
    pub group: &'static str,
    pub en: &'static str,
    pub ar: &'static str,
    preset: &'static str,
}
/// One that has its own drawing code instead of an ECMA preset.
const fn drawn(
    key: &'static str,
    group: &'static str,
    en: &'static str,
    ar: &'static str,
) -> Entry {
    Entry {
        key,
        group,
        en,
        ar,
        preset: "",
    }
}
pub static LIBRARY: &[Entry] = &[
    Entry {
        key: "rectangle",
        group: "General",
        en: "Rectangle",
        ar: "مستطيل",
        preset: "rect",
    },
    Entry {
        key: "ellipse",
        group: "General",
        en: "Ellipse",
        ar: "بيضاوي",
        preset: "ellipse",
    },
    Entry {
        key: "rhombus",
        group: "General",
        en: "Diamond",
        ar: "معين",
        preset: "diamond",
    },
    Entry {
        key: "triangle",
        group: "General",
        en: "Triangle",
        ar: "مثلث",
        preset: "triangle",
    },
    Entry {
        key: "hexagon",
        group: "General",
        en: "Hexagon",
        ar: "سداسي",
        preset: "hexagon",
    },
    Entry {
        key: "cloud",
        group: "General",
        en: "Cloud",
        ar: "سحابة",
        preset: "cloud",
    },
    Entry {
        key: "cylinder3",
        group: "General",
        en: "Database",
        ar: "قاعدة بيانات",
        preset: "can",
    },
    Entry {
        key: "parallelogram",
        group: "General",
        en: "Parallelogram",
        ar: "متوازي الأضلاع",
        preset: "parallelogram",
    },
    Entry {
        key: "note",
        group: "General",
        en: "Note",
        ar: "ملاحظة",
        preset: "rect",
    },
    Entry {
        key: "star",
        group: "General",
        en: "Star",
        ar: "نجمة",
        preset: "star5",
    },
    Entry {
        key: "trapezoid",
        group: "General",
        en: "Trapezoid",
        ar: "شبه منحرف",
        preset: "trapezoid",
    },
    drawn("cube", "General", "Cube", "مكعب"),
    drawn("card", "General", "Card", "بطاقة"),
    drawn("dataStorage", "General", "Data storage", "تخزين بيانات"),
    drawn("datastore", "General", "Disks", "أقراص"),
    drawn("ext", "General", "Double rectangle", "مستطيل مزدوج"),
    drawn("doubleEllipse", "General", "Double ellipse", "بيضاوي مزدوج"),
    drawn("lineEllipse", "General", "Divided ellipse", "بيضاوي مقسوم"),
    drawn("actor", "General", "Person", "شخص"),
    drawn("switch", "General", "Switch", "مفتاح شبكة"),
    drawn("or", "General", "AND gate", "بوابة AND"),
    drawn("xor", "General", "OR gate", "بوابة OR"),
    drawn("curlyBracket", "General", "Curly bracket", "قوس معقوف"),
    drawn("line", "General", "Straight line", "خط مستقيم"),
    drawn("singleArrow", "Arrows", "Block arrow", "سهم عريض"),
    drawn(
        "doubleArrow",
        "Arrows",
        "Double block arrow",
        "سهم عريض مزدوج",
    ),
    drawn(
        "mxgraph.arrows2.arrow",
        "Arrows",
        "Notched arrow",
        "سهم مشقوق",
    ),
    drawn(
        "mxgraph.arrows2.twoWayArrow",
        "Arrows",
        "Two-way arrow",
        "سهم ثنائي الاتجاه",
    ),
    drawn(
        "mxgraph.arrows2.stylisedArrow",
        "Arrows",
        "Feathered arrow",
        "سهم مريش",
    ),
    drawn(
        "mxgraph.arrows2.sharpArrow",
        "Arrows",
        "Sharp arrow",
        "سهم حاد",
    ),
    drawn("step", "Infographics", "Step", "خطوة"),
    drawn(
        "mxgraph.infographic.ribbonSimple",
        "Infographics",
        "Step ribbon",
        "شريط المراحل",
    ),
    drawn("mxgraph.infographic.flag", "Infographics", "Flag", "راية"),
    drawn(
        "mxgraph.infographic.barCallout",
        "Infographics",
        "Bar callout",
        "شريط بمؤشر",
    ),
    drawn(
        "mxgraph.signs.safety.no_entry",
        "Signs",
        "No entry",
        "ممنوع الدخول",
    ),
    drawn(
        "mxgraph.signs.safety.high_voltage_1",
        "Signs",
        "High voltage",
        "جهد عال",
    ),
    drawn(
        "mxgraph.signs.safety.store_right_up_1",
        "Signs",
        "This side up",
        "هذا الجانب للأعلى",
    ),
    drawn(
        "mxgraph.signs.safety.fragile",
        "Signs",
        "Fragile",
        "قابل للكسر",
    ),
    drawn("crossbar", "Advanced", "Crossbar", "عارضة"),
    drawn("cross", "Advanced", "Plus", "علامة زائد"),
    drawn("corner", "Advanced", "Corner", "زاوية"),
    drawn("tee", "Advanced", "T shape", "حرف T"),
    drawn(
        "mxgraph.basic.4_point_star_2",
        "Basic",
        "4-point star",
        "نجمة رباعية",
    ),
    drawn(
        "mxgraph.basic.6_point_star",
        "Basic",
        "6-point star",
        "نجمة سداسية",
    ),
    drawn(
        "mxgraph.basic.8_point_star",
        "Basic",
        "8-point star",
        "نجمة ثمانية",
    ),
    drawn(
        "mxgraph.basic.orthogonal_triangle",
        "Basic",
        "Right triangle",
        "مثلث قائم",
    ),
    drawn(
        "mxgraph.basic.acute_triangle",
        "Basic",
        "Acute triangle",
        "مثلث حاد",
    ),
    drawn(
        "mxgraph.basic.obtuse_triangle",
        "Basic",
        "Obtuse triangle",
        "مثلث منفرج",
    ),
    drawn("mxgraph.basic.pentagon", "Basic", "Pentagon", "خماسي"),
    drawn("mxgraph.basic.octagon2", "Basic", "Octagon", "ثماني"),
    drawn("mxgraph.basic.cone2", "Basic", "Cone", "مخروط"),
    drawn("mxgraph.basic.pyramid", "Basic", "Pyramid", "هرم"),
    drawn(
        "mxgraph.basic.isocube",
        "Basic",
        "Isometric cube",
        "مكعب متساوي القياس",
    ),
    drawn(
        "mxgraph.basic.half_circle",
        "Basic",
        "Half circle",
        "نصف دائرة",
    ),
    drawn("mxgraph.basic.pie", "Basic", "Pie", "قطاع دائري"),
    drawn(
        "mxgraph.basic.partConcEllipse",
        "Basic",
        "Ring segment",
        "جزء حلقة",
    ),
    drawn("mxgraph.basic.donut", "Basic", "Ring", "حلقة"),
    drawn(
        "mxgraph.basic.pointed_oval",
        "Basic",
        "Pointed oval",
        "بيضاوي مدبب",
    ),
    drawn("mxgraph.basic.drop", "Basic", "Drop", "قطرة"),
    drawn("mxgraph.basic.heart", "Basic", "Heart", "قلب"),
    drawn("mxgraph.basic.moon", "Basic", "Moon", "هلال"),
    drawn("mxgraph.basic.sun", "Basic", "Sun", "شمس"),
    drawn("mxgraph.basic.smiley", "Basic", "Smiley", "وجه مبتسم"),
    drawn("mxgraph.basic.flash", "Basic", "Lightning", "برق"),
    drawn("mxgraph.basic.tick", "Basic", "Check mark", "علامة صح"),
    drawn("mxgraph.basic.x", "Basic", "X mark", "علامة خطأ"),
    drawn("mxgraph.basic.no_symbol", "Basic", "Not allowed", "ممنوع"),
    drawn("mxgraph.basic.banner", "Basic", "Banner", "شريط زينة"),
    drawn("mxgraph.basic.wave2", "Basic", "Wave", "موجة"),
    drawn(
        "mxgraph.basic.cloud_rect",
        "Basic",
        "Cloud rectangle",
        "مستطيل سحابي",
    ),
    drawn("mxgraph.basic.document", "Basic", "Page", "صفحة"),
    drawn(
        "mxgraph.basic.layered_rect",
        "Basic",
        "Stacked pages",
        "صفحات متراكمة",
    ),
    drawn(
        "mxgraph.basic.diag_snip_rect",
        "Basic",
        "Snipped corners",
        "زوايا مقصوصة",
    ),
    drawn(
        "mxgraph.basic.corner_round_rect",
        "Basic",
        "One round corner",
        "زاوية مستديرة واحدة",
    ),
    drawn(
        "mxgraph.basic.diag_round_rect",
        "Basic",
        "Two round corners",
        "زاويتان مستديرتان",
    ),
    drawn(
        "mxgraph.basic.three_corner_round_rect",
        "Basic",
        "Three round corners",
        "ثلاث زوايا مستديرة",
    ),
    drawn("mxgraph.basic.plaque", "Basic", "Plaque", "لوحة"),
    drawn("mxgraph.basic.frame", "Basic", "Picture frame", "إطار صورة"),
    drawn(
        "mxgraph.basic.rounded_frame",
        "Basic",
        "Rounded frame",
        "إطار مستدير",
    ),
    drawn(
        "mxgraph.basic.plaque_frame",
        "Basic",
        "Plaque frame",
        "إطار لوحة",
    ),
    drawn(
        "mxgraph.basic.frame_corner",
        "Basic",
        "Frame corner",
        "ركن إطار",
    ),
    drawn(
        "mxgraph.basic.diag_stripe",
        "Basic",
        "Diagonal stripe",
        "شريط مائل",
    ),
    Entry {
        key: "process",
        group: "Flowchart",
        en: "Process",
        ar: "عملية",
        preset: "flowChartPredefinedProcess",
    },
    Entry {
        key: "document",
        group: "Flowchart",
        en: "Document",
        ar: "مستند",
        preset: "flowChartDocument",
    },
    Entry {
        key: "mxgraph.flowchart.terminator",
        group: "Flowchart",
        en: "Start / End",
        ar: "بداية / نهاية",
        preset: "flowChartTerminator",
    },
    Entry {
        key: "mxgraph.flowchart.data",
        group: "Flowchart",
        en: "Data",
        ar: "بيانات",
        preset: "flowChartInputOutput",
    },
    Entry {
        key: "mxgraph.flowchart.delay",
        group: "Flowchart",
        en: "Delay",
        ar: "تأخير",
        preset: "flowChartDelay",
    },
    Entry {
        key: "mxgraph.flowchart.manual_input",
        group: "Flowchart",
        en: "Manual input",
        ar: "إدخال يدوي",
        preset: "flowChartManualInput",
    },
    Entry {
        key: "mxgraph.flowchart.preparation",
        group: "Flowchart",
        en: "Preparation",
        ar: "تحضير",
        preset: "flowChartPreparation",
    },
    Entry {
        key: "offPageConnector",
        group: "Flowchart",
        en: "Off-page connector",
        ar: "موصل صفحة",
        preset: "",
    },
    drawn(
        "internalStorage",
        "Flowchart",
        "Internal storage",
        "تخزين داخلي",
    ),
    drawn(
        "mxgraph.flowchart.multi-document",
        "Flowchart",
        "Documents",
        "مستندات",
    ),
    drawn("tape", "Flowchart", "Punched tape", "شريط مثقوب"),
    drawn("display", "Flowchart", "Display", "عرض"),
    drawn("loopLimit", "Flowchart", "Loop limit", "حد التكرار"),
    drawn(
        "mxgraph.flowchart.manual_operation",
        "Flowchart",
        "Manual operation",
        "عملية يدوية",
    ),
    drawn(
        "mxgraph.flowchart.stored_data",
        "Flowchart",
        "Stored data",
        "بيانات مخزنة",
    ),
    drawn(
        "mxgraph.flowchart.direct_data",
        "Flowchart",
        "Direct data",
        "بيانات مباشرة",
    ),
    drawn(
        "mxgraph.flowchart.sequential_data",
        "Flowchart",
        "Sequential data",
        "بيانات متسلسلة",
    ),
    drawn(
        "mxgraph.flowchart.extract_or_measurement",
        "Flowchart",
        "Extract",
        "استخراج",
    ),
    drawn(
        "mxgraph.flowchart.merge_or_storage",
        "Flowchart",
        "Merge",
        "دمج",
    ),
    drawn("collate", "Flowchart", "Collate", "ترتيب وتجميع"),
    drawn("sortShape", "Flowchart", "Sort", "فرز"),
    drawn("orEllipse", "Flowchart", "Or", "أو"),
    drawn("sumEllipse", "Flowchart", "Summing junction", "نقطة جمع"),
    drawn(
        "mxgraph.flowchart.on-page_reference",
        "Flowchart",
        "On-page connector",
        "موصل داخل الصفحة",
    ),
    drawn(
        "mxgraph.flowchart.parallel_mode",
        "Flowchart",
        "Parallel mode",
        "وضع التوازي",
    ),
    drawn(
        "mxgraph.flowchart.annotation_1",
        "Flowchart",
        "Annotation",
        "حاشية",
    ),
    drawn(
        "mxgraph.flowchart.annotation_2",
        "Flowchart",
        "Annotation with line",
        "حاشية بخط",
    ),
    drawn("umlActorLife", "UML", "Actor lifeline", "خط حياة ممثل"),
    drawn("umlControlLife", "UML", "Control lifeline", "خط حياة تحكم"),
    drawn(
        "umlBoundaryLife",
        "UML",
        "Boundary lifeline",
        "خط حياة حد النظام",
    ),
    drawn("umlEntityLife", "UML", "Entity lifeline", "خط حياة كيان"),
    drawn("component", "UML", "Component symbol", "رمز مكوّن"),
    drawn(
        "providedRequiredInterface",
        "UML",
        "Provided and required interface",
        "واجهة مقدمة ومطلوبة",
    ),
    drawn("umlBlock", "UML", "UML block", "كتلة"),
    drawn("umlProperty", "UML", "Property", "خاصية"),
    drawn("umlQualifier", "UML", "Qualifier", "مؤهّل"),
    drawn("umlTrigger", "UML", "Trigger", "محفّز"),
    drawn("umlOpaque", "UML", "Opaque action", "إجراء معتم"),
    drawn(
        "umlCallOperation",
        "UML",
        "Call operation action",
        "استدعاء عملية",
    ),
    drawn(
        "umlValue",
        "UML",
        "Value specification action",
        "تحديد قيمة",
    ),
    drawn(
        "umlStructured",
        "UML",
        "Structured activity node",
        "عقدة نشاط مهيكلة",
    ),
    drawn("umlComment", "UML", "Comment", "تعليق برمجي"),
    drawn("umlStereotype", "UML", "Stereotype label", "وسم النمط"),
    drawn("umlExecution", "UML", "Single execution", "تنفيذ منفرد"),
    drawn("umlComposite", "UML", "Composite state", "حالة مركبة"),
    drawn("umlSequence", "UML", "Sequence diagram", "تسلسل الرسائل"),
    drawn("umlClass", "UML", "Class", "فئة"),
    drawn("umlInterface", "UML", "Interface", "واجهة"),
    drawn("umlEnumeration", "UML", "Enumeration", "تعداد"),
    drawn("umlObject", "UML", "Instance", "مثيل"),
    drawn("process2", "UML", "Classifier", "مصنّف"),
    drawn("umlLifeline", "UML", "Lifeline", "خط الحياة"),
    drawn("umlActivation", "UML", "Activation", "تنشيط"),
    drawn("umlDestroy", "UML", "Destruction", "إنهاء المثيل"),
    drawn("umlBoundary", "UML", "Boundary", "حد النظام"),
    drawn("umlControl", "UML", "Control", "تحكم"),
    drawn("umlEntity", "UML", "Entity object", "كائن بيانات"),
    drawn("umlUseCase", "UML", "Use case", "حالة استخدام"),
    drawn("umlSystem", "UML", "System boundary", "نطاق النظام"),
    drawn("umlInitial", "UML", "Initial node", "عقدة البداية"),
    drawn("endState", "UML", "Final node", "عقدة النهاية"),
    drawn("umlFlowFinal", "UML", "Flow final", "نهاية التدفق"),
    drawn("umlChoice", "UML", "Choice or merge", "اختيار أو دمج"),
    drawn("umlFork", "UML", "Fork or join", "تفريع أو ضم"),
    drawn("umlJoin", "UML", "Vertical join", "ضم رأسي"),
    drawn("umlState", "UML", "State", "حالة"),
    drawn("umlHistory", "UML", "Shallow history", "سجل سطحي"),
    drawn("umlDeepHistory", "UML", "Deep history", "سجل عميق"),
    drawn("umlEntry", "UML", "Entry point", "نقطة دخول"),
    drawn("umlJunction", "UML", "State junction", "ملتقى الحالات"),
    drawn("umlTime", "UML", "Time event", "حدث زمني"),
    drawn("mxgraph.uml25.action", "UML", "Action", "إجراء"),
    drawn(
        "mxgraph.uml25.actionParams",
        "UML",
        "Action with parameters",
        "إجراء بمعاملات",
    ),
    drawn(
        "mxgraph.uml25.behaviorAction",
        "UML",
        "Behavior action",
        "إجراء سلوكي",
    ),
    drawn("mxgraph.uml25.inputPin", "UML", "Input pin", "دبوس إدخال"),
    drawn("umlOutputPin", "UML", "Output pin", "دبوس إخراج"),
    drawn("umlSend", "UML", "Send signal", "إرسال إشارة"),
    drawn("umlAccept", "UML", "Accept event", "استقبال حدث"),
    drawn(
        "umlRegion",
        "UML",
        "Interruptible region",
        "منطقة قابلة للمقاطعة",
    ),
    drawn("umlPartition", "UML", "Activity partition", "قسم نشاط"),
    drawn("module", "UML", "Component", "مكوّن"),
    drawn("folder", "UML", "Package", "حزمة"),
    drawn("umlPort", "UML", "Port", "منفذ"),
    drawn(
        "requiredInterface",
        "UML",
        "Required interface",
        "واجهة مطلوبة",
    ),
    drawn("umlProvided", "UML", "Provided interface", "واجهة مقدمة"),
    drawn("umlNode", "UML", "Deployment node", "عقدة نشر"),
    drawn("note2", "UML", "Artifact", "نتاج برمجي"),
    drawn(
        "umlSpecification",
        "UML",
        "Deployment specification",
        "مواصفات النشر",
    ),
    drawn("umlTemplate", "UML", "Template signature", "توقيع القالب"),
    Entry {
        key: "umlActor",
        group: "UML",
        en: "Actor",
        ar: "ممثل",
        preset: "ellipse",
    },
    Entry {
        key: "partialRectangle",
        group: "UML",
        en: "Class compartment",
        ar: "حقل فئة",
        preset: "rect",
    },
    Entry {
        key: "umlFrame",
        group: "UML",
        en: "Frame",
        ar: "إطار",
        preset: "rect",
    },
    Entry {
        key: "mxgraph.bpmn.event",
        group: "BPMN",
        en: "Message catch event",
        ar: "حدث التقاط رسالة",
        preset: "ellipse",
    },
    Entry {
        key: "mxgraph.bpmn.gateway2",
        group: "BPMN",
        en: "Parallel gateway",
        ar: "بوابة متوازية",
        preset: "diamond",
    },
    Entry {
        key: "mxgraph.bpmn.task",
        group: "BPMN",
        en: "Task",
        ar: "مهمة",
        preset: "roundRect",
    },
    drawn("bpmnStart", "BPMN", "Start event", "حدث بداية"),
    drawn("bpmnEnd", "BPMN", "End event", "حدث نهاية"),
    drawn("bpmnIntermediate", "BPMN", "Intermediate event", "حدث وسيط"),
    drawn("bpmnMessage", "BPMN", "Message event", "حدث رسالة"),
    drawn("bpmnTimer", "BPMN", "Timer event", "حدث مؤقت"),
    drawn("bpmnEscalation", "BPMN", "Escalation event", "حدث تصعيد"),
    drawn("bpmnError", "BPMN", "Error event", "حدث خطأ"),
    drawn(
        "bpmnCompensation",
        "BPMN",
        "Compensation event",
        "حدث تعويض",
    ),
    drawn("bpmnConditional", "BPMN", "Conditional event", "حدث شرطي"),
    drawn("bpmnLink", "BPMN", "Link event", "حدث رابط"),
    drawn("bpmnSignal", "BPMN", "Signal event", "حدث إشارة"),
    drawn("bpmnMultiple", "BPMN", "Multiple event", "حدث متعدد"),
    drawn(
        "bpmnParallelMultiple",
        "BPMN",
        "Parallel multiple event",
        "حدث متعدد متوازٍ",
    ),
    drawn("bpmnCancel", "BPMN", "Cancel event", "حدث إلغاء"),
    drawn("bpmnTerminate", "BPMN", "Terminate event", "حدث إنهاء"),
    drawn("bpmnUser", "BPMN", "User task", "مهمة مستخدم"),
    drawn("bpmnService", "BPMN", "Service task", "مهمة خدمة"),
    drawn("bpmnSend", "BPMN", "Send task", "مهمة إرسال"),
    drawn("bpmnReceive", "BPMN", "Receive task", "مهمة استقبال"),
    drawn("bpmnManual", "BPMN", "Manual task", "مهمة يدوية"),
    drawn(
        "bpmnBusinessRule",
        "BPMN",
        "Business rule task",
        "مهمة قاعدة أعمال",
    ),
    drawn("bpmnScript", "BPMN", "Script task", "مهمة برمجية"),
    drawn("bpmnLoop", "BPMN", "Loop task", "مهمة متكررة"),
    drawn("bpmnPar", "BPMN", "Parallel instances", "تكرار متوازٍ"),
    drawn("bpmnSeq", "BPMN", "Sequential instances", "تكرار متسلسل"),
    drawn("bpmnComp", "BPMN", "Compensation task", "مهمة تعويض"),
    drawn(
        "bpmnSub",
        "BPMN",
        "Collapsed subprocess",
        "عملية فرعية مطوية",
    ),
    drawn(
        "bpmnAdHoc",
        "BPMN",
        "Ad hoc subprocess",
        "عملية فرعية مخصصة",
    ),
    drawn("bpmnCall", "BPMN", "Call activity", "نشاط استدعاء"),
    drawn("bpmnTransaction", "BPMN", "Transaction", "معاملة"),
    drawn(
        "bpmnEventSub",
        "BPMN",
        "Event subprocess",
        "عملية فرعية بحدث",
    ),
    drawn("bpmnXor", "BPMN", "Exclusive gateway", "بوابة حصرية"),
    drawn("bpmnOr", "BPMN", "Inclusive gateway", "بوابة شاملة"),
    drawn("bpmnComplex", "BPMN", "Complex gateway", "بوابة مركبة"),
    drawn(
        "bpmnBased",
        "BPMN",
        "Event-based gateway",
        "بوابة قائمة على حدث",
    ),
    drawn(
        "bpmnExclusiveStart",
        "BPMN",
        "Exclusive event start gateway",
        "بوابة بداية حصرية بحدث",
    ),
    drawn(
        "bpmnParallelStart",
        "BPMN",
        "Parallel event start gateway",
        "بوابة بداية متوازية بحدث",
    ),
    drawn("bpmnObject", "BPMN", "Data object", "عنصر بيانات"),
    drawn("bpmnInput", "BPMN", "Data input", "مدخل بيانات"),
    drawn("bpmnOutput", "BPMN", "Data output", "مخرج بيانات"),
    drawn("bpmnCollection", "BPMN", "Data collection", "مجموعة بيانات"),
    Entry {
        key: "swimlane",
        group: "Containers",
        en: "Swimlane",
        ar: "مسار",
        preset: "rect",
    },
    Entry {
        key: "pool",
        group: "Containers",
        en: "Horizontal lanes",
        ar: "مسارات أفقية",
        preset: "rect",
    },
    Entry {
        key: "poolVertical",
        group: "Containers",
        en: "Vertical lanes",
        ar: "مسارات رأسية",
        preset: "rect",
    },
    drawn("netSwitch", "Network", "Network switch", "مبدّل شبكة"),
    drawn("netRouter", "Network", "Router", "موجّه"),
    drawn("netFirewall", "Network", "Firewall", "جدار حماية"),
    drawn(
        "netWireless",
        "Network",
        "Wireless access point",
        "نقطة وصول لاسلكية",
    ),
    drawn("netPhone", "Network", "Phone", "هاتف"),
    drawn("netPrinter", "Network", "Printer", "طابعة"),
    drawn("netRack", "Network", "Rack 8U (123)", "خزانة شبكات (123)"),
    drawn("netRackAr", "Network", "Rack 8U (١٢٣)", "خزانة شبكات (١٢٣)"),
    Entry {
        key: "mxgraph.networks.server",
        group: "Network",
        en: "Server",
        ar: "خادم",
        preset: "rect",
    },
    Entry {
        key: "callout",
        group: "Callouts",
        en: "Callout",
        ar: "تعليق",
        preset: "wedgeRectCallout",
    },
    drawn("wedgeCallout", "Callouts", "Speech bubble", "فقاعة كلام"),
    drawn(
        "mxgraph.basic.roundRectCallout",
        "Callouts",
        "Rounded callout",
        "تعليق مستدير الزوايا",
    ),
    drawn(
        "mxgraph.basic.oval_callout",
        "Callouts",
        "Oval callout",
        "تعليق بيضاوي",
    ),
    drawn(
        "mxgraph.basic.cloud_callout",
        "Callouts",
        "Thought bubble",
        "فقاعة تفكير",
    ),
    drawn(
        "mxgraph.basic.loud_callout",
        "Callouts",
        "Loud callout",
        "تعليق صاخب",
    ),
    Entry {
        key: "table",
        group: "Tables",
        en: "Table",
        ar: "جدول",
        preset: "rect",
    },
    drawn("mxgraph.mockup.buttons.button", "Mockups", "Button", "زر"),
    drawn(
        "mxgraph.mockup.text.textBox",
        "Mockups",
        "Text field",
        "حقل نص",
    ),
    drawn(
        "mxgraph.mockup.forms.comboBox",
        "Mockups",
        "Dropdown field",
        "حقل منسدل",
    ),
    drawn(
        "mxgraph.mockup.text.bulletedList",
        "Mockups",
        "Item list",
        "قائمة عناصر",
    ),
    drawn("mockupTabs", "Mockups", "Tab strip", "شريط تبويبات"),
    drawn("mockupTable", "Mockups", "Data table", "جدول بيانات"),
    drawn("mockupMenu", "Mockups", "Menu bar", "شريط القوائم"),
    drawn(
        "mxgraph.mockup.containers.window",
        "Mockups",
        "Desktop window",
        "نافذة سطح المكتب",
    ),
    drawn(
        "mxgraph.mockup.containers.browserWindow",
        "Mockups",
        "Web page",
        "صفحة ويب",
    ),
    drawn("mockupPhone", "Mockups", "Phone frame", "إطار هاتف"),
    drawn("mxgraph.er.entity", "Chen", "Entity", "كيان"),
    drawn("mxgraph.er.weak_entity", "Chen", "Weak entity", "كيان ضعيف"),
    drawn("mxgraph.er.attribute", "Chen", "Attribute", "صفة"),
    drawn("mxgraph.er.relationship", "Chen", "Relationship", "علاقة"),
    drawn("c4Person", "C4", "C4 person", "شخص C4"),
    drawn("c4System", "C4", "C4 system", "نظام C4"),
    drawn("c4Container", "C4", "C4 container", "حاوية C4"),
    drawn("c4Component", "C4", "C4 component", "مكوّن C4"),
    drawn("c4Boundary", "C4", "C4 boundary", "حدود C4"),
    drawn("c4Relation", "C4", "C4 relation", "علاقة C4"),
    drawn("dfdEntity", "Data flow", "External entity", "كيان خارجي"),
    drawn("dfdProcess", "Data flow", "Data process", "عملية معالجة"),
    drawn("dfdStore", "Data flow", "Data store", "مخزن بيانات"),
    drawn(
        "dfdFlow",
        "Data flow",
        "Data flow arrow",
        "سهم تدفق البيانات",
    ),
    drawn(
        "threatBoundary",
        "Threat model",
        "Trust boundary",
        "حدود الثقة",
    ),
    drawn(
        "threatActor",
        "Threat model",
        "Threat actor",
        "مصدر التهديد",
    ),
    drawn(
        "threatRisk",
        "Threat model",
        "Threat scenario",
        "سيناريو تهديد",
    ),
    drawn(
        "eipMessage",
        "Integration patterns",
        "Integration message",
        "رسالة تكامل",
    ),
    drawn(
        "eipQueue",
        "Integration patterns",
        "Message queue",
        "طابور الرسائل",
    ),
    drawn(
        "eipRouter",
        "Integration patterns",
        "Message router",
        "موجّه الرسائل",
    ),
    drawn(
        "eipTranslator",
        "Integration patterns",
        "Message translator",
        "محوّل الرسائل",
    ),
    // Story #119 — ArchiMate 3 / 3.2 (and 4 search parity)
    drawn(
        "archResource",
        "ArchiMate",
        "Strategy resource",
        "مورد استراتيجي",
    ),
    drawn("archCapability", "ArchiMate", "Capability", "قدرة"),
    drawn(
        "archValueStream",
        "ArchiMate",
        "Value stream stage",
        "مرحلة تدفق القيمة",
    ),
    drawn("archCourse", "ArchiMate", "Course of action", "مسار عمل"),
    drawn("archActor", "ArchiMate", "Business actor", "فاعل أعمال"),
    drawn("archRole", "ArchiMate", "Business role", "دور أعمال"),
    drawn(
        "archCollab",
        "ArchiMate",
        "Business collaboration",
        "تعاون أعمال",
    ),
    drawn(
        "archInterface",
        "ArchiMate",
        "Business interface",
        "واجهة أعمال",
    ),
    drawn(
        "archProcess",
        "ArchiMate",
        "Business process",
        "عملية أعمال",
    ),
    drawn(
        "archFunction",
        "ArchiMate",
        "Business function",
        "وظيفة أعمال",
    ),
    drawn(
        "archInteraction",
        "ArchiMate",
        "Business interaction",
        "تفاعل أعمال",
    ),
    drawn("archEvent", "ArchiMate", "Business event", "حدث أعمال"),
    drawn("archService", "ArchiMate", "Business service", "خدمة أعمال"),
    drawn("archObject", "ArchiMate", "Business object", "كائن أعمال"),
    drawn(
        "archContract",
        "ArchiMate",
        "Business contract",
        "عقد أعمال",
    ),
    drawn(
        "archRepresentation",
        "ArchiMate",
        "Business representation",
        "تمثيل أعمال",
    ),
    drawn("archProduct", "ArchiMate", "Business product", "منتج أعمال"),
    drawn(
        "archComponent",
        "ArchiMate",
        "Application component",
        "مكوّن تطبيقي",
    ),
    drawn("archNode", "ArchiMate", "Technology node", "عقدة تقنية"),
    drawn("archDevice", "ArchiMate", "Technology device", "جهاز تقني"),
    drawn(
        "archSystemSoftware",
        "ArchiMate",
        "System software",
        "برمجيات النظام",
    ),
    drawn(
        "archNetwork",
        "ArchiMate",
        "Communication network",
        "شبكة اتصال",
    ),
    drawn("archPath", "ArchiMate", "Communication path", "مسار اتصال"),
    drawn(
        "archArtifact",
        "ArchiMate",
        "Technology artifact",
        "ملف تقني",
    ),
    drawn(
        "archFacility",
        "ArchiMate",
        "Physical facility",
        "منشأة مادية",
    ),
    drawn(
        "archEquipment",
        "ArchiMate",
        "Physical equipment",
        "معدات مادية",
    ),
    drawn("archMaterial", "ArchiMate", "Physical material", "مادة خام"),
    drawn(
        "archDistribution",
        "ArchiMate",
        "Distribution network",
        "شبكة توزيع",
    ),
    drawn("archStakeholder", "ArchiMate", "Stakeholder", "صاحب مصلحة"),
    drawn("archDriver", "ArchiMate", "Driver", "دافع"),
    drawn("archAssessment", "ArchiMate", "Assessment", "تقييم"),
    drawn("archGoal", "ArchiMate", "Goal", "هدف"),
    drawn("archOutcome", "ArchiMate", "Outcome", "محصّلة"),
    drawn("archPrinciple", "ArchiMate", "Principle", "مبدأ"),
    drawn(
        "archRequirement",
        "ArchiMate",
        "ArchiMate requirement",
        "متطلب معماري",
    ),
    drawn("archConstraint", "ArchiMate", "Constraint", "قيد"),
    drawn("archMeaning", "ArchiMate", "Meaning", "دلالة"),
    drawn("archValue", "ArchiMate", "Value", "قيمة"),
    drawn("archWorkPackage", "ArchiMate", "Work package", "حزمة عمل"),
    drawn("archDeliverable", "ArchiMate", "Deliverable", "مُخرَج تسليم"),
    drawn("archPlateau", "ArchiMate", "Plateau", "هضبة بنية"),
    drawn("archGap", "ArchiMate", "Implementation gap", "فجوة تنفيذ"),
    drawn(
        "archLocation",
        "ArchiMate",
        "ArchiMate location",
        "موقع معماري",
    ),
    drawn(
        "archGrouping",
        "ArchiMate",
        "ArchiMate grouping",
        "تجميع معماري",
    ),
    drawn("archJunctionAnd", "ArchiMate", "AND junction", "ملتقى عطف"),
    drawn("archJunctionOr", "ArchiMate", "OR junction", "ملتقى تخيير"),
    // Story #119 — SysML
    drawn(
        "mxgraph.sysml.compDef",
        "SysML",
        "SysML block",
        "كتلة SysML",
    ),
    drawn(
        "mxgraph.sysml.req",
        "SysML",
        "SysML requirement",
        "متطلب SysML",
    ),
    drawn(
        "mxgraph.sysml.package",
        "SysML",
        "SysML diagram frame",
        "إطار SysML",
    ),
    drawn(
        "mxgraph.sysml.package2",
        "SysML",
        "SysML package",
        "حزمة SysML",
    ),
    drawn(
        "mxgraph.sysml.port1",
        "SysML",
        "Flow port (in)",
        "منفذ تدفق داخلي",
    ),
    drawn(
        "mxgraph.sysml.port2",
        "SysML",
        "Flow port (out)",
        "منفذ تدفق خارجي",
    ),
    drawn(
        "mxgraph.sysml.port3",
        "SysML",
        "Flow port (inout)",
        "منفذ تدفق ثنائي",
    ),
    drawn(
        "mxgraph.sysml.paramDgm",
        "SysML",
        "Constraint block",
        "كتلة قيود",
    ),
    drawn(
        "mxgraph.sysml.consProp",
        "SysML",
        "Parametric property",
        "خاصية معلمية",
    ),
    drawn("mxgraph.sysml.itemFlow", "SysML", "Item flow", "تدفق عنصر"),
    drawn(
        "mxgraph.sysml.callBehAct",
        "SysML",
        "Call behavior",
        "استدعاء سلوك",
    ),
    drawn(
        "mxgraph.sysml.sendSigAct",
        "SysML",
        "SysML send signal",
        "إرسال إشارة SysML",
    ),
    drawn(
        "mxgraph.sysml.accEvent",
        "SysML",
        "SysML accept event",
        "التقاط حدث SysML",
    ),
    drawn(
        "mxgraph.sysml.timeEvent",
        "SysML",
        "SysML time event",
        "حدث زمني SysML",
    ),
    drawn(
        "mxgraph.sysml.useCaseExtPt",
        "SysML",
        "Use case with extension points",
        "حالة استخدام بنقاط تمديد",
    ),
    drawn(
        "mxgraph.sysml.submachineState",
        "SysML",
        "Submachine state",
        "حالة آلة فرعية",
    ),
    // Story #119 — Lean Value Stream Mapping
    drawn(
        "mxgraph.lean_mapping.manufacturing_process",
        "Value stream",
        "Manufacturing process",
        "عملية تصنيع",
    ),
    drawn(
        "mxgraph.lean_mapping.shared_process",
        "Value stream",
        "Shared process",
        "عملية مشتركة",
    ),
    drawn(
        "mxgraph.lean_mapping.data_box",
        "Value stream",
        "VSM data box",
        "صندوق بيانات التدفق",
    ),
    drawn(
        "mxgraph.lean_mapping.outside_sources",
        "Value stream",
        "Supplier or customer",
        "مورّد أو عميل",
    ),
    drawn(
        "mxgraph.lean_mapping.inventory_box",
        "Value stream",
        "Inventory triangle",
        "مثلث المخزون",
    ),
    drawn(
        "mxgraph.lean_mapping.supermarket",
        "Value stream",
        "Supermarket",
        "متجر سحب",
    ),
    drawn(
        "mxgraph.lean_mapping.buffer_or_safety_stock",
        "Value stream",
        "Safety stock",
        "مخزون أمان",
    ),
    drawn(
        "mxgraph.lean_mapping.fifo_sequence_flow",
        "Value stream",
        "FIFO lane",
        "مسار الوارد أولًا",
    ),
    drawn(
        "mxgraph.lean_mapping.production_kanban",
        "Value stream",
        "Production kanban",
        "بطاقة كانبان إنتاج",
    ),
    drawn(
        "mxgraph.lean_mapping.withdrawal_kanban",
        "Value stream",
        "Withdrawal kanban",
        "بطاقة كانبان سحب",
    ),
    drawn(
        "mxgraph.lean_mapping.signal_kanban",
        "Value stream",
        "Signal kanban",
        "بطاقة كانبان إشارة",
    ),
    drawn(
        "mxgraph.lean_mapping.kanban_post",
        "Value stream",
        "Kanban post",
        "حامل كانبان",
    ),
    drawn(
        "mxgraph.lean_mapping.push_arrow",
        "Value stream",
        "Push arrow",
        "سهم دفع",
    ),
    drawn(
        "mxgraph.lean_mapping.physical_pull",
        "Value stream",
        "Pull arrow",
        "سهم سحب",
    ),
    drawn(
        "mxgraph.lean_mapping.electronic_info_flow_edge",
        "Value stream",
        "Electronic information flow",
        "تدفق معلومات إلكتروني",
    ),
    drawn(
        "mxgraph.lean_mapping.timeline",
        "Value stream",
        "Timeline ladder",
        "سلم الزمن",
    ),
    drawn(
        "mxgraph.lean_mapping.operator",
        "Value stream",
        "Line operator",
        "مشغّل خط",
    ),
    drawn(
        "mxgraph.lean_mapping.truck_shipment",
        "Value stream",
        "Truck shipment",
        "شحنة نقل",
    ),
    drawn(
        "mxgraph.lean_mapping.kaizen_lightening_burst",
        "Value stream",
        "Kaizen burst",
        "ومضة كايزن",
    ),
    drawn(
        "mxgraph.lean_mapping.load_leveling",
        "Value stream",
        "Heijunka box",
        "صندوق تسوية الإنتاج",
    ),
    // Story #120 — Floor plans
    drawn("mxgraph.floorplan.wall", "Floor plan", "Floor wall", "جدار"),
    drawn(
        "mxgraph.floorplan.wallCorner",
        "Floor plan",
        "Corner wall",
        "جدار زاوية",
    ),
    drawn(
        "mxgraph.floorplan.wallU",
        "Floor plan",
        "U-wall",
        "جدار ثلاثي",
    ),
    drawn(
        "mxgraph.floorplan.room",
        "Floor plan",
        "Enclosed room",
        "غرفة مغلقة",
    ),
    drawn(
        "mxgraph.floorplan.doorLeft",
        "Floor plan",
        "Left-hinged door",
        "باب مفصلي أيسر",
    ),
    drawn(
        "mxgraph.floorplan.doorRight",
        "Floor plan",
        "Right-hinged door",
        "باب مفصلي أيمن",
    ),
    drawn(
        "mxgraph.floorplan.doorDouble",
        "Floor plan",
        "Double door",
        "باب مزدوج",
    ),
    drawn(
        "mxgraph.floorplan.doorSliding",
        "Floor plan",
        "Sliding door",
        "باب منزلق",
    ),
    drawn(
        "mxgraph.floorplan.window",
        "Floor plan",
        "Wall window",
        "نافذة جدار",
    ),
    drawn(
        "mxgraph.floorplan.windowBay",
        "Floor plan",
        "Bay window",
        "نافذة بارزة",
    ),
    drawn(
        "mxgraph.floorplan.desk",
        "Floor plan",
        "Office desk",
        "مكتب عمل",
    ),
    drawn(
        "mxgraph.floorplan.workstation",
        "Floor plan",
        "Corner workstation",
        "محطة عمل زاوية",
    ),
    drawn(
        "mxgraph.floorplan.chair",
        "Floor plan",
        "Visitor chair",
        "كرسي زيارة",
    ),
    drawn(
        "mxgraph.floorplan.office_chair",
        "Floor plan",
        "Swivel chair",
        "كرسي مكتب دوار",
    ),
    drawn(
        "mxgraph.floorplan.table",
        "Floor plan",
        "Round table",
        "طاولة دائرية",
    ),
    drawn(
        "mxgraph.floorplan.table_conference",
        "Floor plan",
        "Conference table",
        "طاولة اجتماعات",
    ),
    drawn("mxgraph.floorplan.couch", "Floor plan", "Sofa", "أريكة"),
    drawn(
        "mxgraph.floorplan.bookcase",
        "Floor plan",
        "Storage cabinet",
        "خزانة تخزين",
    ),
    drawn(
        "mxgraph.floorplan.stairs",
        "Floor plan",
        "Staircase",
        "درج مستقيم",
    ),
    drawn(
        "mxgraph.floorplan.spiral_stairs",
        "Floor plan",
        "Spiral stairs",
        "درج حلزوني",
    ),
    drawn(
        "mxgraph.floorplan.elevator",
        "Floor plan",
        "Elevator",
        "مصعد",
    ),
    drawn(
        "mxgraph.floorplan.plant",
        "Floor plan",
        "Potted plant",
        "نبات داخلي",
    ),
    drawn(
        "mxgraph.floorplan.dimension",
        "Floor plan",
        "Dimension line",
        "خط أبعاد",
    ),
    drawn(
        "mxgraph.floorplan.dimensionBottom",
        "Floor plan",
        "Bottom dimension line",
        "خط أبعاد سفلي",
    ),
    // Story #125 — Electrical
    drawn(
        "mxgraph.electrical.resistors.resistor_1",
        "Electrical",
        "IEC resistor",
        "مقاومة قياسية",
    ),
    drawn(
        "mxgraph.electrical.resistors.resistor_2",
        "Electrical",
        "Zigzag resistor",
        "مقاومة متعرجة",
    ),
    drawn(
        "mxgraph.electrical.resistors.potentiometer_1",
        "Electrical",
        "Potentiometer",
        "مقاومة متغيرة",
    ),
    drawn(
        "mxgraph.electrical.capacitors.capacitor_1",
        "Electrical",
        "Capacitor",
        "مكثف",
    ),
    drawn(
        "mxgraph.electrical.capacitors.capacitor_2",
        "Electrical",
        "Polarized capacitor",
        "مكثف مستقطب",
    ),
    drawn(
        "mxgraph.electrical.inductors.inductor_3",
        "Electrical",
        "Inductor coil",
        "ملف حثي",
    ),
    drawn(
        "mxgraph.electrical.inductors.transformer_1",
        "Electrical",
        "Transformer",
        "محوّل كهربائي",
    ),
    drawn(
        "mxgraph.electrical.diodes.diode",
        "Electrical",
        "Semiconductor diode",
        "ثنائي شبه موصل",
    ),
    drawn(
        "mxgraph.electrical.diodes.zener_diode_2",
        "Electrical",
        "Zener diode",
        "ثنائي زينر",
    ),
    drawn(
        "mxgraph.electrical.opto_electronics.led_2",
        "Electrical",
        "LED diode",
        "ثنائي باعث للضوء",
    ),
    drawn(
        "mxgraph.electrical.transistors.npn_transistor_1",
        "Electrical",
        "NPN transistor",
        "ترانزستور NPN",
    ),
    drawn(
        "mxgraph.electrical.transistors.pnp_transistor_1",
        "Electrical",
        "PNP transistor",
        "ترانزستور PNP",
    ),
    drawn(
        "mxgraph.electrical.mosfets1.n-channel_mosfet_1",
        "Electrical",
        "N-channel MOSFET",
        "ترانزستور MOSFET",
    ),
    drawn(
        "mxgraph.electrical.abstract.operational_amp_1",
        "Electrical",
        "Operational amplifier",
        "مضخم عملياتي",
    ),
    drawn(
        "mxgraph.electrical.miscellaneous.monocell_battery",
        "Electrical",
        "DC battery",
        "بطارية تيار مستمر",
    ),
    drawn(
        "elSourceAc",
        "Electrical",
        "AC voltage source",
        "مصدر جهد متردد",
    ),
    drawn(
        "elSourceDc",
        "Electrical",
        "DC voltage source",
        "مصدر جهد مستمر",
    ),
    drawn(
        "mxgraph.electrical.signal_sources.protective_earth",
        "Electrical",
        "Earth ground",
        "تأريض كهربائي",
    ),
    drawn(
        "mxgraph.electrical.signal_sources.chassis",
        "Electrical",
        "Chassis ground",
        "أرضي الهيكل",
    ),
    drawn(
        "mxgraph.electrical.electro-mechanical.simple_switch",
        "Electrical",
        "SPST switch",
        "مفتاح فصل ووصل",
    ),
    drawn(
        "mxgraph.electrical.electro-mechanical.spdt",
        "Electrical",
        "SPDT changeover switch",
        "مفتاح تحويل ثنائي",
    ),
    drawn(
        "mxgraph.electrical.miscellaneous.fuse_2",
        "Electrical",
        "Electrical fuse",
        "منصهر حماية",
    ),
    drawn(
        "elLogicAnd",
        "Electrical",
        "Logic AND gate",
        "بوابة منطقية AND",
    ),
    drawn(
        "elLogicNand",
        "Electrical",
        "Logic NAND gate",
        "بوابة منطقية NAND",
    ),
    drawn(
        "elLogicOr",
        "Electrical",
        "Logic OR gate",
        "بوابة منطقية OR",
    ),
    drawn(
        "elLogicNor",
        "Electrical",
        "Logic NOR gate",
        "بوابة منطقية NOR",
    ),
    drawn(
        "elLogicXor",
        "Electrical",
        "Logic XOR gate",
        "بوابة منطقية XOR",
    ),
    drawn(
        "mxgraph.electrical.logic_gates.inverter_2",
        "Electrical",
        "Logic NOT inverter",
        "عاكس منطقي NOT",
    ),
    drawn(
        "mxgraph.electrical.abstract.node",
        "Electrical",
        "Solder junction dot",
        "نقطة لحام وتفرع",
    ),
    // Story #125 — Pipes & P&ID
    drawn(
        "mxgraph.pid.piping.double_flange",
        "Pipes and P&ID",
        "Flanged pipe",
        "أنبوب ذو شفة",
    ),
    drawn(
        "mxgraph.pid.piping.concentric_reducer",
        "Pipes and P&ID",
        "Pipe reducer",
        "وصلة تضييق أنبوب",
    ),
    drawn("pidGateValve", "Pipes and P&ID", "Gate valve", "صمام بوابة"),
    drawn(
        "pidGlobeValve",
        "Pipes and P&ID",
        "Globe valve",
        "صمام كروي السدادة",
    ),
    drawn("pidBallValve", "Pipes and P&ID", "Ball valve", "صمام كرة"),
    drawn(
        "pidCheckValve",
        "Pipes and P&ID",
        "P&ID check valve",
        "صمام عدم رجوع للأنابيب",
    ),
    drawn(
        "pidControlValve",
        "Pipes and P&ID",
        "Diaphragm control valve",
        "صمام تحكم بغشاء",
    ),
    drawn(
        "mxgraph.pid.pumps.centrifugal_pump_1",
        "Pipes and P&ID",
        "Centrifugal pump",
        "مضخة طرد مركزي",
    ),
    drawn(
        "mxgraph.pid.pumps.gear_pump",
        "Pipes and P&ID",
        "Gear pump",
        "مضخة تروس",
    ),
    drawn(
        "mxgraph.pid.compressors.centrifugal_compressor",
        "Pipes and P&ID",
        "Gas compressor",
        "ضاغط غاز",
    ),
    drawn(
        "mxgraph.pid.vessels.pressurized_vessel",
        "Pipes and P&ID",
        "Pressure vessel",
        "وعاء ضغط",
    ),
    drawn(
        "mxgraph.pid.vessels.storage_tank",
        "Pipes and P&ID",
        "Storage tank",
        "خزان سوائل",
    ),
    drawn(
        "mxgraph.pid.vessels.tower",
        "Pipes and P&ID",
        "Distillation column",
        "برج تقطير",
    ),
    drawn(
        "mxgraph.pid.heat_exchangers.shell_and_tube_heat_exchanger_1",
        "Pipes and P&ID",
        "Shell-and-tube heat exchanger",
        "مبادل حراري أنبوبي",
    ),
    drawn(
        "mxgraph.pid.heat_exchangers.condenser",
        "Pipes and P&ID",
        "Overhead condenser",
        "مكثف حراري",
    ),
    drawn(
        "pidInstField",
        "Pipes and P&ID",
        "Field instrument",
        "جهاز قياس ميداني",
    ),
    drawn(
        "pidInstRoom",
        "Pipes and P&ID",
        "Control room instrument",
        "جهاز غرفة التحكم",
    ),
    drawn(
        "mxgraph.pid2inst.sharedCont",
        "Pipes and P&ID",
        "PLC shared indicator",
        "مؤشر تحكم مشترك",
    ),
    // Story #125 — Fluid power
    drawn(
        "mxgraph.fluid_power.x10020",
        "Fluid power",
        "2/2 directional valve",
        "صمام توجيهي 2/2",
    ),
    drawn(
        "mxgraph.fluid_power.x10050",
        "Fluid power",
        "3/2 directional valve",
        "صمام توجيهي 3/2",
    ),
    drawn(
        "mxgraph.fluid_power.x10090",
        "Fluid power",
        "4/2 directional valve",
        "صمام توجيهي 4/2",
    ),
    drawn(
        "mxgraph.fluid_power.x10150",
        "Fluid power",
        "4/3 directional valve",
        "صمام توجيهي 4/3",
    ),
    drawn(
        "mxgraph.fluid_power.x10380",
        "Fluid power",
        "Hydraulic check valve",
        "صمام عدم رجوع هيدروليكي",
    ),
    drawn(
        "mxgraph.fluid_power.x10450",
        "Fluid power",
        "Pressure relief valve",
        "صمام تنفيس الضغط",
    ),
    drawn(
        "mxgraph.fluid_power.x10580",
        "Fluid power",
        "Throttle flow valve",
        "صمام خنق التدفق",
    ),
    drawn(
        "mxgraph.fluid_power.x11250",
        "Fluid power",
        "Single-acting cylinder",
        "أسطوانة أحادية الفعل",
    ),
    drawn(
        "mxgraph.fluid_power.x11290",
        "Fluid power",
        "Double-acting cylinder",
        "أسطوانة ثنائية الفعل",
    ),
    drawn(
        "mxgraph.fluid_power.x10850",
        "Fluid power",
        "Hydraulic pump",
        "مضخة هيدروليكية",
    ),
    drawn(
        "mxgraph.fluid_power.x10870",
        "Fluid power",
        "Variable hydraulic pump",
        "مضخة هيدروليكية متغيرة",
    ),
    drawn(
        "mxgraph.fluid_power.x10910",
        "Fluid power",
        "Pneumatic compressor",
        "ضاغط هوائي",
    ),
    drawn(
        "mxgraph.fluid_power.x10940",
        "Fluid power",
        "Hydraulic motor",
        "محرك هيدروليكي",
    ),
    drawn(
        "mxgraph.fluid_power.x11520",
        "Fluid power",
        "Fluid filter",
        "مرشح موائع",
    ),
    drawn(
        "mxgraph.fluid_power.x11450",
        "Fluid power",
        "Hydraulic reservoir",
        "خزان هيدروليكي",
    ),
    drawn(
        "mxgraph.fluid_power.x11490",
        "Fluid power",
        "Hydraulic accumulator",
        "مركم هيدروليكي",
    ),
];
// Snapshots share both the original style and its last local outline. Translation,
// paint and text changes do not invalidate guides. A resize replaces one entry.
#[derive(Clone, Debug, Default)]
pub struct ShapeStyle(std::sync::Arc<StyleData>);
#[derive(Debug, Default)]
struct StyleData {
    raw: String,
    cached: std::sync::OnceLock<Cached>,
    spacing: bool,
    opacity: bool,
    effects: bool,
    border: edit::Border,
    pose: edit::Pose,
    holds: edit::table::Holds,
    lanes: edit::lane::Lanes,
    takes_shapes: bool,
    lifeline_head: Option<f32>,
    titled: bool,
    is_wall: bool,
    is_opening: bool,
    is_dimension: bool,
    is_schematic: bool,
}
#[derive(Debug)]
struct Cached {
    size: (f32, f32),
    kind: edit::NodeKind,
    radius: Option<f32>,
    outline: PresetGeometry,
}
impl From<String> for ShapeStyle {
    fn from(raw: String) -> Self {
        let shape = key(&raw);
        let (opacity, effects) = crate::formats::drawio::paint_flags(&raw);
        if shape == "group" {
            // It is seen by its label alone, whatever shape its style says.
            return Self(std::sync::Arc::new(StyleData {
                spacing: crate::formats::drawio::said(&raw, "spacing").is_some(),
                opacity,
                effects,
                pose: edit::Pose::of(&raw),
                raw,
                ..Default::default()
            }));
        }
        // Container searches visit every node on each pointer move. Resolve
        // the drop rules here, once per style, alongside the lane layout.
        let lanes = edit::lane::Lanes::of(&raw, shape);
        let takes_shapes = crate::network::rack(shape)
            || lanes == edit::lane::Lanes::Open
            || (matches!(shape, "umlLifeline" | "folder" | "umlState" | "cube")
                && edit::style_value(&raw, "container") == Some("1"));
        let lifeline_head = (shape == "umlLifeline").then(|| {
            edit::style_value(&raw, "size")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(figures::LIFELINE_HEAD)
        });
        let (is_wall, is_opening, is_dimension, is_schematic) = if might_be_specialist(shape) {
            (
                floorplan::is_wall_key(shape),
                floorplan::is_opening_key(shape),
                floorplan::is_dimension_key(shape),
                engineering::is_known(shape),
            )
        } else {
            (false, false, false, false)
        };
        Self(std::sync::Arc::new(StyleData {
            spacing: crate::formats::drawio::said(&raw, "spacing").is_some(),
            opacity,
            effects,
            border: edit::Border::of(&raw),
            pose: edit::Pose::of(&raw),
            holds: edit::table::Holds::of(&raw),
            lanes,
            takes_shapes,
            lifeline_head,
            titled: titled(&raw),
            is_wall,
            is_opening,
            is_dimension,
            is_schematic,
            raw,
            ..Default::default()
        }))
    }
}
impl std::fmt::Display for ShapeStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self)
    }
}
impl std::ops::Deref for ShapeStyle {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0.raw
    }
}
impl PartialEq for ShapeStyle {
    fn eq(&self, other: &Self) -> bool {
        self.0.raw == other.0.raw
    }
}
impl ShapeStyle {
    pub(crate) fn has_effects(&self) -> bool {
        self.0.effects
    }
    pub(crate) fn has_spacing(&self) -> bool {
        self.0.spacing
    }
    /// The border its connectors meet.
    pub(crate) fn border(&self) -> edit::Border {
        self.0.border
    }
    pub(crate) fn pose(&self) -> edit::Pose {
        self.0.pose
    }
    pub(crate) fn lanes(&self) -> edit::lane::Lanes {
        self.0.lanes
    }
    pub(crate) fn takes_shapes(&self) -> bool {
        self.0.takes_shapes
    }
    pub(crate) fn lifeline_head(&self) -> Option<f32> {
        self.0.lifeline_head
    }
    pub(crate) fn holds(&self) -> edit::table::Holds {
        self.0.holds
    }
    pub(crate) fn titled(&self) -> bool {
        self.0.titled
    }
    pub(crate) fn has_opacity(&self) -> bool {
        self.0.opacity
    }
    pub(crate) fn is_wall(&self) -> bool {
        self.0.is_wall
    }
    pub(crate) fn is_opening(&self) -> bool {
        self.0.is_opening
    }
    pub(crate) fn is_dimension(&self) -> bool {
        self.0.is_dimension
    }
    pub(crate) fn is_schematic(&self) -> bool {
        self.0.is_schematic
    }

    pub(crate) fn at(
        &self,
        kind: edit::NodeKind,
        radius: Option<f32>,
        b: Box2,
    ) -> Result<PresetGeometry> {
        let size = (b.w, b.h);
        let cache = &self.0.cached;
        let mut g = if let Some(c) = cache
            .get()
            .filter(|c| c.size == size && c.kind == kind && c.radius == radius)
        {
            c.outline.clone()
        } else {
            let raw = if self.is_empty() {
                kind.drawio_style()
            } else {
                self
            };
            let adjusted;
            let style = if let Some(r) = radius {
                adjusted = format!("{raw};absoluteArcSize=1;arcSize={};", r * 2.);
                &adjusted
            } else {
                raw
            };
            let outline = geometry(style, Box2::new(0., 0., b.w, b.h))?;
            if cache.get().is_none() {
                let _ = cache.set(Cached {
                    size,
                    kind,
                    radius,
                    outline: outline.clone(),
                });
            }
            outline
        };
        let tr = Transform::from_translate(b.x, b.y);
        g.layers = g
            .layers
            .into_iter()
            .map(|mut sh| {
                sh.path = sh.path.transform(tr).context("invalid translation")?;
                Ok(sh)
            })
            .collect::<Result<_>>()?;
        g.text_rect.x += b.x;
        g.text_rect.y += b.y;
        for site in &mut g.sites {
            site.x += b.x;
            site.y += b.y;
        }
        Ok(g)
    }
}
impl edit::DiagramNode {
    /// The filled parts of the shape and their colors: all of it, or the title
    /// and the body of a table or a lane.
    pub fn fills(&self) -> impl Iterator<Item = (Box2, crate::Color)> {
        let titled = self.source_style.titled() && self.frame.is_none() && !self.group;
        let title = if titled {
            self.source_style
                .at(self.kind, self.radius, self.bounds)
                .map_or(self.bounds, |g| g.text_rect)
        } else {
            self.bounds
        };
        let body = titled
            .then(|| body_fill(&self.source_style))
            .flatten()
            .map(|c| (self.bounds, c));
        // The title is on top of the body. One without a height has no fill.
        let start = || edit::style_value(&self.source_style, "startSize");
        let bare = titled && start().and_then(|v| v.parse::<f32>().ok()) == Some(0.);
        body.into_iter()
            .chain(self.fill.filter(|_| !bare).map(|c| (title, c)))
    }
    /// The color of the shape at a place, before it is turned.
    pub fn fill_at(&self, x: f32, y: f32) -> Option<crate::Color> {
        self.fills()
            .filter(|(b, _)| b.contains(x, y))
            .last()
            .map(|(_, c)| c)
    }
    /// Give the body of a table or a lane another color, where it has one.
    pub fn recolor_body(&mut self, change: impl Fn(crate::Color) -> crate::Color) {
        if !self.source_style.titled() {
            return;
        }
        if let Some(old) = body_fill(&self.source_style) {
            let [r, g, b, _] = change(old);
            if [r, g, b] != old[..3] {
                let value = format!("#{r:02X}{g:02X}{b:02X}");
                let mut style = self.source_style.to_string();
                edit::set_style(&mut style, "swimlaneFillColor", Some(&value));
                self.source_style = style.into();
            }
        }
    }
    pub(crate) fn outline(&self) -> Result<PresetGeometry> {
        let mut g = self.source_style.at(self.kind, self.radius, self.bounds)?;
        let key = key(&self.source_style);
        for (i, sh) in g.layers.iter_mut().enumerate() {
            if figures::cube_overlay(key, &self.source_style, sh) {
                continue;
            }
            match self.fill {
                Some(c) => sh.recolor(c),
                None => sh.fill = None,
            }
            figures::tint(key, &self.source_style, i, sh);
            if sh.stroke.is_some() {
                sh.stroke = (self.stroke_width > 0.).then(|| Stroke {
                    color: self.stroke,
                    width: self.stroke_width,
                    ..Stroke::default()
                });
            }
            figures::dot(key, &self.source_style, i, sh);
            if might_be_specialist(key) {
                if key.starts_with("mxgraph.bpmn.") {
                    bpmn::ink(&self.source_style, i, sh);
                } else {
                    enterprise::ink(key, i, sh);
                    floorplan::ink(key, i, sh);
                    engineering::ink(key, i, sh);
                }
            }
        }
        if !self.source_style.has_effects() {
            return Ok(g);
        }
        for sh in &mut g.layers {
            if !figures::cube_overlay(key, &self.source_style, sh) {
                crate::effects::paint(sh, &self.source_style, self.bounds);
            }
        }
        g.layers = g
            .layers
            .into_iter()
            .flat_map(|s| crate::effects::finish(s, &self.source_style, self.bounds))
            .collect();
        Ok(g)
    }
}

pub(crate) fn might_be_specialist(k: &str) -> bool {
    matches!(k.as_bytes().first(), Some(b'm' | b'a' | b'b' | b'e' | b'p'))
}

pub(crate) fn plain(raw: &str) -> bool {
    matches!(
        raw,
        "" | "rounded=0;"
            | "rounded=1;"
            | "rounded=0;whiteSpace=wrap;html=1;"
            | "rounded=1;whiteSpace=wrap;html=1;"
    )
}
/// Normalize a saved style to its library key.
pub fn key(raw: &str) -> &str {
    if plain(raw) {
        return "rectangle";
    }
    let first = raw.split(';').next().unwrap_or("");
    match raw
        .rsplit(';')
        .find_map(crate::formats::drawio::shape_in)
        .unwrap_or(first)
    {
        stencil if stencil.starts_with("stencil(") => {
            crate::formats::drawio::said(raw, "rosoomNetwork")
                .filter(|k| crate::network::builtin(k))
                .or_else(|| {
                    crate::formats::drawio::said(raw, "rosoomMockup")
                        .filter(|k| mockups::lines(k).is_some())
                })
                .or_else(|| {
                    (crate::formats::drawio::said(raw, outline::KEY) == Some("1"))
                        .then_some(outline::KEY)
                })
                .unwrap_or(stencil)
        }
        "" | "rect" => "rectangle",
        "mxgraph.mockup.forms.pwField" => "mxgraph.mockup.text.textBox",
        "cylinder" => "cylinder3",
        "mxgraph.basic.star" => "star",
        "mxgraph.er.entity" | "mxgraph.basic.rect" | "mxgraph.basic.patternFillRect" => "rectangle",
        // A row draws the sides it has. The table draws the lines between them.
        "tableRow" => "partialRectangle",
        "mxgraph.er.weak_entity" => "ext",
        "mxgraph.er.attribute" => "ellipse",
        "mxgraph.er.relationship" | "mxgraph.flowchart.decision" => "rhombus",
        s if s.contains('=') || crate::formats::drawio::only_look(s) => "rectangle",
        s => s,
    }
}
pub fn unknown(raw: &str) -> Option<&str> {
    let k = key(raw);
    if matches!(
        k,
        "mxgraph.bpmn.task2" | "mxgraph.bpmn.data2" | outline::KEY
    ) || enterprise::is_known(k)
        || floorplan::is_known(k)
        || engineering::is_known(k)
    {
        return None;
    }
    // `text` and `group` are draw.io's names for boxes without an outline.
    (!matches!(k, "text" | "group")
        && !LIBRARY.iter().any(|e| e.key == k)
        && !figures::NAMES.contains(&k))
    .then(|| &k[..k.floor_char_boundary(96)])
}
/// The shape of the library that a saved style shows. draw.io has several
/// names for some of them.
pub fn entry(raw: &str) -> Option<&'static Entry> {
    if let Some(role) = crate::formats::drawio::said(raw, "rosoomBpmn")
        && let Some(style) = bpmn::style(role)
        && key(&style) == key(raw)
    {
        return LIBRARY.iter().find(|e| e.key == role);
    }
    match key(raw) {
        "mxgraph.bpmn.task2" => return LIBRARY.iter().find(|e| e.key == "mxgraph.bpmn.task"),
        "mxgraph.bpmn.data2" => return LIBRARY.iter().find(|e| e.key == "bpmnObject"),
        _ => {}
    }
    if let Some(arch_key) = enterprise::resolve_archimate_entry(raw) {
        return LIBRARY.iter().find(|e| e.key == arch_key);
    }
    if let Some(eng_key) = engineering::resolve_entry(raw) {
        return LIBRARY.iter().find(|e| e.key == eng_key);
    }
    if let Some(role) = crate::formats::drawio::said(raw, "rosoomArchitecture")
        && let Some(spec) = crate::panel::architecture(role)
        && key(spec.native) == key(raw)
    {
        return LIBRARY.iter().find(|e| e.key == role);
    }
    if let Some(role) = crate::formats::drawio::said(raw, "rosoomUml")
        && let Some(e) = LIBRARY.iter().find(|e| e.group == "UML" && e.key == role)
        && let Some(style) = crate::panel::uml_style(role)
        && key(&style) == key(raw)
    {
        return Some(e);
    }
    // Native draw.io primitives carry an optional Chen role. Ignore it if
    // another editor has since replaced the outline.
    if let Some(role) = crate::formats::drawio::said(raw, "rosoomChen")
        .or_else(|| crate::formats::drawio::said(raw, "shape"))
        .or_else(|| raw.split(';').next())
        .filter(|role| role.starts_with("mxgraph.er."))
        && let Some(e) = LIBRARY.iter().find(|e| e.key == role)
        && key(role) == key(raw)
    {
        return Some(e);
    }
    let k = match key(raw) {
        "delay" => "mxgraph.flowchart.delay",
        "manualInput" => "mxgraph.flowchart.manual_input",
        "tapeData" => "mxgraph.flowchart.sequential_data",
        "mxgraph.flowchart.card" => "card",
        "mxgraph.flowchart.collate" => "collate",
        "mxgraph.flowchart.database" => "cylinder3",
        "mxgraph.flowchart.display" => "display",
        "mxgraph.flowchart.document" | "mxgraph.flowchart.document2" => "document",
        "mxgraph.flowchart.internal_storage" => "internalStorage",
        "mxgraph.flowchart.loop_limit" => "loopLimit",
        "mxgraph.flowchart.off-page_reference" | "mxgraph.flowchart.off_page_connector" => {
            "offPageConnector"
        }
        "mxgraph.flowchart.or_2" | "mxgraph.flowchart.summing_function" => "orEllipse",
        "mxgraph.flowchart.or" | "mxgraph.flowchart.summing_junction" => "sumEllipse",
        "mxgraph.flowchart.paper_tape" => "tape",
        "mxgraph.flowchart.predefined_process" => "process",
        "mxgraph.flowchart.process" => "rectangle",
        "mxgraph.flowchart.sort" => "sortShape",
        "mxgraph.flowchart.start_1" | "mxgraph.flowchart.start_2" => "ellipse",
        "mxgraph.flowchart.transfer" => "singleArrow",
        "mxgraph.basic.4_point_star" => "mxgraph.basic.4_point_star_2",
        "mxgraph.basic.cone" => "mxgraph.basic.cone2",
        "mxgraph.basic.cross" | "mxgraph.basic.cross2" => "cross",
        "mxgraph.basic.octagon" => "mxgraph.basic.octagon2",
        "mxgraph.basic.parallelepiped" => "parallelogram",
        "mxgraph.basic.rectCallout" | "mxgraph.basic.rectangular_callout" => "callout",
        "mxgraph.basic.rounded_rectangular_callout" => "mxgraph.basic.roundRectCallout",
        "mxgraph.basic.trapezoid" => "trapezoid",
        "mxgraph.basic.wave" => "mxgraph.basic.wave2",
        k => k,
    };
    LIBRARY.iter().find(|e| e.key == k)
}
pub(crate) fn retain(raw: &str) -> Result<String> {
    ensure!(raw.len() <= 4096, crate::refusal::Refusal::LongStyle);
    let absolute = raw.split(';').any(|v| v == "absoluteArcSize=1");
    let mut out = String::new();
    for part in raw.split(';').filter(|s| !s.is_empty()) {
        if part.starts_with("shape=stencil(") && crate::network::builtin(key(raw)) {
            out.push_str(&format!("shape={};", key(raw)));
            continue;
        }
        if part.starts_with("rosoomNetwork=") && crate::network::builtin(key(raw)) {
            continue;
        }
        if absolute && (part.starts_with("arcSize=") || part.starts_with("absoluteArcSize=")) {
            continue;
        }
        if part.split_once('=').is_some_and(|(k, _)| {
            // Keep the original factors when a canvas opacity multiplies them.
            if matches!(k, "fillOpacity" | "strokeOpacity") {
                return !raw.contains("opacity=");
            }
            matches!(
                k,
                "fillColor"
                    | "strokeColor"
                    | "strokeWidth"
                    | "fontColor"
                    | "fontSize"
                    | "textOpacity"
                    | "rotation"
                    | "textDirection"
                    | "html"
            )
        }) {
            continue;
        }
        out.push_str(part);
        out.push(';');
    }
    Ok(out)
}
/// A shape of a title and a body, of which draw.io fills the title.
pub(crate) fn titled(raw: &str) -> bool {
    matches!(key(raw), "swimlane" | "table")
}
/// The color of the body of a table or a swimlane, if the file has one.
pub(crate) fn body_fill(raw: &str) -> Option<crate::Color> {
    let get = |name: &str| edit::style_value(raw, name);
    let mut c = match get("swimlaneFillColor")? {
        "default" => [255; 4],
        v => crate::formats::color(v)?,
    };
    if let Some(share) = crate::formats::drawio::paint_percent(get("opacity"), get("fillOpacity")) {
        c[3] = (share / 100. * 255.).round() as u8;
    }
    Some(c)
}
/// A part of a table or a lane, with round corners at the ends that are ends
/// of the whole shape: the upper and the lower one, or the left and the right.
fn band(b: Box2, horizontal: bool, [first, last]: [f32; 2]) -> Option<crate::Path> {
    let (x, y, r, d) = (b.x, b.y, b.x + b.w, b.y + b.h);
    // Clockwise from the upper left.
    let radii = if horizontal {
        [first, first, last, last]
    } else {
        [first, last, last, first]
    };
    let corners = [(x, y), (r, y), (r, d), (x, d)];
    let mut path = PathBuilder::new();
    for (i, (&(cx, cy), &radius)) in corners.iter().zip(&radii).enumerate() {
        let toward = |(px, py): (f32, f32)| {
            let far = (px - cx).hypot(py - cy).max(1e-6);
            (cx + (px - cx) / far * radius, cy + (py - cy) / far * radius)
        };
        let from = toward(corners[(i + 3) % 4]);
        if i == 0 {
            path.move_to(from.0, from.1);
        } else {
            path.line_to(from.0, from.1);
        }
        if radius > 0. {
            let to = toward(corners[(i + 1) % 4]);
            path.quad_to(cx, cy, to.0, to.1);
        }
    }
    path.close();
    path.finish()
}
pub fn geometry(raw: &str, b: Box2) -> Result<PresetGeometry> {
    let k = key(raw);
    if might_be_specialist(k) {
        if k.starts_with("bpmn")
            && let Some(style) = bpmn::style(k)
        {
            return geometry(&style, b);
        }
        if let Some(style) = enterprise::archimate_style(k) {
            return geometry(&style, b);
        }
        if !k.starts_with("mxgraph.")
            && let Some(style) = engineering::style(k)
        {
            return geometry(&style, b);
        }
    }
    if let Some(spec) = crate::panel::architecture(raw) {
        return geometry(&spec.style(raw), b);
    }
    if let Some(style) = crate::panel::uml_style(raw) {
        return geometry(&style, b);
    }
    let get = |name: &str| crate::formats::drawio::said(raw, name);
    let number = |name: &str, d: f32| {
        get(name)
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|x| x.is_finite())
            .unwrap_or(d)
    };
    let mut preset = LIBRARY
        .iter()
        .find(|e| e.key == k)
        .filter(|e| !e.preset.is_empty())
        .map_or("rect", |e| e.preset);
    match k {
        "mxgraph.bpmn.task2" => preset = "roundRect",
        "mxgraph.bpmn.data2" => preset = "rect",
        _ => {}
    }
    let mut adj = vec![];
    let short = b.w.min(b.h);
    let mut corner = 0.;
    if preset == "rect" && get("rounded") == Some("1") {
        preset = "roundRect";
        let radius = if get("absoluteArcSize") == Some("1") {
            number("arcSize", 20.) / 2.
        } else {
            short * number("arcSize", 15.) / 100.
        };
        {
            corner = radius.clamp(0., short / 2.);
            adj.push(("adj", f64::from((radius / short).clamp(0., 0.5)) * 100000.));
        }
    }

    let own = (k == outline::KEY).then(|| outline::draw(raw, b)).flatten();
    let mut g = match own {
        Some(g) => g,
        None => match figures::draw(k, raw, &get, b)? {
            Some(g) => g,
            None => preset_geometry(preset, b, &adj)?,
        },
    };
    let mut path = PathBuilder::new();
    let mut line = |pts: &[(f32, f32)]| {
        for (i, &(x, y)) in pts.iter().enumerate() {
            let (x, y) = (b.x + x * b.w, b.y + y * b.h);
            if i == 0 {
                path.move_to(x, y)
            } else {
                path.line_to(x, y)
            }
        }
    };
    if let Some(lines) = mockups::lines(k) {
        for points in lines {
            line(points);
        }
    }
    match k {
        "triangle" | "note" | "note2" | "mxgraph.bpmn.data2" => {
            let mut outline = PathBuilder::new();
            let (x, y, r, d) = (b.x, b.y, b.x + b.w, b.y + b.h);
            outline.move_to(x, y);
            if k == "triangle" {
                outline.line_to(r, y + b.h / 2.);
                g.text_rect = Box2::new(x, y + b.h / 4., b.w / 2., b.h / 2.);
                g.sites = vec![];
                for (u, v, degrees) in [
                    (0., 0.5, 180.),
                    (1., 0.5, 0.),
                    (0.5, 0.25, 270.),
                    (0.5, 0.75, 90.),
                ] {
                    g.sites.push(ConnectionSite {
                        x: x + u * b.w,
                        y: y + v * b.h,
                        degrees,
                    })
                }
            } else {
                let f = number("size", 30.).clamp(0., short);
                outline.line_to(r - f, y);
                outline.line_to(r, y + f);
                outline.line_to(r, d);
                line(&[(1. - f / b.w, 0.), (1. - f / b.w, f / b.h), (1., f / b.h)]);
            }
            outline.line_to(x, d);
            outline.close();
            g.layers.first_mut().context("empty outline")?.path =
                outline.finish().context("invalid outline")?;
        }
        "partialRectangle" => {
            for layer in &mut g.layers {
                layer.stroke = None;
            }
            for (side, a, z) in [
                ("top", (0., 0.), (1., 0.)),
                ("right", (1., 0.), (1., 1.)),
                ("bottom", (1., 1.), (0., 1.)),
                ("left", (0., 1.), (0., 0.)),
            ] {
                if get(side) != Some("0") {
                    line(&[a, z]);
                }
            }
        }
        // draw.io gives the label of this one its whole box.
        "mxgraph.flowchart.preparation" => g.text_rect = b,
        "rhombus" => {
            // A single line can use the wider region around the equator.
            g.text_rect = Box2::new(b.x + b.w * 0.13, b.y + b.h * 0.28, b.w * 0.74, b.h * 0.44);
        }
        "umlFrame" => {
            let w = number("width", 60.).clamp(0., b.w);
            let h = number("height", 30.).clamp(0., b.h);
            let cut = w.min(h) * 0.5;
            line(&[
                (0., h / b.h),
                ((w - cut) / b.w, h / b.h),
                (w / b.w, (h - cut) / b.h),
                (w / b.w, 0.),
            ]);
            g.text_rect = Box2::new(b.x, b.y, w - cut * 0.5, h);
        }
        "callout" => {
            let y = b.h - number("size", 30.).clamp(0., b.h);
            let base = number("base", 20.).clamp(0., b.w);
            let x = number("position", 0.5).clamp(0., 1.) * (b.w - base);
            let tip = number("position2", 0.5).clamp(0., 1.) * b.w;
            g.layers = crate::preset("rect", b, &[])?;
            g.layers[0].path = outline(
                b,
                &[
                    (0., 0.),
                    (b.w, 0.),
                    (b.w, y),
                    (x + base, y),
                    (tip, b.h),
                    (x, y),
                    (0., y),
                ],
                0.,
            )?;
            g.text_rect = Box2::new(b.x, b.y, b.w, y.max(0.1));
        }
        "parallelogram" | "trapezoid" | "hexagon" | "process" => {
            let (w, h) = (b.w, b.h);
            let default = match k {
                "process" => 0.1,
                "hexagon" => 0.25,
                _ => 0.2,
            };
            let dx = if get("fixedSize") == Some("1") {
                number("size", 20.)
            } else {
                w * number("size", default)
            };
            let dx = dx.clamp(0., if k == "parallelogram" { w } else { w * 0.5 });
            let pts = match k {
                "process" => {
                    line(&[(dx / w, 0.), (dx / w, 1.)]);
                    line(&[(1. - dx / w, 0.), (1. - dx / w, 1.)]);
                    vec![(0., 0.), (w, 0.), (w, h), (0., h)]
                }
                "hexagon" => vec![
                    (dx, 0.),
                    (w - dx, 0.),
                    (w, h / 2.),
                    (w - dx, h),
                    (dx, h),
                    (0., h / 2.),
                ],
                "trapezoid" => vec![(dx, 0.), (w - dx, 0.), (w, h), (0., h)],
                _ => vec![(dx, 0.), (w, 0.), (w - dx, h), (0., h)],
            };
            let radius = if get("rounded") == Some("1") {
                number("arcSize", 20.) * 0.5
            } else {
                0.
            };
            g.layers = crate::preset("rect", b, &[])?;
            g.layers[0].path = outline(b, &pts, radius)?;
            let inset = if k == "process" { dx } else { dx / 2. };
            g.text_rect = Box2::new(b.x + inset, b.y, (b.w - 2. * inset).max(0.1), b.h);
        }
        "cylinder3" => {
            let (x, y, r, d) = (b.x, b.y, b.x + b.w, b.y + b.h);
            let h = number("size", 15.).clamp(0., b.h / 2.);
            let mut body = PathBuilder::new();
            body.move_to(x, y + h);
            body.cubic_to(x, y - h / 3., r, y - h / 3., r, y + h);
            body.line_to(r, d - h);
            body.cubic_to(r, d + h / 3., x, d + h / 3., x, d - h);
            body.close();
            g.layers = crate::preset("rect", b, &[])?;
            g.layers[0].path = body.finish().context("cylinder")?;
            if get("lid") != Some("0") {
                path.move_to(x, y + h);
                path.cubic_to(x, y + 7. * h / 3., r, y + 7. * h / 3., r, y + h);
            }
            g.text_rect = Box2::new(x, y + h, b.w, (b.h - 1.5 * h).max(0.1));
        }
        "document" => {
            let (x, y, r, d) = (b.x, b.y, b.x + b.w, b.y + b.h);
            let h = b.h * number("size", 0.3).clamp(0., 1.);
            let mut body = PathBuilder::new();
            body.move_to(x, y);
            body.line_to(r, y);
            body.line_to(r, d - h / 2.);
            body.cubic_to(
                x + b.w * 0.75,
                d - h * 1.5,
                x + b.w * 0.25,
                d + h * 0.5,
                x,
                d - h / 2.,
            );
            body.close();
            g.layers = crate::preset("rect", b, &[])?;
            g.layers[0].path = body.finish().context("document")?;
            g.text_rect = Box2::new(x, y, b.w, b.h - h * 0.7);
        }
        "swimlane" | "table" => {
            let horizontal = get("horizontal") != Some("0");
            let len = if horizontal { b.h } else { b.w };
            let size = number("startSize", if k == "table" { 30. } else { 23. }).clamp(0., len);
            let t = size / len;
            // The fill is for the title. The body has a color of its own, or
            // the page shows through it.
            let mut rim = std::mem::take(&mut g.layers).into_iter();
            let mut outline = rim.next().context("outline")?;
            let cut = if horizontal { b.y } else { b.x } + size;
            let round = |x: f32, y: f32, w: f32, h: f32, ends: [bool; 2]| {
                let r = corner.min(w / 2.).min(h / 2.);
                band(
                    Box2::new(x, y, w, h),
                    horizontal,
                    ends.map(|on| if on { r } else { 0. }),
                )
            };
            let mut area = |path: Option<crate::Path>| {
                if let Some(path) = path {
                    g.layers.push(Shape {
                        path,
                        stroke: None,
                        ..outline.clone()
                    });
                }
            };
            if body_fill(raw).is_some() {
                let rest = (len - size).max(0.01);
                area(if horizontal {
                    round(b.x, cut, b.w, rest, [size == 0., true])
                } else {
                    round(cut, b.y, rest, b.h, [size == 0., true])
                });
            }
            if t > 0. {
                area(if horizontal {
                    round(b.x, b.y, b.w, size, [true, size == len])
                } else {
                    round(b.x, b.y, size, b.h, [true, size == len])
                });
            }
            outline.fill = None;
            g.layers.push(outline);
            if t > 0. {
                if horizontal {
                    line(&[(0., t), (1., t)]);
                    g.text_rect.h = size
                } else {
                    line(&[(t, 0.), (t, 1.)]);
                    g.text_rect.w = size
                }
            }
        }
        name if crate::network::builtin(name) => crate::network::lines(name, &mut line),
        "mxgraph.networks.server" => {
            g.text_rect = Box2::new(b.x, b.y + b.h, b.w, 28.);

            for y in [0.25, 0.5, 0.75] {
                line(&[(0., y), (1., y)]);
                line(&[(0.1, y - 0.125), (0.2, y - 0.125)])
            }
        }
        "mxgraph.orgchart.person" => {
            line(&[(0.35, 0.), (0.35, 1.)]);
            g.text_rect.x += b.w * 0.35;
            g.text_rect.w = b.w * 0.65;
        }
        "umlActor" => {
            g.layers = crate::preset(
                "ellipse",
                Box2::new(b.x + b.w * 0.25, b.y, b.w * 0.5, b.h * 0.25),
                &[],
            )?;
            line(&[(0.5, 0.25), (0.5, 2. / 3.), (0., 1.)]);
            line(&[(0.5, 2. / 3.), (1., 1.)]);
            line(&[(0., 1. / 3.), (1., 1. / 3.)]);
            if get("verticalLabelPosition").is_none() {
                g.text_rect = Box2::new(b.x - b.w / 2., b.y + b.h, b.w * 2., 30.);
            } else {
                g.text_rect = b;
            }
            g.sites.clear();
            for (x, y, degrees) in [
                (0., 1. / 3., 180.),
                (1., 1. / 3., 0.),
                (0.5, 0., 270.),
                (0., 1., 90.),
                (1., 1., 90.),
            ] {
                g.sites.push(ConnectionSite {
                    x: b.x + b.w * x,
                    y: b.y + b.h * y,
                    degrees,
                });
            }
        }
        _ => {}
    }
    if let Some(path) = path.finish() {
        g.layers.push(Shape {
            path,
            role: PresetPathFill::Normal,
            rule: FillRule::Winding,
            fill: None,
            stroke: Some(Stroke::default()),
        });
    }
    if might_be_specialist(k) {
        if k.starts_with("mxgraph.bpmn.") {
            bpmn::draw(raw, k, b, &mut g)?;
        } else if !enterprise::draw(raw, k, b, &mut g)? && !floorplan::draw(raw, k, b, &mut g)? {
            engineering::draw(raw, k, b, &mut g)?;
        }
    }
    if g.sites.is_empty() {
        for (x, y, degrees) in [
            (0., 0.5, 180.),
            (1., 0.5, 0.),
            (0.5, 0., 270.),
            (0.5, 1., 90.),
        ] {
            g.sites.push(ConnectionSite {
                x: b.x + x * b.w,
                y: b.y + y * b.h,
                degrees,
            })
        }
    }
    let flip_x = get("flipH") == Some("1");
    let flip_y = get("flipV") == Some("1");
    let turns = match get("direction") {
        Some("south") => 1,
        Some("west") => 2,
        Some("north") => 3,
        _ => 0,
    };
    if flip_x || flip_y || turns != 0 {
        let map = |x: f32, y: f32| {
            let mut u = (x - b.x) / b.w;
            let mut v = (y - b.y) / b.h;
            // Left and right are the page's, also when the shape is turned.
            for _ in 0..turns {
                (u, v) = (1. - v, u);
            }
            if flip_x {
                u = 1. - u;
            }
            if flip_y {
                v = 1. - v;
            }
            (b.x + u * b.w, b.y + v * b.h)
        };
        let (ox, oy) = map(b.x, b.y);
        let (xx, xy) = map(b.x + b.w, b.y);
        let (yx, yy) = map(b.x, b.y + b.h);
        let tr = Transform::from_row(
            (xx - ox) / b.w,
            (xy - oy) / b.w,
            (yx - ox) / b.h,
            (yy - oy) / b.h,
            ox,
            oy,
        )
        .pre_translate(-b.x, -b.y);
        for layer in &mut g.layers {
            layer.path = layer
                .path
                .clone()
                .transform(tr)
                .context("invalid orientation")?;
        }
        let r = g.text_rect;
        let (x, y) = map(r.x, r.y);
        let (u, v) = map(r.x + r.w, r.y + r.h);
        g.text_rect = Box2::new(x.min(u), y.min(v), (x - u).abs(), (y - v).abs());
        for site in &mut g.sites {
            (site.x, site.y) = map(site.x, site.y);
            site.degrees += 90. * turns as f32;
            if flip_x {
                site.degrees = 180. - site.degrees;
            }
            if flip_y {
                site.degrees = -site.degrees;
            }
            site.degrees = site.degrees.rem_euclid(360.);
        }
    }
    Ok(g)
}

fn outline(b: Box2, points: &[(f32, f32)], radius: f32) -> Result<Path> {
    let mut path = PathBuilder::new();
    for (i, &(x, y)) in points.iter().enumerate() {
        let toward = |(u, v): (f32, f32)| {
            let len = (u - x).hypot(v - y);
            let t = if len > 0. {
                (radius / len).clamp(0., 0.5)
            } else {
                0.
            };
            (b.x + x + (u - x) * t, b.y + y + (v - y) * t)
        };
        let (a, c) = toward(points[(i + points.len() - 1) % points.len()]);
        let (u, v) = toward(points[(i + 1) % points.len()]);
        if i == 0 {
            path.move_to(a, c);
        } else {
            path.line_to(a, c);
        }
        if radius > 0. {
            path.quad_to(b.x + x, b.y + y, u, v);
        }
    }
    path.close();
    path.finish().context("invalid outline")
}

/// A shape parameter and its straight track in page coordinates before rotation.
pub struct Adjustment {
    pub name: &'static str,
    pub en: &'static str,
    pub ar: &'static str,
    pub value: f32,
    pub maximum: f32,
    pub start: (f32, f32),
    pub end: (f32, f32),
}
impl Adjustment {
    pub fn track(&self, b: Box2, angle: f32) -> [(f32, f32); 2] {
        [self.start, self.end].map(|pt| crate::edit::rotate_point(pt, b.center(), angle))
    }

    pub fn at(&self, (x, y): (f32, f32)) -> f32 {
        let (u, v) = self.start;
        let (dx, dy) = (self.end.0 - u, self.end.1 - v);
        (((x - u) * dx + (y - v) * dy) / (dx * dx + dy * dy)).clamp(0., 1.) * self.maximum
    }
}

/// Resolve page units and fractions once when the inspector opens. The slider
/// can then track a drag without looking at the drawing or its style.
pub fn adjustments(style: &str, b: Box2) -> impl Iterator<Item = Adjustment> + '_ {
    let key = key(style);
    let (w, h) = (b.w, b.h);
    let get = move |k: &str| crate::formats::drawio::said(style, k);
    let fixed = get("fixedSize") == Some("1");
    let direction = get("direction");
    let flip_x = get("flipH") == Some("1");
    let flip_y = get("flipV") == Some("1");
    handles(style).iter().filter_map(move |&name| {
        let (en, ar, default, maximum) = match (key, name) {
            ("step", "size") if fixed => ("Point depth", "عمق الرأس", 20., w / 2.),
            ("step", "size") => ("Point depth", "عمق الرأس", 0.2, 0.5),
            ("cross", "size") => ("Bar thickness", "سمك الشريط", 0.2, 1.),
            (_, "arrowSize") => (
                "Head length",
                "طول الرأس",
                0.2,
                if key == "doubleArrow" { 0.5 } else { 1. },
            ),
            (_, "arrowWidth") => ("Shaft width", "عرض الساق", 0.3, 1.),
            ("corner" | "tee", "dx") => ("Vertical bar width", "عرض الشريط العمودي", 20., w),
            ("corner" | "tee", "dy") => ("Top bar height", "ارتفاع الشريط العلوي", 20., h),
            ("mxgraph.infographic.flag", "dx") => ("Pole width", "عرض السارية", 30., w),
            ("mxgraph.infographic.flag", "dy") => ("Spike height", "ارتفاع السن", 20., h),
            ("mxgraph.infographic.barCallout", "dx") => {
                ("Pointer position", "موضع المؤشر", 100., w)
            }
            ("mxgraph.infographic.barCallout", "dy") => ("Pointer height", "ارتفاع المؤشر", 30., h),
            (_, "notch1") => ("Notch depth", "عمق الشق", 20., w),
            (_, "notch2") => ("Point depth", "عمق الرأس", 20., w),
            (_, "notch") => ("Notch depth", "عمق الشق", 0., w),
            (_, "feather") => ("Tail inset", "تضييق الذيل", 0.5, 1.),
            (_, "dx2") => ("Outer head length", "طول الرأس الخارجي", 0.5, w),
            ("mxgraph.arrows2.twoWayArrow", "dx") => ("Head length", "طول الرأس", 0.5, w / 2.),
            ("mxgraph.arrows2.arrow", "dx") => ("Head length", "طول الرأس", 40., w),
            ("mxgraph.arrows2.arrow", "dy") => ("Shaft inset", "تضييق الساق", 0.6, 1.),
            (_, "wallThickness") => ("Wall thickness", "سُمك الجدار", 10., w.min(h) * 0.45),
            (_, "xSize") => ("Header width", "عرض العنوان", w * 0.44, w * 0.85),
            (_, "dx" | "dx1") => ("Head length", "طول الرأس", 0.5, w),
            (_, "dy" | "dy1") => ("Shaft inset", "تضييق الساق", 0.5, 1.),
            _ => return None,
        };
        let value = get(name)
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(default)
            .clamp(0., maximum);
        // Parameterise each track from zero to its upper bound, then apply
        // the same orientation as the outline. Pointer input projects onto it.
        let at = |t: f32| {
            let (mut u, mut v) = match (key, name) {
                (_, "arrowSize") => (1. - t, 0.12),
                (_, "arrowWidth") => (0.4, 0.5 - t / 2.),
                ("step", "size") if fixed => (t / w, 0.5),
                ("step", "size") => (t, 0.5),
                ("cross", "size") => (0.5 + t * w.min(h) / w / 2., 0.15),
                ("tee", "dx") => (0.5 + t / w / 2., 0.8),
                ("tee" | "corner", "dy") => (0.8, t / h),
                ("mxgraph.infographic.flag" | "mxgraph.infographic.barCallout", "dy") => {
                    (0.75, 1. - t / h)
                }
                ("corner", "dx") => (t / w, 0.8),
                ("mxgraph.infographic.flag", "dx") => (t / w, 0.25),
                ("mxgraph.infographic.barCallout", "dx") => (t / w, 1.),
                (_, "notch" | "notch1") => (t / w, 0.5),
                (_, "feather") => (0., t / 2.),
                (_, "dy" | "dy1") => (0.45, t / 2.),
                (_, "wallThickness") => (t / w.max(1.), 0.5),
                (_, "xSize") => (t / w.max(1.), 0.12),
                (_, "dx2" | "notch2") => (1. - t / w, 0.),
                _ => (1. - t / w, 0.2),
            };
            (u, v) = match direction {
                Some("north") => (v, 1. - u),
                Some("west") => (1. - u, 1. - v),
                Some("south") => (1. - v, u),
                _ => (u, v),
            };
            if flip_x {
                u = 1. - u;
            }
            if flip_y {
                v = 1. - v;
            }
            (b.x + w * u, b.y + h * v)
        };
        Some(Adjustment {
            start: at(0.),
            end: at(maximum),
            name,
            en,
            ar,
            value,
            maximum,
        })
    })
}
pub fn style_choices(raw: &str, edge: bool, rtl: bool) -> Vec<(String, String)> {
    if edge {
        let mut rows = bpmn::choices(raw, true, rtl);
        rows.extend(enterprise::edge_choices(raw, rtl));
        return rows;
    }
    let rows = bpmn::choices(raw, false, rtl);
    if !rows.is_empty() {
        return rows;
    }
    let rows = enterprise::node_choices(raw, rtl);
    if !rows.is_empty() {
        return rows;
    }
    let rows = floorplan::node_choices(raw, rtl);
    if !rows.is_empty() {
        return rows;
    }
    engineering::node_choices(raw, rtl)
}

pub fn handles(style: &str) -> &'static [&'static str] {
    match key(style) {
        "mxgraph.floorplan.wallCorner" | "mxgraph.floorplan.wallU" | "mxgraph.floorplan.room" => {
            &["wallThickness"]
        }
        "mxgraph.sysml.package" => &["xSize"],
        "singleArrow" | "doubleArrow" => &["arrowSize", "arrowWidth"],
        "mxgraph.arrows2.arrow" => &["dx", "dy", "notch"],
        "mxgraph.arrows2.stylisedArrow" => &["dx", "dy", "notch", "feather"],
        "mxgraph.arrows2.sharpArrow" => &["dx1", "dy1", "dx2", "notch"],
        "mxgraph.arrows2.twoWayArrow"
        | "corner"
        | "tee"
        | "mxgraph.infographic.flag"
        | "mxgraph.infographic.barCallout" => &["dx", "dy"],
        "mxgraph.infographic.ribbonSimple" => &["notch1", "notch2"],
        "step" | "cross" => &["size"],
        "note" | "cylinder3" | "process" | "hexagon" | "parallelogram" | "trapezoid"
        | "document" => &["size"],
        "callout" => &["size", "position", "position2", "base"],
        "umlFrame" => &["width", "height"],
        "swimlane" | "table" => &["startSize"],
        "rectangle" if crate::formats::drawio::said(style, "rounded") == Some("1") => &["arcSize"],
        _ => &[],
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actor_stretches_and_lane_header_can_move_right() {
        let b = Box2::new(10., 20., 120., 80.);
        let actor = geometry("shape=umlActor", b).unwrap();
        let head = actor.layers[0].path.bounds();
        assert_eq!((head.width(), head.height()), (60., 20.));
        let lane = geometry("swimlane;horizontal=0;startSize=32;flipH=1", b).unwrap();
        assert_eq!(lane.text_rect, Box2::new(98., 20., 32., 80.));
        let row = geometry("shape=partialRectangle;left=0;bottom=0;right=0", b).unwrap();
        assert_eq!(row.layers.last().unwrap().path.points().len(), 2);
    }
    #[test]
    fn drop_rules_follow_the_current_style() {
        for (raw, accepts, head) in [
            ("shape=rectangle;container=1;", false, None),
            ("swimlane;", true, None),
            ("swimlane;childLayout=stackLayout;", false, None),
            ("shape=folder;container=1;container=0;", false, None),
            ("shape=cube;container=1;", true, None),
            ("shape=umlState;container=1;", true, None),
            ("shape=umlLifeline;container=1;size=56;", true, Some(56.)),
            (
                "shape=umlLifeline;container=0;",
                false,
                Some(figures::LIFELINE_HEAD),
            ),
        ] {
            let style = ShapeStyle::from(raw.to_owned());
            assert_eq!(style.takes_shapes(), accepts, "{raw}");
            assert_eq!(style.lifeline_head(), head, "{raw}");
        }
    }

    #[test]
    fn catalog_is_drawable() {
        for entry in LIBRARY {
            let geo = geometry(entry.key, Box2::new(10., 20., 140., 80.))
                .unwrap_or_else(|e| panic!("{} {e}", entry.key));
            assert!(
                !geo.layers.is_empty()
                    && !geo.sites.is_empty()
                    && geo.text_rect.w > 0.
                    && geo.text_rect.h > 0.,
                "{}",
                entry.key
            );
        }
    }
    #[test]
    fn mirrored_header_drag_round_trips_and_undoes() {
        let xml=br#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="swimlane;horizontal=0;flipH=1;startSize=20;"><mxGeometry x="10" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#;
        let mut s = edit::DiagramSession::from_drawio(xml).unwrap();
        s.move_shape_handle(0, 2, "startSize", (100., 30.)).unwrap();
        assert!(write::write_drawio(&s).unwrap().contains("startSize=30;"));
        assert!(s.undo());
        assert!(write::write_drawio(&s).unwrap().contains("startSize=20;"));
    }
    #[test]
    fn handles_are_bounded() {
        let b = Box2::new(0., 0., 100., 60.);
        assert_eq!(
            geometry("swimlane;startSize=1e20", b).unwrap().text_rect.h,
            60.
        );
        assert_eq!(
            geometry("swimlane;startSize=NaN", b).unwrap().text_rect.h,
            23.
        );
        assert_ne!(
            geometry("note;size=7", b).unwrap(),
            geometry("note;size=17", b).unwrap()
        );
        assert!(retain(&"a".repeat(4097)).is_err());
    }
    #[test]
    fn unknown_styles_survive() {
        let xml=br#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="shape=vendor.thing;custom=a&amp;b;"><mxGeometry width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#;
        let session = edit::DiagramSession::from_drawio(xml).unwrap();
        let saved = write::write_drawio(&session).unwrap();
        assert!(saved.contains("shape=vendor.thing;custom=a&amp;b;"));
        assert!(edit::DiagramSession::from_drawio(saved.as_bytes()).is_ok());
        assert!(
            session.to_document().unwrap().pages[0]
                .items
                .iter()
                .any(|i| matches!(i,Item::Text(t) if t.text=="vendor.thing"))
        );
    }
}
