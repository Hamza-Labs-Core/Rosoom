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
                "rosoomProduct=",
                $set,
                ".",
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
        "s3"
    ),
    product!(
        "aws",
        "Amazon EC2",
        "خادم أمازون",
        "ec2 elastic_compute_cloud instance",
        "ec2"
    ),
    product!(
        "aws",
        "Amazon EKS",
        "عنقود أمازون",
        "eks elastic_kubernetes_service elastic_container_service_for_kubernetes",
        "eks"
    ),
    product!(
        "aws",
        "Amazon RDS",
        "قاعدة بيانات أمازون",
        "rds relational_database_service",
        "rds"
    ),
    product!(
        "aws",
        "AWS Lambda",
        "دالة لامبدا",
        "lambda lambda_function",
        "lambda"
    ),
    product!(
        "aws",
        "Amazon SQS",
        "طابور رسائل",
        "sqs simple_queue_service",
        "sqs"
    ),
    product!(
        "aws",
        "Amazon VPC",
        "شبكة افتراضية",
        "vpc virtual_private_cloud amazon_virtual_private_cloud",
        "vpc"
    ),
    product!(
        "aws",
        "Amazon CloudFront",
        "توزيع المحتوى",
        "cloudfront",
        "cloudfront"
    ),
    product!(
        "aws",
        "Amazon API Gateway",
        "بوابة واجهات",
        "api_gateway",
        "api_gateway"
    ),
    product!(
        "aws",
        "Amazon DynamoDB",
        "قاعدة بيانات دينامو",
        "dynamodb dynamo_db",
        "dynamodb"
    ),
    product!(
        "azure",
        "Azure Kubernetes Service",
        "عنقود أزور",
        "aks kubernetes_services kubernetes_service azure_kubernetes_services",
        "aks"
    ),
    product!(
        "azure",
        "Azure Virtual Machines",
        "أجهزة أزور الافتراضية",
        "virtual_machines virtual_machine vm",
        "virtual_machines"
    ),
    product!(
        "azure",
        "Azure SQL Database",
        "قاعدة بيانات أزور",
        "sql_database sql_databases",
        "sql_database"
    ),
    product!(
        "azure",
        "Azure Storage Accounts",
        "حساب تخزين أزور",
        "storage_accounts storage_account",
        "storage_accounts"
    ),
    product!(
        "azure",
        "Azure Virtual Network",
        "شبكة أزور",
        "virtual_networks virtual_network vnet",
        "virtual_networks"
    ),
    product!(
        "azure",
        "Azure Functions",
        "دوال أزور",
        "function_apps functions",
        "function_apps"
    ),
    product!(
        "gcp",
        "Google Kubernetes Engine",
        "عنقود جوجل",
        "gke kubernetes_engine container_engine google_kubernetes_engine_gke",
        "gke"
    ),
    product!(
        "gcp",
        "Cloud Storage",
        "تخزين جوجل",
        "cloud_storage gcs",
        "cloud_storage"
    ),
    product!(
        "gcp",
        "Compute Engine",
        "حوسبة جوجل",
        "compute_engine compute_engine_2 compute_engine_icon gce",
        "compute_engine"
    ),
    product!(
        "gcp",
        "Cloud SQL",
        "قاعدة بيانات جوجل",
        "cloud_sql",
        "cloud_sql"
    ),
    product!(
        "gcp",
        "BigQuery",
        "تحليل البيانات",
        "bigquery big_query",
        "bigquery"
    ),
    product!(
        "gcp",
        "Pub/Sub",
        "نشر واشتراك",
        "pubsub pub_sub cloud_pubsub",
        "pubsub"
    ),
    product!(
        "gcp",
        "Cloud Run",
        "تشغيل الحاويات",
        "cloud_run",
        "cloud_run"
    ),
    product!(
        "gcp",
        "Virtual Private Cloud",
        "شبكة جوجل الافتراضية الخاصة",
        "vpc virtual_private_cloud vpc_network",
        "vpc"
    ),
    product!("cisco", "Router", "موجه", "router", "router"),
    product!(
        "cisco",
        "Switch",
        "مبدل شبكة",
        "switch workgroup_switch",
        "switch"
    ),
    product!("oci", "OCI Compute", "حوسبة أوراكل", "compute", "compute"),
    product!("digitalocean", "Droplet", "خادم رقمي", "droplet", "droplet"),
    product!("cloudflare", "Workers", "دوال الحافة", "workers", "workers"),
    product!("alibaba", "ECS", "خادم علي بابا", "ecs", "ecs"),
    product!(
        "postgresql",
        "PostgreSQL",
        "بوستجريس",
        "postgres",
        "postgres"
    ),
    product!("python", "Python", "بايثون", "python", "python"),
    product!("github", "GitHub", "جيت هب", "github", "github"),
    product!("microsoft", "Microsoft 365", "أوفيس", "office", "office"),
    product!(
        "microsoft",
        "Microsoft Teams",
        "تيمز اجتماعات",
        "teams microsoft_teams",
        "teams"
    ),
    product!(
        "microsoft",
        "SharePoint",
        "شيربوينت مشاركة",
        "sharepoint sharepoint_online",
        "sharepoint"
    ),
    product!(
        "microsoft",
        "OneDrive",
        "ون درايف تخزين",
        "onedrive one_drive",
        "onedrive"
    ),
    product!(
        "microsoft",
        "Exchange Online",
        "بريد إكستشينج",
        "exchange exchange_online",
        "exchange"
    ),
    product!("reddit", "Reddit", "ريديت", "reddit", "reddit"),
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
    if let Some(code) = raw
        .split(';')
        .rev()
        .find_map(|f| f.strip_prefix("rosoomProduct="))
    {
        let (set, key) = code.split_once('.')?;
        if set == "local"
            && key.len() <= 400
            && key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"%-_.".contains(&c))
        {
            return Some((set, key));
        }
        return (code.len() <= 128 && identify(set, key).is_some()).then_some((set, key));
    }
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
    let (family, name) = if let Some(rest) = key.strip_prefix("mxgraph.") {
        rest.split_once('.')?
    } else {
        let family = get("shape")?.strip_prefix("mxgraph.")?.split_once('.')?.0;
        (family, key)
    };
    let set = match family {
        "aws3" | "aws4" | "aws" => "aws",
        "azure" | "azure2" => "azure",
        "gcp" | "gcp2" => "gcp",
        "cisco19" => "cisco",
        "local" | "kubernetes" | "cisco" | "oci" | "digitalocean" | "cloudflare" | "alibaba"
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
        (
            "shape=mxgraph.gcp2.virtual_private_cloud;opaque=42;",
            "Virtual Private Cloud",
        ),
        ("shape=mxgraph.azure.aks;", "Azure Kubernetes Service"),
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
    if name == "virtual private cloud" {
        return "Network";
    }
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
/// Only the exact symbol we generated may be upgraded. draw.io can
/// replace a picture without clearing the custom marker on its cell.
pub(crate) fn has_product_picture(raw: &str) -> bool {
    if !raw.contains("rosoomProduct=") {
        return false;
    }
    let Some((url, tail)) = crate::embedded::source(raw) else {
        return false;
    };
    if !raw.split(';').any(|v| v == "rosoomFallback=1") {
        return true;
    }
    let Ok(expected) = symbol_svg(category(raw), SIGN_INK) else {
        return true;
    };
    let encoded = if let Some(data) = url.strip_prefix("data:image/svg+xml,") {
        if data.starts_with('%') || data.starts_with('<') {
            return !percent_encoding::percent_decode_str(data).eq(expected.bytes());
        }
        data
    } else if url == "data:image/svg+xml"
        && let Some(data) = tail.strip_prefix("base64,")
    {
        data.split(';').next().unwrap_or_default()
    } else {
        return true;
    };
    use base64::{Engine, engine::general_purpose::STANDARD};
    encoded != STANDARD.encode(expected)
}
pub(crate) fn embedded_logo(raw: &str) -> bool {
    raw.contains("rosoomProduct=")
        && !raw.contains("rosoomFallback=1")
        && raw.contains("image=data:image/")
        && product_key(raw).is_some_and(|(set, _)| set != "local")
}
// Rosoom placeholders stack the editable caption and the product name.
// Leave room for Arabic marks while preserving imported stencil spacing.
pub(crate) fn service_gap(raw: &str, size: f32) -> f32 {
    if raw.contains("rosoomProduct=") {
        size * 1.8
    } else {
        size * 1.28
    }
}

pub(crate) fn service_name(raw: &str, label: &str) -> Option<String> {
    let (set, _) = product_key(raw)?;
    if has_product_picture(raw) || matches!(set, "kubernetes" | "local") {
        return None;
    }
    let name = display_name(raw)?;
    (!name.is_empty() && !label.to_lowercase().contains(&name.to_lowercase())).then_some(name)
}
pub(crate) fn placeholder(raw: &str, b: Box2, sign: crate::Color) -> Result<Item> {
    Ok(place(colored_symbol(category(raw), sign)?, b))
}

/// Keep the approved source bytes and product identity together. Imported
/// foreign cells retain their source style even when previewing a local set.
pub(crate) fn portable_style(raw: &str, art: Option<&Artwork>) -> Arc<str> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    if !raw.contains("rosoomProduct=") {
        return raw.into();
    }
    let Some(Artwork::Bytes(bytes)) = art else {
        return raw.into();
    };
    inline_art(raw, "svg+xml", &STANDARD.encode(bytes))
}
pub(crate) fn inline_art(raw: &str, mime: &str, encoded: &str) -> Arc<str> {
    if !raw.contains("rosoomProduct=") {
        return raw.into();
    }
    let mut out = format!(
        "shape=image;aspect=fixed;image=data:image/{mime},{encoded};fillColor=none;strokeColor=none;"
    );
    for pair in raw.split(';').filter(|p| !p.is_empty()) {
        if !matches!(
            pair.split_once('=').map(|p| p.0),
            Some(
                "shape"
                    | "aspect"
                    | "image"
                    | "fillColor"
                    | "strokeColor"
                    | "rosoomFallback"
                    | "flipH"
                    | "flipV"
                    | "rotation"
                    | "direction"
                    | "imageFlipH"
                    | "imageFlipV"
            )
        ) {
            out.push_str(pair);
            out.push(';');
        }
    }
    out.into()
}
