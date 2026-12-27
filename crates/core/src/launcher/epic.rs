//! Epic report input (docs/epic-parser.md). Parsing never opens a location.
use serde::de::{Deserializer, Error, MapAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;
use std::path::PathBuf;

pub mod inventory;
pub mod links;

const MAX_FILE: usize = 16 * 1024;
const MAX_ENTRIES: usize = 512;
const MAX_TOTAL: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub struct Budget {
    entries: usize,
    bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Corrupt,
    Unsupported,
    Limit,
}

use Reason::{Corrupt, Limit, Unsupported};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rejection {
    pub source: usize,
    pub reason: Reason,
}

/// Private identity and location stay in this module for comparison. Never serialize a record.
#[derive(PartialEq, Eq)]
pub struct Record {
    pub source: usize,
    pub title: String,
    pub version: String,
    pub incomplete: bool,
    identity: (String, String, String),
    location: PathBuf,
}

impl Budget {
    /// Use one budget for the entire request, including repeated or malformed records.
    pub fn parse(&mut self, source: usize, bytes: &[u8]) -> Result<Record, Rejection> {
        if self.entries >= MAX_ENTRIES || self.bytes >= MAX_TOTAL {
            return Err(Rejection {
                source,
                reason: Limit,
            });
        }
        self.entries += 1;
        self.bytes = self.bytes.saturating_add(bytes.len());
        if bytes.len() > MAX_FILE || self.bytes > MAX_TOTAL {
            return Err(Rejection {
                source,
                reason: Limit,
            });
        }
        parse(source, bytes).map_err(|reason| Rejection { source, reason })
    }
}

// Stop before serde allocates a nested tree. Brackets in strings are data.
fn check_depth(text: &str) -> Result<(), Reason> {
    let mut depth = 0u8;
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        match b {
            b'"' => {
                while let Some(c) = bytes.next() {
                    match c {
                        b'"' => break,
                        b'\\' => {
                            bytes.next();
                        }
                        _ => {}
                    }
                }
            }
            b'[' | b'{' => {
                depth += 1;
                if depth > 2 {
                    return Err(Limit);
                }
            }
            b']' | b'}' => depth = depth.checked_sub(1).ok_or(Corrupt)?,
            _ => {}
        }
    }
    Ok(())
}

// The default JSON object decoder silently replaces the first value of a repeated key.
struct UniqueFields;

impl<'de> Visitor<'de> for UniqueFields {
    type Value = Map<String, Value>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("one manifest object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut fields = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if fields.contains_key(&key) {
                return Err(A::Error::custom("duplicate key"));
            }
            fields.insert(key, map.next_value()?);
        }
        Ok(fields)
    }
}

fn bounded(value: &str, max: usize) -> Result<(), Reason> {
    if value.len() > max {
        Err(Limit)
    } else if value.contains('\0') {
        Err(Corrupt)
    } else {
        Ok(())
    }
}

fn validate(key: &str, value: &Value) -> Result<(), Reason> {
    bounded(key, 1024)?;
    let valid = match key {
        "FormatVersion" | "InstallSize" => value.is_u64(),
        "bIsApplication"
        | "bIsExecutable"
        | "bIsIncompleteInstall"
        | "bNeedsValidation"
        | "bIsManaged"
        | "bRequiresAuth"
        | "bCanRunOffline"
        | "bAllowMultipleInstances" => value.is_boolean(),
        "AppCategories" | "BaseURLs" | "ChunkDbs" | "CompatibleApps" | "InstallTags"
        | "InstallComponents" | "PrereqIds" | "ProcessNames" => {
            let items = value.as_array().ok_or(Corrupt)?;
            if items.len() > 32 {
                return Err(Limit);
            }
            for item in items {
                bounded(item.as_str().ok_or(Corrupt)?, 1024)?;
            }
            true
        }
        "AppName" | "MainGameAppName" | "CatalogNamespace" | "CatalogItemId" => {
            let id = value.as_str().ok_or(Corrupt)?;
            bounded(id, 64)?;
            !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric())
        }
        "DisplayName" | "AppVersionString" => {
            let text = value.as_str().ok_or(Corrupt)?;
            bounded(text, 128)?;
            display(key, text)
        }
        "InstallLocation"
        | "LaunchCommand"
        | "LaunchExecutable"
        | "ManifestLocation"
        | "BuildLabel"
        | "FullAppName"
        | "InstallationGuid"
        | "InstallSessionId"
        | "HostInstallationGuid"
        | "StagingLocation"
        | "TechnicalType"
        | "VaultThumbnailUrl"
        | "VaultTitleText"
        | "MainWindowProcessName"
        | "MandatoryAppFolderName"
        | "OwnershipToken" => {
            bounded(value.as_str().ok_or(Corrupt)?, 1024)?;
            true
        }
        _ => return Err(Unsupported),
    };
    if valid { Ok(()) } else { Err(Corrupt) }
}

// shortcut: only the two observed game formats and plain display text, widen with reviewed samples.
fn display(key: &str, text: &str) -> bool {
    if key == "AppVersionString" {
        if let Some(build) = text.strip_prefix("++") {
            return build.bytes().any(|b| b.is_ascii_digit())
                && build
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+-".contains(&b));
        }
        return text
            .strip_prefix('v')
            .unwrap_or(text)
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    }
    !text.is_empty()
        && text.trim() == text
        && text.chars().all(|c| c.is_alphanumeric() || c == ' ')
        && !matches!(
            text.split(' ')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "cmd" | "powershell" | "pwsh" | "rundll32" | "mshta" | "bearer" | "token" | "password"
        )
}

fn plausible_location(text: &str) -> bool {
    matches!(text.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
        && text[3..].split(['\\', '/']).all(|part| {
            let stem = part.split('.').next().unwrap_or("");
            super::valid_install_dir(part)
                && !stem.ends_with([' ', '$', '¹', '²', '³'])
                && part.encode_utf16().count() <= 255
        })
}

fn parse(source: usize, bytes: &[u8]) -> Result<Record, Reason> {
    if bytes.starts_with(&[0xff, 0xfe])
        || bytes.starts_with(&[0xfe, 0xff])
        || bytes.starts_with(&[0, 0, 0xfe, 0xff])
    {
        return Err(Unsupported);
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| Corrupt)?;
    check_depth(text)?;
    let mut decoder = serde_json::Deserializer::from_str(text);
    let fields = decoder.deserialize_map(UniqueFields).map_err(|_| Corrupt)?;
    decoder.end().map_err(|_| Corrupt)?;
    for (key, value) in &fields {
        validate(key, value)?;
    }

    let field = |key: &str| fields.get(key).ok_or(Corrupt);
    let string = |key| field(key)?.as_str().ok_or(Corrupt);
    let flag = |key| field(key)?.as_bool().ok_or(Corrupt);
    let categories = field("AppCategories")?.as_array().ok_or(Corrupt)?;
    let app = string("AppName")?;
    if field("FormatVersion")?.as_u64() != Some(0)
        || !flag("bIsApplication")?
        || !flag("bIsExecutable")?
        || (categories != &["games", "applications"]
            && categories != &["public", "games", "applications"])
        || app != string("MainGameAppName")?
    {
        return Err(Unsupported);
    }
    let item = string("CatalogItemId")?;
    let location = string("InstallLocation")?;
    if item.len() != 32
        || !item.bytes().all(|b| b.is_ascii_hexdigit())
        || !plausible_location(location)
    {
        return Err(Corrupt);
    }
    let incomplete = flag("bIsIncompleteInstall")?;
    let needs_validation = flag("bNeedsValidation")?;
    Ok(Record {
        source,
        title: string("DisplayName")?.to_owned(),
        version: string("AppVersionString")?.to_owned(),
        incomplete: incomplete || needs_validation,
        identity: (
            string("CatalogNamespace")?.to_owned(),
            item.to_owned(),
            app.to_owned(),
        ),
        location: PathBuf::from(location),
    })
}
