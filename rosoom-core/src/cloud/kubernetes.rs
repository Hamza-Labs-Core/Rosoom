// SPDX-License-Identifier: MPL-2.0
use super::{Artwork, Icon};
macro_rules! resource {
    ($code:literal,$name:literal,$ar:literal,$alias:literal) => {{
        fn load() -> anyhow::Result<crate::SvgTree> {
            // Trusted, pinned SVG bytes only. Leave Inkscape metadata and dashed
            // strokes intact. No file, data URI or network resolver.
            static TREE: std::sync::OnceLock<crate::SvgTree> = std::sync::OnceLock::new();
            if let Some(t) = TREE.get() {
                return Ok(t.clone());
            }
            let opts = usvg::Options {
                image_href_resolver: usvg::ImageHrefResolver {
                    resolve_data: Box::new(|_, _, _| None),
                    resolve_string: Box::new(|_, _| None),
                },
                ..Default::default()
            };
            let tree = usvg::Tree::from_data(
                include_bytes!(concat!("../../../assets/kubernetes/", $code, ".svg")),
                &opts,
            )?;
            Ok(TREE
                .get_or_init(|| crate::SvgTree(std::sync::Arc::new(tree)))
                .clone())
        }
        Icon {
            set: "kubernetes".into(),
            id: concat!("kubernetes.", $code).into(),
            en: $name.into(),
            ar: $ar.into(),
            keywords: format!(
                "k8s kubernetes كوبيرنيتس كوبرنيتس {} {}",
                $alias,
                if $code == "pod" { "بود" } else { "" }
            )
            .into(),
            size: (64, 64),
            drawio: vec![
                concat!("mxgraph.kubernetes.", $code).into(),
                concat!("mxgraph.kubernetes.", $alias).into(),
            ],
            style: format!(
                "{}verticalLabelPosition=bottom;verticalAlign=top;html=0;",
                kubernetes_style($code)
            )
            .into(),
            light: Artwork::Bundled(load),
            dark: None,
        }
    }};
}
pub static RESOURCES: std::sync::LazyLock<Vec<Icon>> = std::sync::LazyLock::new(|| {
    vec![
        resource!("pod", "Pod", "Pod", "pod"),
        resource!("svc", "Service", "خدمة", "service"),
        resource!("deploy", "Deployment", "نشر", "deployment"),
        resource!("ing", "Ingress", "بوابة الدخول", "ingress"),
        resource!("ns", "Namespace", "مساحة أسماء", "namespace"),
        resource!("cm", "ConfigMap", "خريطة الإعدادات", "configmap"),
        resource!("secret", "Secret", "سر", "secret"),
        resource!("job", "Job", "مهمة", "job"),
        resource!("cronjob", "CronJob", "مهمة مجدولة", "cronjob"),
        resource!("rs", "ReplicaSet", "مجموعة نُسخ متماثلة", "replicaset"),
        resource!("sts", "StatefulSet", "مجموعة ذات حالة", "statefulset"),
        resource!("ds", "DaemonSet", "مجموعة خدمات خلفية", "daemonset"),
        resource!("sa", "Service Account", "حساب خدمة", "service_account"),
        resource!("ep", "Endpoints", "نقاط النهاية", "endpoints"),
        resource!(
            "pv",
            "Persistent Volume",
            "وحدة تخزين دائمة",
            "persistent_volume"
        ),
        resource!(
            "pvc",
            "Persistent Volume Claim",
            "طلب تخزين دائم",
            "persistent_volume_claim"
        ),
        resource!("sc", "Storage Class", "فئة التخزين", "storage_class"),
        resource!("vol", "Volume", "وحدة تخزين", "volume"),
        resource!("netpol", "Network Policy", "سياسة الشبكة", "network_policy"),
        resource!("role", "Role", "دور", "role"),
        resource!("rb", "Role Binding", "ربط دور", "role_binding"),
        resource!("c-role", "Cluster Role", "دور العنقود", "cluster_role"),
        resource!(
            "crb",
            "Cluster Role Binding",
            "ربط دور العنقود",
            "cluster_role_binding"
        ),
        resource!(
            "crd",
            "Custom Resource Definition",
            "تعريف مورد مخصص",
            "custom_resource_definition"
        ),
        resource!(
            "hpa",
            "Horizontal Pod Autoscaler",
            "توسيع أفقي تلقائي",
            "horizontal_pod_autoscaler"
        ),
        resource!(
            "vpa",
            "Vertical Pod Autoscaler",
            "توسيع رأسي تلقائي",
            "vertical_pod_autoscaler"
        ),
        resource!("group", "Group", "مجموعة", "group"),
        resource!("user", "User", "مستخدم", "user"),
        resource!("limits", "Limit Range", "حدود الموارد", "limit_range"),
        resource!("quota", "Resource Quota", "حصة الموارد", "resource_quota"),
        resource!(
            "psp",
            "Pod Security Policy",
            "سياسة أمان Pod",
            "pod_security_policy"
        ),
    ]
});

pub(crate) fn kubernetes_style(code: &str) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    if code == "vpa" {
        format!(
            "shape=image;image=data:image/svg+xml,{};rosoomKube=vpa;fillColor=none;strokeColor=none;",
            STANDARD.encode(include_bytes!("../../../assets/kubernetes/vpa.svg"))
        )
    } else {
        let key = if code == "c-role" { "c_role" } else { code };
        format!(
            "shape=mxgraph.kubernetes.icon2;prIcon={key};fillColor=#326ce5;strokeColor=#ffffff;"
        )
    }
}
