// SPDX-License-Identifier: MPL-2.0
//! Only local shape identifiers or library-relative image paths are eligible.
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct Product {
    pub set: &'static str,
    pub name: &'static str,
    pub ar: &'static str,
    pub aliases: &'static str,
    pub style: &'static str,
}
macro_rules! product {
    ($set:literal,$en:literal,$ar:literal,$alias:literal,$style:literal) => {
        Product {
            set: $set,
            name: $en,
            ar: $ar,
            aliases: $alias,
            style: concat!(
                $style,
                ";verticalLabelPosition=bottom;verticalAlign=top;html=0;"
            ),
        }
    };
}
pub static PRODUCTS: &[Product] = &[
    product!(
        "aws",
        "Amazon S3",
        "تخزين أمازون",
        "s3 simple_storage_service amazon_simple_storage_service storage_s3",
        "shape=mxgraph.aws4.s3"
    ),
    product!(
        "aws",
        "Amazon EC2",
        "خادم أمازون",
        "ec2 elastic_compute_cloud instance",
        "shape=mxgraph.aws4.ec2"
    ),
    product!(
        "aws",
        "Amazon EKS",
        "عنقود أمازون",
        "eks elastic_kubernetes_service elastic_container_service_for_kubernetes",
        "shape=mxgraph.aws4.eks"
    ),
    product!(
        "aws",
        "Amazon RDS",
        "قاعدة بيانات أمازون",
        "rds relational_database_service",
        "shape=mxgraph.aws4.rds"
    ),
    product!(
        "aws",
        "AWS Lambda",
        "دالة لامبدا",
        "lambda lambda_function",
        "shape=mxgraph.aws4.lambda"
    ),
    product!(
        "aws",
        "Amazon SQS",
        "طابور رسائل",
        "sqs simple_queue_service",
        "shape=mxgraph.aws4.sqs"
    ),
    product!(
        "aws",
        "Amazon VPC",
        "شبكة افتراضية",
        "vpc virtual_private_cloud",
        "shape=mxgraph.aws4.vpc"
    ),
    product!(
        "aws",
        "Amazon CloudFront",
        "توزيع المحتوى",
        "cloudfront",
        "shape=mxgraph.aws4.cloudfront"
    ),
    product!(
        "aws",
        "Amazon API Gateway",
        "بوابة واجهات",
        "api_gateway",
        "shape=mxgraph.aws4.api_gateway"
    ),
    product!(
        "aws",
        "Amazon DynamoDB",
        "قاعدة بيانات دينامو",
        "dynamodb dynamo_db",
        "shape=mxgraph.aws4.dynamodb"
    ),
    product!(
        "azure",
        "Azure Kubernetes Service",
        "عنقود أزور",
        "aks kubernetes_services kubernetes_service",
        "shape=mxgraph.azure.aks"
    ),
    product!(
        "azure",
        "Azure Virtual Machines",
        "أجهزة أزور الافتراضية",
        "virtual_machines virtual_machine vm",
        "shape=mxgraph.azure.virtual_machines"
    ),
    product!(
        "azure",
        "Azure SQL Database",
        "قاعدة بيانات أزور",
        "sql_database sql_databases",
        "shape=mxgraph.azure.sql_database"
    ),
    product!(
        "azure",
        "Azure Storage Accounts",
        "حساب تخزين أزور",
        "storage_accounts storage_account",
        "shape=mxgraph.azure.storage_accounts"
    ),
    product!(
        "azure",
        "Azure Virtual Network",
        "شبكة أزور",
        "virtual_networks virtual_network vnet",
        "shape=mxgraph.azure.virtual_networks"
    ),
    product!(
        "azure",
        "Azure Functions",
        "دوال أزور",
        "function_apps functions",
        "shape=mxgraph.azure.function_apps"
    ),
    product!(
        "gcp",
        "Google Kubernetes Engine",
        "عنقود جوجل",
        "gke kubernetes_engine container_engine",
        "shape=mxgraph.gcp2.gke"
    ),
    product!(
        "gcp",
        "Cloud Storage",
        "تخزين جوجل",
        "cloud_storage gcs",
        "shape=mxgraph.gcp2.cloud_storage"
    ),
    product!(
        "gcp",
        "Compute Engine",
        "حوسبة جوجل",
        "compute_engine compute_engine_2 compute_engine_icon gce",
        "shape=mxgraph.gcp2.compute_engine"
    ),
    product!(
        "gcp",
        "Cloud SQL",
        "قاعدة بيانات جوجل",
        "cloud_sql",
        "shape=mxgraph.gcp2.cloud_sql"
    ),
    product!(
        "gcp",
        "BigQuery",
        "تحليل البيانات",
        "bigquery big_query",
        "shape=mxgraph.gcp2.bigquery"
    ),
    product!(
        "gcp",
        "Pub/Sub",
        "نشر واشتراك",
        "pubsub pub_sub cloud_pubsub",
        "shape=mxgraph.gcp2.pubsub"
    ),
    product!(
        "gcp",
        "Cloud Run",
        "تشغيل الحاويات",
        "cloud_run",
        "shape=mxgraph.gcp2.cloud_run"
    ),
    product!(
        "cisco",
        "Router",
        "موجه",
        "router",
        "shape=mxgraph.cisco.router"
    ),
    product!(
        "cisco",
        "Switch",
        "مبدل شبكة",
        "switch workgroup_switch",
        "shape=mxgraph.cisco.switch"
    ),
    product!(
        "oci",
        "OCI Compute",
        "حوسبة أوراكل",
        "compute",
        "shape=mxgraph.oci.compute"
    ),
    product!(
        "digitalocean",
        "Droplet",
        "خادم رقمي",
        "droplet",
        "shape=mxgraph.digitalocean.droplet"
    ),
    product!(
        "cloudflare",
        "Workers",
        "دوال الحافة",
        "workers",
        "shape=mxgraph.cloudflare.workers"
    ),
    product!(
        "alibaba",
        "ECS",
        "خادم علي بابا",
        "ecs",
        "shape=mxgraph.alibaba.ecs"
    ),
    product!(
        "postgresql",
        "PostgreSQL",
        "بوستجريس",
        "postgres",
        "shape=mxgraph.postgresql.postgres"
    ),
    product!(
        "python",
        "Python",
        "بايثون",
        "python",
        "shape=mxgraph.python.python"
    ),
    product!(
        "github",
        "GitHub",
        "جيت هب",
        "github",
        "shape=mxgraph.github.github"
    ),
    product!(
        "microsoft",
        "Microsoft 365",
        "أوفيس",
        "office",
        "shape=mxgraph.microsoft.office"
    ),
    product!(
        "microsoft",
        "Microsoft Teams",
        "تيمز اجتماعات",
        "teams microsoft_teams",
        "shape=mxgraph.microsoft.teams"
    ),
    product!(
        "microsoft",
        "SharePoint",
        "شيربوينت مشاركة",
        "sharepoint sharepoint_online",
        "shape=mxgraph.microsoft.sharepoint"
    ),
    product!(
        "microsoft",
        "OneDrive",
        "ون درايف تخزين",
        "onedrive one_drive",
        "shape=mxgraph.microsoft.onedrive"
    ),
    product!(
        "microsoft",
        "Exchange Online",
        "بريد إكستشينج",
        "exchange exchange_online",
        "shape=mxgraph.microsoft.exchange"
    ),
    product!(
        "reddit",
        "Reddit",
        "ريديت",
        "reddit",
        "shape=mxgraph.reddit.reddit"
    ),
];
pub fn search_products(query: &str) -> impl Iterator<Item = &'static Product> + '_ {
    PRODUCTS.iter().filter(move |p| {
        let words = format!("{} {} {} {}", p.set, p.name, p.ar, p.aliases).to_lowercase();
        query
            .split_whitespace()
            .all(|q| words.contains(&q.to_lowercase()))
    })
}
fn norm(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
pub fn identify(set: &str, key: &str) -> Option<&'static Product> {
    let key = norm(
        key.strip_prefix("icon-service-")
            .unwrap_or(key)
            .trim_start_matches(|c: char| c.is_ascii_digit() || c == '-'),
    );
    let key = key.strip_prefix("iconservice").unwrap_or(&key);
    let key = key
        .strip_suffix("light")
        .or_else(|| key.strip_suffix("dark"))
        .unwrap_or(key);
    PRODUCTS.iter().filter(|p| p.set == set).find(|p| {
        norm(p.name) == key
            || p.aliases
                .split_whitespace()
                .any(|a| norm(a) == key || norm(&format!("{set}{a}")) == key)
    })
}
pub fn product_key(raw: &str) -> Option<(&str, &str)> {
    if raw.len() > 4096 || (!raw.contains("mxgraph.") && !raw.contains("img/lib/")) {
        return None;
    }
    let get = |key: &str| {
        raw.split(';')
            .rev()
            .filter_map(|pair| pair.split_once('='))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v)
    };
    if let Some(path) = get("image") {
        if path.contains([':', '\\', '?', '#']) || path.contains("..") {
            return None;
        }
        let relative = path.strip_prefix("img/lib/")?;
        let (set, file) = relative.split_once('/')?;
        let vendor = match set {
            "azure2" | "azure" => "azure",
            "gcp2" | "gcp" => "gcp",
            "aws4" | "aws3" => "aws",
            "kubernetes" => "kubernetes",
            _ => return None,
        };
        let file = file.rsplit('/').next()?.rsplit_once('.')?.0;
        return Some((vendor, file));
    }
    let key = get("resIcon")
        .or_else(|| get("prIcon"))
        .or_else(|| get("shape"))
        .unwrap_or(raw.split(';').next()?);
    let (family, name) = key.strip_prefix("mxgraph.")?.split_once('.')?;
    let set = match family {
        "aws3" | "aws4" | "aws" => "aws",
        "azure" | "azure2" => "azure",
        "gcp" | "gcp2" => "gcp",
        "kubernetes" | "cisco" | "oci" | "digitalocean" | "cloudflare" | "alibaba"
        | "postgresql" | "python" | "github" | "microsoft" | "reddit" => family,
        _ => return None,
    };
    Some((set, name.rsplit('.').next()?))
}
pub fn display_name(raw: &str) -> Option<String> {
    let (set, key) = product_key(raw)?;
    Some(
        identify(set, key)
            .map(|p| p.name.to_owned())
            .unwrap_or_else(|| {
                key.chars()
                    .take(64)
                    .collect::<String>()
                    .replace(['_', '-'], " ")
            }),
    )
}
#[test]
fn cloud_roundtrip() {
    use crate::edit::DiagramSession;
    for (style, name) in [
        (
            "shape=mxgraph.aws4.resourceIcon;resIcon=mxgraph.aws4.s3;fillColor=#123456;",
            "Amazon S3",
        ),
        (
            "shape=mxgraph.aws3.relational_database_service;",
            "Amazon RDS",
        ),
        (
            "shape=image;image=img/lib/azure2/compute/10021-icon-service-Virtual-Machines.svg;",
            "Azure Virtual Machines",
        ),
        ("shape=mxgraph.azure.sql_database;", "Azure SQL Database"),
        ("shape=mxgraph.gcp2.compute_engine;", "Compute Engine"),
        ("shape=mxgraph.gcp2.compute_engine_icon;", "Compute Engine"),
        ("shape=mxgraph.gcp.cloud_storage;", "Cloud Storage"),
        ("shape=mxgraph.cisco.routers.router;", "Router"),
        (
            "shape=mxgraph.aws4.future_product;opaque=42;",
            "future product",
        ),
    ] {
        let xml = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" vertex="1" parent="1" style="{style}"><mxGeometry width="64" height="64" as="geometry"/></mxCell></root></mxGraphModel>"#
        );
        assert_eq!(display_name(style).as_deref(), Some(name));
        let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        assert!(crate::write::write_drawio(&s).unwrap().contains(style));
        assert!(parse(xml.as_bytes()).unwrap().external.is_empty());
    }
    assert!(product_key("image=img/lib/azure2/../../bad.svg").is_none());
    assert!(product_key("image=https://example.invalid/img/lib/azure2/secret.svg").is_none());
}
pub fn category(raw: &str) -> &'static str {
    let Some((set, key)) = product_key(raw) else {
        return "Service";
    };
    let name = identify(set, key)
        .map(|p| p.name)
        .unwrap_or(key)
        .to_ascii_lowercase();
    for (kind, words) in [
        ("Database", "database sql rds dynamodb postgres bigquery"),
        ("Storage", "storage s3 bucket"),
        ("Queue", "sqs queue pub/sub"),
        ("Cluster", "eks aks kubernetes gke"),
        ("Network", "network vpc subnet"),
        (
            "Compute",
            "compute ec2 virtual_machine machines droplet ecs",
        ),
        ("Function", "lambda function workers"),
        ("Gateway", "gateway"),
        ("Cloud", "cloudfront"),
        ("Router", "router"),
        ("Switch", "switch"),
        ("Security", "security"),
        ("Repository", "github"),
        ("Code", "python"),
        ("Message", "reddit"),
        ("Document", "365"),
        ("User", "user"),
    ] {
        if words.split_whitespace().any(|w| name.contains(w)) {
            return kind;
        }
    }
    "Service"
}
pub(crate) fn badge(raw: &str) -> Option<String> {
    let name = display_name(raw)?;
    let compact = match name.as_str() {
        "Azure Storage Accounts" => "Storage",
        "Azure SQL Database" => "SQL DB",
        "Azure Virtual Machines" => "VM",
        "Azure Virtual Network" => "VNet",
        "Azure Kubernetes Service" => "AKS",
        "Google Kubernetes Engine" => "GKE",
        _ => name
            .strip_prefix("Amazon ")
            .or_else(|| name.strip_prefix("AWS "))
            .unwrap_or(&name),
    };
    Some(compact.to_owned())
}
pub(crate) fn placeholder(
    raw: &str,
    b: Box2,
    ink: crate::Color,
    sign: crate::Color,
) -> Result<Vec<Item>> {
    use crate::{TextBox, preset};
    let mut items = Vec::new();
    for mut sh in preset("roundRect", b, &[("adj", 10000.)])? {
        sh.fill = None;
        if let Some(stroke) = &mut sh.stroke {
            stroke.color = [133, 161, 196, 255];
            stroke.width = 1.;
        }
        items.push(Item::Shape(sh));
    }
    let side = (b.h * 0.52).min(b.w * 0.8);
    items.push(place(
        colored_symbol(category(raw), sign)?,
        Box2::new(b.center().0 - side / 2., b.y + b.h * 0.05, side, side),
    ));
    if let Some(name) = badge(raw) {
        items.push(Item::Text(TextBox {
            bounds: Box2::new(b.x, b.y + b.h * 0.58, b.w, b.h * 0.4),
            text: name,
            size: (b.w / 9.).clamp(8., 13.),
            color: ink,
            ..Default::default()
        }));
    }
    Ok(items)
}
