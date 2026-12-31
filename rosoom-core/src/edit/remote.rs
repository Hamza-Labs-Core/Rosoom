// SPDX-License-Identifier: MPL-2.0
//! Live tables: rows for a page's shapes, read from an `https://` address.
//!
//! This module decides what may be asked for and what an answer means. It never
//! opens a connection itself: the desktop app and the tests hand it a [`Fetch`].
//! Sign-in details stay in memory. They are never part of a [`RemoteTable`], so
//! no file that Rosoom writes can hold them.
use super::sheet::{
    GRAPHICS_KEY, MAX_COLS, MAX_ROWS, MAX_SHEET_BYTES, clean_cell_value, delimited_rows, is_label,
    key_column, table_from_rows, workbook_rows,
};
use super::*;
use serde_json::Value;
use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

/// The page data entry that holds a page's live link.
pub(crate) const LINK_KEY: &str = "rosoomDataLinkV1";
/// In that entry, the columns that the last good read had.
const TITLES: &str = "titles";
const MAX_ADDRESS_BYTES: usize = 4096;
const MAX_SIGN_IN_BYTES: usize = 8 * 1024;
const MAX_REDIRECTS: usize = 5;
const MAX_ANSWERS: usize = 64;
const MAX_DEPTH: usize = 3;

/// How the rows are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableFormat {
    /// Decide from the answer itself.
    #[default]
    Auto,
    Csv,
    Tsv,
    Xlsx,
    /// An array of objects, or an object that holds one.
    Json,
    /// An OData feed: `{ "value": [...] }`, in one or more answers.
    OData,
    /// A SharePoint or Microsoft Lists list, from its REST address or from Graph.
    SharePoint,
}

impl TableFormat {
    pub const ALL: [Self; 7] = [
        Self::Auto,
        Self::Csv,
        Self::Tsv,
        Self::Xlsx,
        Self::Json,
        Self::OData,
        Self::SharePoint,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Xlsx => "xlsx",
            Self::Json => "json",
            Self::OData => "odata",
            Self::SharePoint => "sharepoint",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.code() == code)
    }

    fn is_json(self) -> bool {
        matches!(self, Self::Json | Self::OData | Self::SharePoint)
    }

    fn accept(self) -> &'static str {
        match self {
            Self::Auto => "application/json, text/csv, text/tab-separated-values, */*;q=0.5",
            Self::Csv => "text/csv, */*;q=0.5",
            Self::Tsv => "text/tab-separated-values, */*;q=0.5",
            Self::Xlsx => {
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet, */*;q=0.5"
            }
            Self::Json | Self::OData | Self::SharePoint => "application/json",
        }
    }
}

/// A table at a web address. It has no place for sign-in details.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RemoteTable {
    /// An address that [`check_address`] accepted.
    pub address: String,
    pub format: TableFormat,
    /// Where the rows are in a JSON answer, such as `data.items`. Empty finds them.
    pub records: String,
    /// The columns to keep. Empty keeps all of them.
    pub columns: Vec<String>,
}

/// The address can hold a key, so it is never printed.
impl fmt::Debug for RemoteTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteTable")
            .field("format", &self.format)
            .field("columns", &self.columns.len())
            .finish_non_exhaustive()
    }
}

/// Where the rows on a page come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataSource {
    /// A file that the person picked. Its path is not kept.
    File { format: TableFormat },
    /// A table that can be read again from its address.
    Remote(RemoteTable),
}

/// Why a table could not be read or used. It holds no address and no content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkFault {
    /// Not an `https://` address that Rosoom can use.
    Address,
    /// An address on this computer or on a private network.
    Private,
    /// The sign-in header is not one that can be sent.
    SignIn,
    Network,
    Timeout,
    /// Too many redirects, or one to an address that is not allowed.
    Redirect,
    /// The server answered with this status.
    Status(u16),
    TooLarge,
    /// The answer is a web page, often one that asks for a sign-in.
    WebPage,
    /// The answer is not a table in the chosen format.
    Format,
    /// The JSON answer has no rows at the record path.
    Records,
    KeyColumn,
    /// A column that this page uses is gone.
    Schema,
    Locked,
    /// The rows do not fit in the diagram.
    Diagram,
}

impl LinkFault {
    /// A fixed word for the log.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::Private => "private-address",
            Self::SignIn => "sign-in",
            Self::Network => "network",
            Self::Timeout => "timeout",
            Self::Redirect => "redirect",
            Self::Status(_) => "status",
            Self::TooLarge => "too-large",
            Self::WebPage => "web-page",
            Self::Format => "format",
            Self::Records => "records",
            Self::KeyColumn => "key-column",
            Self::Schema => "schema",
            Self::Locked => "locked",
            Self::Diagram => "diagram",
        }
    }
}

impl fmt::Display for LinkFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for LinkFault {}

type Answer<T> = std::result::Result<T, LinkFault>;

/// One HTTP answer. Redirects come back as they are and are never followed by
/// the [`Fetch`].
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub status: u16,
    /// The `Content-Type`.
    pub kind: String,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

/// What sends one GET request.
pub trait Fetch {
    /// Read at most `most` bytes, or give [`LinkFault::TooLarge`].
    fn get(&self, address: &str, headers: &[(&str, &str)], most: usize) -> Answer<Reply>;
}

/// A sign-in header for this session only.
#[derive(Clone, PartialEq, Eq)]
pub struct SignIn {
    name: String,
    value: String,
}

impl fmt::Debug for SignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignIn(…)")
    }
}

impl SignIn {
    /// Read `Name: value`, an `Authorization` value such as `Bearer …`, or a
    /// token alone. Empty text means no sign-in.
    pub fn parse(text: &str) -> Answer<Option<Self>> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let printable = text.bytes().all(|b| (b' '..=b'~').contains(&b));
        if text.len() > MAX_SIGN_IN_BYTES || !printable {
            return Err(LinkFault::SignIn);
        }
        let is_name = |name: &str| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        };
        let (name, value) = match text.split_once(':') {
            Some((name, value)) if is_name(name.trim()) => {
                (name.trim().to_owned(), value.trim().to_owned())
            }
            _ if text.contains(' ') => ("Authorization".to_owned(), text.to_owned()),
            _ => ("Authorization".to_owned(), format!("Bearer {text}")),
        };
        let lower = name.to_ascii_lowercase();
        // These would change where the request goes or how it is framed.
        let framing = matches!(
            lower.as_str(),
            "host"
                | "connection"
                | "content-length"
                | "transfer-encoding"
                | "te"
                | "trailer"
                | "upgrade"
                | "expect"
        ) || lower.starts_with("proxy-");
        if value.is_empty() || framing {
            return Err(LinkFault::SignIn);
        }
        Ok(Some(Self { name, value }))
    }

    /// The header as text that [`SignIn::parse`] reads, to show it to the person
    /// who typed it.
    pub fn header(&self) -> String {
        format!("{}: {}", self.name, self.value)
    }
}

/// Whether an address is on the public internet.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => {
            let part = ip.segments();
            // Some networks reach the IPv4 internet through this prefix.
            if part[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [.., a, b, c, d] = ip.octets();
                return is_public_v4(Ipv4Addr::new(a, b, c, d));
            }
            is_public_v6(part)
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        || a >= 224
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (18..20).contains(&b)))
}

fn is_public_v6(part: [u16; 8]) -> bool {
    // Only 2000::/3 is handed out. Inside it, leave out the ranges for
    // documentation, protocols and tunnels to IPv4 addresses.
    part[0] & 0xe000 == 0x2000
        && !(part[0] == 0x2001 && (part[1] < 0x0200 || part[1] == 0x0db8))
        && part[0] != 0x2002
        && !(part[0] == 0x3fff && part[1] < 0x1000)
}

fn host_fault(host: &str) -> Option<LinkFault> {
    if let Some(inside) = host.strip_prefix('[') {
        let Some(ip) = inside
            .strip_suffix(']')
            .and_then(|ip| ip.parse::<Ipv6Addr>().ok())
        else {
            return Some(LinkFault::Address);
        };
        return (!is_public_ip(ip.into())).then_some(LinkFault::Private);
    }
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    let named = host.len() <= 253
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        });
    if !named {
        return Some(LinkFault::Address);
    }
    let last = labels[labels.len() - 1];
    // Some systems read 2130706433, 0x7f.1 and 0177.0.0.1 as addresses too.
    if last.bytes().all(|b| b.is_ascii_digit()) || last.starts_with("0x") {
        return match host.parse::<Ipv4Addr>() {
            Ok(ip) if is_public_v4(ip) => None,
            _ => Some(LinkFault::Private),
        };
    }
    let private = labels.len() == 1
        || matches!(
            last,
            "localhost" | "local" | "internal" | "intranet" | "lan" | "home" | "corp" | "private"
        )
        || host.ends_with(".home.arpa");
    private.then_some(LinkFault::Private)
}

/// The host and port of an address that [`check_address`] accepted.
fn origin(address: &str) -> &str {
    let rest = address.strip_prefix("https://").unwrap_or(address);
    &rest[..rest.find(['/', '?']).unwrap_or(rest.len())]
}

/// Check a web address and write it in one way: `https://`, a lower-case host,
/// no default port and no fragment.
pub fn check_address(text: &str) -> Answer<String> {
    let text = text.trim();
    if text.len() > MAX_ADDRESS_BYTES || text.chars().any(char::is_control) || text.contains('\\') {
        return Err(LinkFault::Address);
    }
    let rest = match text.split_at_checked(8) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https://") => rest,
        _ => return Err(LinkFault::Address),
    };
    let rest = rest.split('#').next().unwrap_or_default();
    let (place, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    // A name and password in the address would be saved with it.
    if place.contains('@') {
        return Err(LinkFault::Address);
    }
    let (host, port) = match place.rfind(':') {
        Some(at) if !place[at..].contains(']') => {
            let port = &place[at + 1..];
            let port: u16 = port
                .bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| port.parse::<u16>().ok())
                .flatten()
                .filter(|port| *port != 0)
                .ok_or(LinkFault::Address)?;
            (&place[..at], port)
        }
        _ => (place, 443),
    };
    if let Some(fault) = host_fault(host) {
        return Err(fault);
    }
    let mut out = format!("https://{}", host.to_ascii_lowercase());
    if port != 443 {
        out.push_str(&format!(":{port}"));
    }
    if !path.starts_with('/') {
        out.push('/');
    }
    for byte in path.bytes() {
        let plain = (b'!'..=b'~').contains(&byte)
            && !matches!(byte, b'"' | b'<' | b'>' | b'`' | b'{' | b'}' | b'|' | b'^');
        if plain {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    if out.len() > MAX_ADDRESS_BYTES {
        return Err(LinkFault::Address);
    }
    Ok(out)
}

/// The address that `to` means on the page `from`, with the same checks as
/// [`check_address`].
pub fn join_address(from: &str, to: &str) -> Answer<String> {
    let to = to.trim();
    let base = &from[..from.find('?').unwrap_or(from.len())];
    let whole = if to.contains("://") && !to.starts_with(['/', '?', '.']) {
        to.to_owned()
    } else if to.starts_with("//") {
        format!("https:{to}")
    } else if to.starts_with('/') {
        format!("https://{}{to}", origin(from))
    } else if to.starts_with('?') {
        format!("{base}{to}")
    } else {
        format!("{}{to}", base.rfind('/').map_or("", |at| &base[..=at]))
    };
    check_address(&whole).map_err(|fault| match fault {
        LinkFault::Private => LinkFault::Private,
        _ => LinkFault::Redirect,
    })
}

impl RemoteTable {
    /// Whether the address may be written into a diagram. Keys are often put in
    /// the query, so only settings that are known to be harmless are saved.
    pub fn can_be_saved(&self) -> bool {
        let Some((_, query)) = self.address.split_once('?') else {
            return true;
        };
        query
            .split('&')
            .filter(|part| !part.is_empty())
            .all(|part| {
                let name = part.split('=').next().unwrap_or_default();
                let name = percent_encoding::percent_decode_str(name).decode_utf8_lossy();
                matches!(
                    &*name.to_ascii_lowercase(),
                    "$select"
                        | "$filter"
                        | "$expand"
                        | "$top"
                        | "$skip"
                        | "$orderby"
                        | "$count"
                        | "$format"
                        | "$search"
                        | "expand"
                        | "format"
                        | "gid"
                        | "output"
                        | "single"
                        | "sheet"
                        | "range"
                        | "tqx"
                        | "limit"
                        | "page"
                        | "per_page"
                        | "lang"
                )
            })
    }
}

impl DataSource {
    /// Read rows in this source's format.
    pub fn read(&self, bytes: &[u8]) -> Answer<SheetTable> {
        match self {
            Self::File { format } => {
                let body = Body {
                    kind: "",
                    address: "",
                    bytes,
                };
                match body.format(*format)? {
                    format if format.is_json() => {
                        let mut rows = Records::default();
                        rows.add(&json(bytes)?, "", &[], "")?;
                        rows.table()
                    }
                    format => body.table(format),
                }
            }
            Self::Remote(table) => {
                let one = One(bytes);
                load_table(table, "", None, &one).map(|loaded| loaded.table)
            }
        }
    }

    /// `titles` are the columns of the last good read.
    fn save(&self, titles: &[String]) -> Option<String> {
        let mut saved = match self {
            Self::File { format } => serde_json::json!({ "from": "file", "format": format.code() }),
            Self::Remote(table) if table.can_be_saved() => serde_json::json!({
                "from": "web",
                "address": table.address,
                "format": table.format.code(),
                "records": table.records,
                "columns": table.columns,
            }),
            // The file only says that there was a link.
            Self::Remote(_) => serde_json::json!({ "from": "web" }),
        };
        let fits = |saved: &Value| Some(saved.to_string()).filter(|text| text.len() <= 16 * 1024);
        if matches!(self, Self::Remote(_)) && !titles.is_empty() {
            let mut titles = titles.to_vec();
            titles.sort();
            let bare = saved.clone();
            saved[TITLES] = titles.into();
            return fits(&saved).or_else(|| fits(&bare));
        }
        fits(&saved)
    }

    fn load(text: &str) -> Option<Self> {
        let saved: Value = serde_json::from_str(text).ok()?;
        let word = |name: &str| saved.get(name).and_then(Value::as_str).unwrap_or_default();
        let format = TableFormat::from_code(word("format")).unwrap_or_default();
        match word("from") {
            "file" => Some(Self::File { format }),
            "web" => Some(Self::Remote(RemoteTable {
                address: check_address(word("address")).ok()?,
                format,
                records: word("records").to_owned(),
                columns: saved
                    .get("columns")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|name| name.as_str().map(str::to_owned))
                    .take(MAX_COLS)
                    .collect(),
            })),
            _ => None,
        }
    }
}

/// The table that a page was linked to in this session, with a number that no
/// other link has. A file may only say that there was a link, so this is what
/// tells two such links apart. It follows undo and redo with the page and is not
/// part of what the page holds, so any two of them are equal.
#[derive(Clone, Debug, Default)]
pub(crate) struct LiveSource(Option<std::sync::Arc<(u64, RemoteTable)>>);

impl LiveSource {
    fn new(table: &RemoteTable) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self(Some(std::sync::Arc::new((id, table.clone()))))
    }

    fn id(&self) -> Option<u64> {
        self.0.as_deref().map(|(id, _)| *id)
    }
}

impl PartialEq for LiveSource {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Bytes that are already here, as the one answer to a request.
struct One<'a>(&'a [u8]);

impl Fetch for One<'_> {
    fn get(&self, _: &str, _: &[(&str, &str)], most: usize) -> Answer<Reply> {
        if self.0.len() > most {
            return Err(LinkFault::TooLarge);
        }
        Ok(Reply {
            status: 200,
            body: self.0.to_vec(),
            ..Reply::default()
        })
    }
}

/// A table that was read, and how much was read for it.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub table: SheetTable,
    pub bytes: usize,
    /// How many answers the rows came in.
    pub answers: usize,
}

struct Body<'a> {
    kind: &'a str,
    address: &'a str,
    bytes: &'a [u8],
}

impl Body<'_> {
    fn format(&self, wanted: TableFormat) -> Answer<TableFormat> {
        let text = self
            .bytes
            .strip_prefix(b"\xEF\xBB\xBF")
            .unwrap_or(self.bytes)
            .trim_ascii_start();
        let kind = self.kind.to_ascii_lowercase();
        let start = text[..text.len().min(15)].to_ascii_lowercase();
        if start.starts_with(b"<!doctype html") || start.starts_with(b"<html") {
            return Err(LinkFault::WebPage);
        }
        if wanted != TableFormat::Auto {
            return Ok(wanted);
        }
        let path = self.address.split('?').next().unwrap_or_default();
        let path = path.to_ascii_lowercase();
        let first = text.split(|b| *b == b'\n').next().unwrap_or_default();
        if text.starts_with(b"<") {
            return Err(LinkFault::Format);
        }
        Ok(
            if self.bytes.starts_with(b"PK\x03\x04") || kind.contains("spreadsheetml") {
                TableFormat::Xlsx
            } else if kind.contains("tab-separated") {
                TableFormat::Tsv
            } else if kind.contains("json") || text.starts_with(b"{") || text.starts_with(b"[") {
                TableFormat::Json
            } else if kind.contains("html") {
                return Err(LinkFault::WebPage);
            } else if path.ends_with(".tsv") || (first.contains(&b'\t') && !first.contains(&b',')) {
                TableFormat::Tsv
            } else {
                TableFormat::Csv
            },
        )
    }

    /// The rows of a CSV, TSV or Excel answer.
    fn table(&self, format: TableFormat) -> Answer<SheetTable> {
        match format {
            TableFormat::Xlsx => workbook_rows(self.bytes),
            TableFormat::Tsv => delimited_rows(self.bytes, b'\t'),
            _ => delimited_rows(self.bytes, b','),
        }
        .and_then(table_from_rows)
        .map_err(table_fault)
    }
}

fn table_fault(error: anyhow::Error) -> LinkFault {
    let text = error.to_string();
    if ["too large", "too many", "budget"]
        .iter()
        .any(|word| text.contains(word))
    {
        LinkFault::TooLarge
    } else {
        LinkFault::Format
    }
}

fn json(bytes: &[u8]) -> Answer<Value> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice(bytes).map_err(|_| LinkFault::Format)
}

fn same_name(one: &str, other: &str) -> bool {
    let (one, other) = (one.trim(), other.trim());
    one.to_lowercase() == other.to_lowercase()
        || normalize_property_name(one)
            .zip(normalize_property_name(other))
            .is_some_and(|(one, other)| one.eq_ignore_ascii_case(&other))
}

/// Rows from one or more JSON answers.
#[derive(Default)]
struct Records {
    names: Vec<String>,
    place: HashMap<String, usize>,
    rows: Vec<Vec<String>>,
    bytes: usize,
}

impl Records {
    fn find<'a>(value: &'a Value, path: &str) -> Answer<&'a [Value]> {
        let path = path.trim();
        let path = path.strip_prefix('$').unwrap_or(path);
        let mut at = value;
        if path.trim_matches('.').is_empty() {
            if let Some(rows) = value.as_array() {
                return Ok(rows);
            }
            // Older OData and SharePoint answers put everything in `d`.
            let inside = value.get("d").filter(|d| d.is_object() || d.is_array());
            let inside = inside.unwrap_or(value);
            if let Some(rows) = inside.as_array() {
                return Ok(rows);
            }
            return ["value", "rows", "data", "results", "items", "records"]
                .iter()
                .find_map(|name| inside.get(name).and_then(Value::as_array))
                .map(Vec::as_slice)
                .ok_or(LinkFault::Records);
        }
        for step in path.split('.').filter(|step| !step.is_empty()) {
            let (name, places) = step.split_at(step.find('[').unwrap_or(step.len()));
            if !name.is_empty() {
                at = at.get(name).ok_or(LinkFault::Records)?;
            }
            for place in places.split('[').skip(1) {
                let place: usize = place
                    .strip_suffix(']')
                    .and_then(|place| place.trim().parse().ok())
                    .ok_or(LinkFault::Records)?;
                at = at.get(place).ok_or(LinkFault::Records)?;
            }
        }
        at.as_array().map(Vec::as_slice).ok_or(LinkFault::Records)
    }

    fn add(&mut self, value: &Value, path: &str, columns: &[String], key: &str) -> Answer<()> {
        let rows = Self::find(value, path)?;
        // `{ "columns": [...], "rows": [[...], ...] }`
        let titles: Vec<String> = value
            .get("columns")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|title| {
                let name = title.get("name").or_else(|| title.get("title"));
                name.unwrap_or(title)
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        let mut first: Option<Vec<String>> = (!titles.is_empty()).then_some(titles);
        for row in rows {
            let mut cells = Vec::new();
            match row {
                Value::Object(fields) => {
                    // Graph puts a list item's columns in `fields`.
                    let inside = fields.get("fields").and_then(Value::as_object);
                    for (name, value) in fields {
                        let hidden = inside
                            .is_some_and(|inside| name == "fields" || inside.contains_key(name));
                        if !hidden {
                            flatten(name, value, 1, &mut cells);
                        }
                    }
                    for (name, value) in inside.into_iter().flatten() {
                        flatten(name, value, 1, &mut cells);
                    }
                }
                Value::Array(row) => {
                    let texts = row.iter().map(|cell| scalar(cell).unwrap_or_default());
                    let Some(titles) = &first else {
                        first = Some(texts.collect());
                        continue;
                    };
                    cells.extend(titles.iter().cloned().zip(texts));
                }
                _ => return Err(LinkFault::Records),
            }
            if self.rows.len() >= MAX_ROWS {
                return Err(LinkFault::TooLarge);
            }
            let mut out = vec![String::new(); self.names.len()];
            for (name, text) in cells {
                let wanted = columns.is_empty()
                    || columns.iter().any(|column| same_name(column, &name))
                    || (!key.trim().is_empty() && same_name(key, &name));
                if !wanted || name.trim().is_empty() {
                    continue;
                }
                let at = match self.place.get(&name) {
                    Some(at) => *at,
                    None if self.names.len() >= MAX_COLS => return Err(LinkFault::TooLarge),
                    None => {
                        self.names.push(name.clone());
                        self.place.insert(name, self.names.len() - 1);
                        self.names.len() - 1
                    }
                };
                self.bytes += text.len();
                if self.bytes > MAX_SHEET_BYTES {
                    return Err(LinkFault::TooLarge);
                }
                if out.len() <= at {
                    out.resize(at + 1, String::new());
                }
                out[at] = text;
            }
            self.rows.push(out);
        }
        Ok(())
    }

    fn table(self) -> Answer<SheetTable> {
        if self.names.is_empty() {
            // Rows without one wanted column are not the same as no rows.
            return Err(if self.rows.is_empty() {
                LinkFault::Records
            } else {
                LinkFault::Schema
            });
        }
        // Objects have no first column, so put what looks like a key there.
        let mut order: Vec<usize> = (0..self.names.len()).collect();
        order.sort_by_key(|at| {
            !["id", "key"]
                .iter()
                .any(|name| self.names[*at].eq_ignore_ascii_case(name))
        });
        let mut rows = vec![
            order
                .iter()
                .map(|at| self.names[*at].clone())
                .collect::<Vec<_>>(),
        ];
        rows.extend(self.rows.into_iter().map(|row| {
            order
                .iter()
                .map(|at| row.get(*at).cloned().unwrap_or_default())
                .collect()
        }));
        table_from_rows(rows).map_err(table_fault)
    }
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some(String::new()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Number(value) => Some(value.to_string()),
        Value::String(value) => Some(clean_cell_value(value)),
        Value::Array(_) | Value::Object(_) => None,
    }
}

fn flatten(name: &str, value: &Value, depth: usize, out: &mut Vec<(String, String)>) {
    let about = name.starts_with("odata.")
        || name.contains("@odata.")
        || matches!(name.rsplit('.').next(), Some("__metadata" | "__deferred"));
    if about {
        return;
    }
    if let Some(text) = scalar(value) {
        out.push((name.to_owned(), text));
        return;
    }
    match value {
        Value::Array(values) => {
            let texts: Option<Vec<String>> = values.iter().map(scalar).collect();
            if let Some(texts) = texts {
                out.push((name.to_owned(), clean_cell_value(&texts.join(", "))));
            }
        }
        Value::Object(fields) if depth < MAX_DEPTH => {
            for (inside, value) in fields {
                flatten(&format!("{name}.{inside}"), value, depth + 1, out);
            }
        }
        _ => {}
    }
}

/// Keep the wanted columns, in the order they were asked for, and the key.
fn project(table: SheetTable, columns: &[String], key: &str) -> Answer<SheetTable> {
    if columns.is_empty() {
        return Ok(table);
    }
    let find = |name: &str| {
        table
            .headers
            .iter()
            .position(|title| same_name(title, name))
    };
    let mut keep = Vec::new();
    if !key.trim().is_empty() {
        keep.push(find(key).ok_or(LinkFault::KeyColumn)?);
    }
    for column in columns {
        let at = find(column).ok_or(LinkFault::Schema)?;
        if !keep.contains(&at) {
            keep.push(at);
        }
    }
    let pick = |row: &[String]| keep.iter().map(|at| row[*at].clone()).collect();
    Ok(SheetTable {
        headers: pick(&table.headers),
        attributes: pick(&table.attributes),
        rows: table.rows.iter().map(|row| pick(row)).collect(),
    })
}

/// Read a whole table. `key` is the key column, which is always kept.
pub fn load_table(
    link: &RemoteTable,
    key: &str,
    sign_in: Option<&SignIn>,
    fetch: &dyn Fetch,
) -> Answer<Loaded> {
    // Bytes that are already here have no address.
    let start = match &*link.address {
        "" => String::new(),
        address => check_address(address)?,
    };
    let accept = link.format.accept();
    let mut address = start.clone();
    let mut records = Records::default();
    let mut bytes = 0;
    for answers in 1..=MAX_ANSWERS {
        let reply = {
            let most = MAX_SHEET_BYTES.saturating_sub(bytes);
            get(&start, &mut address, accept, sign_in, fetch, most)?
        };
        bytes += reply.body.len();
        let body = Body {
            kind: &reply.kind,
            address: &address,
            bytes: &reply.body,
        };
        let format = body.format(link.format)?;
        if !format.is_json() {
            if answers > 1 {
                return Err(LinkFault::Format);
            }
            let table = project(body.table(format)?, &link.columns, key)?;
            return Ok(Loaded {
                table,
                bytes,
                answers,
            });
        }
        let value = json(&reply.body)?;
        records.add(&value, &link.records, &link.columns, key)?;
        let next = ["@odata.nextLink", "odata.nextLink"]
            .iter()
            .find_map(|name| value.get(name))
            .or_else(|| value.get("d").and_then(|inside| inside.get("__next")))
            .and_then(Value::as_str)
            .filter(|_| !start.is_empty());
        let Some(next) = next else {
            let table = project(records.table()?, &link.columns, key)?;
            return Ok(Loaded {
                table,
                bytes,
                answers,
            });
        };
        let next = join_address(&address, next)?;
        if origin(&next) != origin(&address) {
            return Err(LinkFault::Redirect);
        }
        address = next;
    }
    Err(LinkFault::TooLarge)
}

/// Read one public file, such as a stencil pack. The address that the redirects
/// ended at comes with it.
pub fn fetch_file(address: &str, most: usize, fetch: &dyn Fetch) -> Answer<(String, Vec<u8>)> {
    let start = check_address(address)?;
    let mut address = start.clone();
    let reply = get(&start, &mut address, "*/*", None, fetch, most)?;
    Ok((address, reply.body))
}

/// One answer, after its redirects. Every place on the way is checked.
fn get(
    start: &str,
    address: &mut String,
    accept: &str,
    sign_in: Option<&SignIn>,
    fetch: &dyn Fetch,
    most: usize,
) -> Answer<Reply> {
    for _ in 0..=MAX_REDIRECTS {
        let mut headers = vec![("Accept", accept)];
        // Another server must never see the sign-in.
        if let Some(sign_in) = sign_in.filter(|_| origin(address) == origin(start)) {
            headers.push((sign_in.name.as_str(), sign_in.value.as_str()));
        }
        let reply = fetch.get(address, &headers, most)?;
        if reply.body.len() > most {
            return Err(LinkFault::TooLarge);
        }
        match reply.status {
            200 | 203 => return Ok(reply),
            301 | 302 | 303 | 307 | 308 => {
                let to = reply.location.as_deref().ok_or(LinkFault::Redirect)?;
                *address = join_address(address, to)?;
            }
            status => return Err(LinkFault::Status(status)),
        }
    }
    Err(LinkFault::Redirect)
}

/// What is different between two reads of a table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableDiff {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

/// What a refresh did to the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkReport {
    pub diff: TableDiff,
    pub outcome: SheetLinkOutcome,
    /// Whether the page is different now, which makes one undo step.
    pub changed: bool,
}

fn compare(before: Option<&SheetTable>, now: &SheetTable, config: &SheetLinkConfig) -> TableDiff {
    fn rows(table: &SheetTable, at: usize) -> HashMap<&str, &[String]> {
        let mut rows = HashMap::new();
        for row in &table.rows {
            let key = row.get(at).map(|key| key.trim()).unwrap_or_default();
            if !key.is_empty() {
                rows.entry(key).or_insert(row.as_slice());
            }
        }
        rows
    }
    let new = key_column(now, config).map(|at| rows(now, at));
    let new = new.unwrap_or_default();
    let Some((before, at)) = before.and_then(|t| key_column(t, config).map(|at| (t, at))) else {
        return TableDiff {
            added: new.len(),
            ..TableDiff::default()
        };
    };
    let old = rows(before, at);
    // Columns can move without the rows having changed.
    let columns: Vec<Option<usize>> = now
        .attributes
        .iter()
        .map(|name| before.attributes.iter().position(|old| old == name))
        .collect();
    let mut diff = TableDiff::default();
    for (key, row) in &new {
        match old.get(key) {
            None => diff.added += 1,
            Some(old) => {
                let same = columns
                    .iter()
                    .zip(*row)
                    .all(|(at, text)| at.is_some_and(|at| old.get(at) == Some(text)));
                diff.updated += usize::from(!same);
            }
        }
    }
    diff.removed = old.keys().filter(|key| !new.contains_key(*key)).count();
    diff
}

fn has_column(table: &SheetTable, name: &str) -> bool {
    let mut titles = table.headers.iter().chain(&table.attributes);
    titles.any(|title| same_name(title, name))
}

impl DiagramPage {
    /// What the file says about a live link.
    fn live_link(&self) -> Option<Value> {
        let text = self.data.as_deref()?.value(LINK_KEY)?;
        let saved: Value = serde_json::from_str(text).ok()?;
        (saved.get("from").and_then(Value::as_str) == Some("web")).then_some(saved)
    }

    fn is_linked_to(&self, table: &RemoteTable) -> bool {
        if self.live_link().is_none() {
            return false;
        }
        let text = self.data.as_deref().and_then(|data| data.value(LINK_KEY));
        let saved = match text.and_then(DataSource::load) {
            Some(DataSource::Remote(saved)) => Some(saved == *table),
            _ => None,
        };
        let here = self.live.0.as_deref().map(|(_, live)| live == table);
        match (saved, here) {
            (None, None) => false,
            (saved, here) => saved != Some(false) && here != Some(false),
        }
    }
}

/// Put `source` in a page's data, or take the old one out. An address that may
/// hold a key is not written.
pub(super) fn store_source(page: &mut DiagramPage, source: Option<&DataSource>, titles: &[String]) {
    match source {
        Some(DataSource::Remote(table)) if page.is_linked_to(table) => {}
        Some(DataSource::Remote(table)) => page.live = LiveSource::new(table),
        _ => page.live = LiveSource::default(),
    }
    let mut data = page.data.as_deref().cloned().unwrap_or_default();
    data.entries.retain(|(name, _)| name != LINK_KEY);
    if let Some(text) = source.and_then(|source| source.save(titles)) {
        // Keep the rules last, where a refresh always writes them.
        let at = data
            .entries
            .iter()
            .position(|(name, _)| name == GRAPHICS_KEY)
            .unwrap_or(data.entries.len());
        data.entries.insert(at, (LINK_KEY.to_owned(), text));
    }
    page.data = (!data.is_empty()).then(|| std::sync::Arc::new(data));
}

impl DiagramSession {
    /// Where the rows on `page` come from, if the file says.
    pub fn data_source(&self, page: usize) -> Option<DataSource> {
        let data = self.pages.get(page)?.data.as_deref()?;
        DataSource::load(data.value(LINK_KEY)?)
    }

    /// Whether `page` has a live link, also one whose address is not in the file.
    pub fn has_live_link(&self, page: usize) -> bool {
        let page = self.pages.get(page);
        page.is_some_and(|page| page.live_link().is_some())
    }

    /// Whether `page` has a live link to this table. An address that is not in
    /// the file is only known in the session that made the link.
    pub fn is_linked_to(&self, page: usize, table: &RemoteTable) -> bool {
        let page = self.pages.get(page);
        page.is_some_and(|page| page.is_linked_to(table))
    }

    /// A number for the link that was made on `page` in this session. It stays
    /// for each refresh, and undo brings back the one of the link before. A link
    /// that came with the file has none.
    pub fn live_source_id(&self, page: usize) -> Option<u64> {
        self.pages.get(page)?.live.id()
    }

    /// Whether `table` lacks a column that the page needs: one that the link
    /// asks for, or one of a rule. A rule may also be about a property that the
    /// shapes have by themselves, so what counts is whether the last good read
    /// had the column. After the file was opened again only the link knows that.
    fn lost_column(
        &self,
        page: usize,
        source: &DataSource,
        table: &SheetTable,
        before: Option<&SheetTable>,
        config: &SheetLinkConfig,
    ) -> bool {
        if let DataSource::Remote(link) = source
            && link.columns.iter().any(|name| !has_column(table, name))
        {
            return true;
        }
        let link = match before {
            Some(_) => None,
            None => self.pages.get(page).and_then(DiagramPage::live_link),
        };
        let titles = link
            .as_ref()
            .and_then(|link| link.get(TITLES)?.as_array())
            .filter(|titles| !titles.is_empty());
        let had = |name: &str| match (before, &link, titles) {
            (Some(before), ..) => has_column(before, name),
            (None, None, _) => false,
            (None, Some(_), None) => true,
            (None, Some(_), Some(titles)) => titles
                .iter()
                .filter_map(Value::as_str)
                .any(|title| same_name(title, name)),
        };
        config
            .rules
            .iter()
            .map(|rule| rule.column.trim())
            .filter(|name| !name.is_empty() && !is_label(name))
            .any(|name| had(name) && !has_column(table, name))
    }

    /// Set or remove the link of `page` as one undo step. Values that are
    /// already on the shapes stay.
    pub fn set_data_source(&mut self, page: usize, source: Option<&DataSource>) -> Result<bool> {
        ensure!(!self.locked(), "locked diagram");
        ensure!(page < self.pages.len(), "page");
        ensure!(
            source.is_none_or(|source| source.save(&[]).is_some()),
            "link too long"
        );
        let mut trial = self.without_history();
        store_source(&mut trial.pages[page], source, &[]);
        let same_link = trial.live_source_id(page) == self.live_source_id(page);
        if same_link && trial.pages[page].data == self.pages[page].data {
            return Ok(false);
        }
        crate::write::write_drawio(&trial)?;
        self.checkpoint();
        self.pages[page] = trial.pages.remove(page);
        Ok(true)
    }

    /// Put a table that was just read on the shapes of `page`, with its rules
    /// and its link, as one undo step. `before` is the last good read. When this
    /// fails the page is exactly as it was.
    pub fn link_table(
        &mut self,
        page: usize,
        source: &DataSource,
        table: &SheetTable,
        before: Option<&SheetTable>,
        config: &SheetLinkConfig,
        rtl: bool,
    ) -> Answer<LinkReport> {
        if self.locked() {
            return Err(LinkFault::Locked);
        }
        // Without this the page would lose the link that it has.
        if source.save(&[]).is_none() {
            return Err(LinkFault::TooLarge);
        }
        if key_column(table, config).is_none() {
            return Err(LinkFault::KeyColumn);
        }
        if self.lost_column(page, source, table, before, config) {
            return Err(LinkFault::Schema);
        }
        let diff = compare(before, table, config);
        let (outcome, changed) = self
            .link_rows(page, table, Some(source), config, rtl)
            .map_err(|_| LinkFault::Diagram)?;
        Ok(LinkReport {
            diff,
            outcome,
            changed,
        })
    }
}
