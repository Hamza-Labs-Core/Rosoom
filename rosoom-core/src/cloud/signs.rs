// SPDX-License-Identifier: MPL-2.0
//! Neutral category symbols. Each follows the same 24-unit grid.
use super::*;
pub static SIGNS: &[(&str, &str)] = &[
    (
        "Database",
        "M4 6C4 2 20 2 20 6S4 10 4 6V18C4 22 20 22 20 18V6M4 12C4 16 20 16 20 12",
    ),
    (
        "Queue",
        "M3 5H21M3 19H21M3 9H7V15H3ZM10 9H14V15H10ZM17 9H21V15H17Z",
    ),
    ("Storage", "M3 5H21L19 20H5ZM3 5Q12 11 21 5M9 12H15"),
    (
        "Network",
        "M9 3H15V8H9ZM3 16H9V21H3ZM15 16H21V21H15ZM12 8V12M6 16V12H18V16",
    ),
    (
        "Compute",
        "M6 6H18V18H6ZM10 10H14V14H10ZM9 3V6M15 3V6M9 18V21M15 18V21M3 9H6M3 15H6M18 9H21M18 15H21",
    ),
    (
        "Security",
        "M12 3L20 6V11Q20 17 12 21Q4 17 4 11V6ZM8 12L11 15L16 9",
    ),
    (
        "User",
        "M8 7A4 4 0 1 0 16 7A4 4 0 1 0 8 7M4 20Q4 14 12 14T20 20Z",
    ),
    (
        "Cloud",
        "M7 18A4 4 0 0 1 6 10A6 6 0 0 1 18 10A4 4 0 0 1 17 18Z",
    ),
    (
        "Cluster",
        "M12 3L16 5V10L12 12L8 10V5ZM7 12L11 14V19L7 21L3 19V14ZM17 12L21 14V19L17 21L13 19V14Z",
    ),
    (
        "Gateway",
        "M5 20V4H19V20M3 20H8M16 20H21M3 12H15M12 9L15 12L12 15",
    ),
    (
        "Server",
        "M4 4H20V10H4ZM4 14H20V20H4ZM7 7H8M7 17H8M12 10V14",
    ),
    ("Analytics", "M4 3V20H21M8 16V11M13 16V5M18 16V8"),
    (
        "Container",
        "M3 8L12 3L21 8V17L12 22L3 17ZM3 8L12 13L21 8M12 13V22M7.5 5.5L16.5 10.5",
    ),
    ("Code", "M8 7L3 12L8 17M16 7L21 12L16 17M14 4L10 20"),
    ("Function", "M6 4H10L18 20H21M4 20L11 7"),
    (
        "Router",
        "M3 10H21V19H3ZM6 14H7M10 14H11M6 10V4M18 10V4M14 15H18",
    ),
    (
        "Switch",
        "M3 5H21V19H3ZM6 9H16M14 7L16 9L14 11M18 15H8M10 13L8 15L10 17",
    ),
    (
        "Firewall",
        "M3 5H21V19H3ZM3 10H21M3 14H21M9 5V10M15 10V14M9 14V19",
    ),
    (
        "Key",
        "M13 9A5 5 0 1 1 9 5L11 5L13 7V9L21 17V21H17V18H14V16L10 12M7 8H8",
    ),
    ("Lock", "M5 10H19V21H5ZM8 10V7A4 4 0 0 1 16 7V10M12 14V17"),
    ("Document", "M5 3H14L19 8V21H5ZM14 3V8H19M9 12H15M9 16H13"),
    ("Folder", "M3 5H10L13 8H21V19H3ZM3 11H21"),
    ("Backup", "M5 8A8 8 0 1 1 4 15M4 4V9H9M12 8V13L15 15"),
    ("Cache", "M14 3L5 14H11L10 21L19 10H13Z"),
    (
        "Stream",
        "M3 7Q7 3 12 7T21 7M3 12Q7 8 12 12T21 12M3 17Q7 13 12 17T21 17",
    ),
    (
        "Event",
        "M6 16V10A6 6 0 0 1 18 10V16L20 18H4ZM10 21H14M12 2V4",
    ),
    (
        "Clock",
        "M12 3A9 9 0 1 1 12 21A9 9 0 1 1 12 3ZM12 7V12L16 14",
    ),
    ("Message", "M3 5H21V17H10L5 21V17H3ZM7 9H17M7 13H13"),
    ("Mail", "M3 5H21V19H3ZM3 6L12 13L21 6"),
    ("Browser", "M3 4H21V20H3ZM3 9H21M6 6.5H7M10 6.5H11"),
    ("Mobile", "M7 3H17V21H7ZM10 6H14M11 18H13"),
    ("Desktop", "M3 4H21V16H3ZM12 16V20M7 20H17"),
    (
        "Region",
        "M3 12A9 9 0 1 0 21 12A9 9 0 1 0 3 12M3 12H21M12 3Q4 12 12 21Q20 12 12 3",
    ),
    (
        "DNS",
        "M3 12A9 9 0 1 1 21 12A9 9 0 1 1 3 12M3 12H21M12 3C6 8 6 16 12 21C18 16 18 8 12 3",
    ),
    (
        "Location",
        "M5 10A7 7 0 1 1 19 10Q19 15 12 21Q5 15 5 10ZM10 10A2 2 0 1 0 14 10A2 2 0 1 0 10 10",
    ),
    (
        "Load balancer",
        "M12 3V9M4 18V13L12 9L20 13V18M1.8 16L4 19L7 16M17 16L20 19L22 16M12 9V20M9 17L12 20L15 17",
    ),
    (
        "Pipeline",
        "M3 5H9V11H3ZM15 13H21V19H15ZM9 8H15V5L20 9L15 12V9M15 16H6V13",
    ),
    (
        "Search",
        "M4 10A6 6 0 1 0 16 10A6 6 0 1 0 4 10M14.5 14.5L21 21",
    ),
    ("Terminal", "M3 5H21V19H3ZM7 9L10 12L7 15M12 15H17"),
    (
        "Repository",
        "M5 5A2 2 0 1 0 9 5A2 2 0 1 0 5 5M5 19A2 2 0 1 0 9 19A2 2 0 1 0 5 19M15 6A2 2 0 1 0 19 6A2 2 0 1 0 15 6M7 7V17M7 15C7 10 17 14 17 8",
    ),
    (
        "Monitor",
        "M3 4H21V17H3ZM8 21H16M12 17V21M6 13L10 9L13 12L18 7",
    ),
    (
        "Service",
        "M4 4H10V10H4ZM14 4H20V10H14ZM4 14H10V20H4ZM14 14H20V20H14Z",
    ),
];
pub const SIGN_INK: crate::Color = [70, 142, 173, 255];
pub const DARK_SIGN_INK: crate::Color = [40, 207, 222, 255];
/// Call on a detached display page before lowering it for the dark canvas.
pub fn brighten_signs(page: &mut crate::edit::DiagramPage) {
    for node in &mut page.nodes {
        if node.stroke == SIGN_INK && node.cloud_style.as_deref().and_then(style_sign).is_some() {
            node.stroke = DARK_SIGN_INK;
        }
    }
}
pub fn symbol(name: &str, dark: bool) -> Result<SvgTree> {
    colored_symbol(name, if dark { DARK_SIGN_INK } else { SIGN_INK })
}
pub fn colored_symbol(name: &str, color: crate::Color) -> Result<SvgTree> {
    // A page is drawn many times with the same few signs.
    type Read = std::collections::HashMap<(String, crate::Color), SvgTree>;
    static READ: std::sync::LazyLock<std::sync::Mutex<Read>> =
        std::sync::LazyLock::new(Default::default);
    let key = (name.to_owned(), color);
    let read = || READ.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tree) = read().get(&key) {
        return Ok(tree.clone());
    }
    let tree = read_svg(symbol_svg(name, color)?.as_bytes())?;
    let mut read = read();
    if read.len() >= 256 {
        read.clear();
    }
    read.insert(key, tree.clone());
    Ok(tree)
}
pub(crate) fn symbol_svg(name: &str, color: crate::Color) -> Result<String> {
    let (_, path) = SIGNS
        .iter()
        .find(|(n, _)| *n == name)
        .ok_or_else(|| anyhow::anyhow!("unknown symbol"))?;
    let ink = format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
    let opacity = f32::from(color[3]) / 255.;
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path stroke-opacity="{opacity:.4}" d="{path}" fill="none" stroke="{ink}" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.65"/></svg>"#
    );
    Ok(svg)
}

pub(crate) fn sign_key(key: &str) -> Option<&'static str> {
    let key = key.strip_prefix("mxgraph.rosoom.")?;
    SIGNS
        .iter()
        .find(|(name, _)| name.replace(' ', "_") == key)
        .map(|(name, _)| *name)
}

pub(crate) fn style_sign(style: &str) -> Option<&'static str> {
    if let Some(key) = style.split(';').find_map(|p| p.strip_prefix("rosoomSign=")) {
        return sign_key(&format!("mxgraph.rosoom.{key}"));
    }
    style
        .split(';')
        .find_map(|p| p.strip_prefix("shape="))
        .and_then(sign_key)
}
#[test]
fn neutral_contrast() {
    let luminance = |[r, g, b, _]: crate::Color| {
        let linear = |v: u8| {
            let n = f64::from(v) / 255.;
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    };
    let ink = luminance(SIGN_INK) + 0.05;
    assert!(ink / (luminance([57, 58, 60, 255]) + 0.05) >= 3.);
    assert!(1.05 / ink >= 3. && ink / (luminance([27, 30, 36, 255]) + 0.05) >= 3.);
    for (name, _) in SIGNS {
        assert!(symbol(name, false).is_ok() && symbol(name, true).is_ok());
    }
}
