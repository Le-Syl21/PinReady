//! Whether a newer version of *your* table has been published.
//!
//! A game on VPS lists many table files: other formats (Future Pinball,
//! Pinball FX…), other authors, mods, VR builds. Comparing the local file
//! against the newest of them all lit the "↑" badge on most tables for
//! nothing. Instead the local `.vpx` is tied to one precise VPX table file,
//! by the author written in the table itself, and the badge only lights when
//! that file has a higher version. A table that cannot be tied to one file
//! (no author, no match, several equally good matches) gets no badge: the
//! badge must always mean "a new version of the table you have".

use super::models::TableFile;
use std::path::Path;

/// What the local `.vpx` says about itself, for the update check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalTable {
    /// `AuthorName` of the table information, as written.
    pub author: String,
    /// `TableVersion` of the table information, as written.
    pub version: String,
    /// `TableName` of the table information, as written.
    pub name: String,
    /// Modification time of the `.vpx` (ms since the epoch), 0 when unknown.
    pub mtime_ms: i64,
}

impl LocalTable {
    /// Read the author, version and name (a few small streams, not the whole
    /// file) and the modification time of the `.vpx` at `path`.
    pub fn read(path: &Path) -> Self {
        let mut local = LocalTable {
            mtime_ms: std::fs::metadata(path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0),
            ..LocalTable::default()
        };
        if let Ok(info) = vpin::vpx::open(path).and_then(|mut v| v.read_tableinfo()) {
            let clean = |s: Option<String>| {
                s.map(|v| v.trim_matches('\0').trim().to_string())
                    .unwrap_or_default()
            };
            local.author = clean(info.author_name);
            local.version = clean(info.table_version);
            local.name = clean(info.table_name);
        }
        local
    }
}

/// The result of the check for one table.
#[derive(Debug, Clone, Copy)]
pub struct UpdateCheck<'a> {
    /// The VPS table file the local table was identified as, if any.
    pub file: Option<&'a TableFile>,
    /// Whether that file is newer than the local one.
    pub available: bool,
}

/// Lowercase ASCII letters and digits only.
fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The author names of an `AuthorName` field: split on `,` `/` `&` `+`
/// and ` and `, normalized, names shorter than three characters dropped.
fn author_names(field: &str) -> Vec<String> {
    let lower = field.to_lowercase().replace(" and ", ",");
    lower
        .split([',', '/', '&', '+'])
        .map(norm)
        .filter(|n| n.len() >= 3)
        .collect()
}

/// Whether the local author name `local` (normalized) is the VPS author
/// `vps`: the same name, one inside the other (both of four characters or
/// more), or a short local name the VPS name starts with ("cez" for
/// "Cez60": authors often sign the table shorter than their VPS name).
fn same_author(local: &str, vps: &str) -> bool {
    let vps = norm(vps);
    if vps.len() < 3 {
        return false;
    }
    local == vps
        || vps.starts_with(local)
        || (local.len() >= 4 && vps.len() >= 4 && (local.contains(&vps) || vps.contains(local)))
}

/// Whether the table file's download links or comment name the local table
/// (`name` normalized): "ALBATOR78" in `.../9711-albator-78`.
fn names_the_table(tf: &TableFile, name: &str) -> bool {
    tf.urls.iter().any(|u| norm(&u.url).contains(name))
        || tf
            .comment
            .as_deref()
            .is_some_and(|c| norm(c).contains(name))
}

/// A version as three numbers, from what authors write: `1.2`, `v2.0.1`,
/// `1.2 for VPX`, `VR 1.0`… `None` when it says nothing about the table's
/// own version: no number, only the Visual Pinball build (`VPX 10.1`), or a
/// date.
pub fn parse_version(text: &str) -> Option<[u32; 3]> {
    use regex::Regex;
    use std::sync::OnceLock;
    static NOISE: OnceLock<Regex> = OnceLock::new();
    static NUMBERS: OnceLock<Regex> = OnceLock::new();
    let noise = NOISE.get_or_init(|| {
        // the Visual Pinball build ("VPX 10.7", "for VPX10", "VP 10.8.1"),
        // and the words that are not numbers anyway
        Regex::new(r"(?i)(for\s+)?\bvpx?\s*-?\s*10(\.\d+)*|\bvpx\b|\bvr\b").unwrap()
    });
    let numbers = NUMBERS.get_or_init(|| Regex::new(r"\d+").unwrap());
    let rest = noise.replace_all(text, " ");
    let parts: Vec<u32> = numbers
        .find_iter(&rest)
        .take(3)
        .map(|m| m.as_str().parse().unwrap_or(u32::MAX))
        .collect();
    let first = *parts.first()?;
    // a year ("2023-05-01") or an absurd number is not a version
    if first >= 1000 {
        return None;
    }
    let mut v = [0; 3];
    v[..parts.len()].copy_from_slice(&parts);
    Some(v)
}

fn has_feature(tf: &TableFile, feature: &str) -> bool {
    tf.features.iter().any(|f| f.eq_ignore_ascii_case(feature))
}

/// The VPX table file of `files` that the local table is, or `None` when
/// it cannot be told for sure.
///
/// The local authors are looked for first among the first author of each
/// VPX file (the one who made it), then among all of their authors. When
/// several files match, mods and VR builds are set aside (if that leaves
/// any), then the one with the same major version is kept if there is
/// exactly one, then the one whose link or comment carries the table's name.
pub fn identify<'a>(files: &'a [TableFile], local: &LocalTable) -> Option<&'a TableFile> {
    let names = author_names(&local.author);
    if names.is_empty() {
        return None;
    }
    let vpx: Vec<&TableFile> = files
        .iter()
        .filter(|tf| {
            tf.table_format
                .as_deref()
                .is_some_and(|f| f.eq_ignore_ascii_case("VPX"))
        })
        .collect();
    let first: Vec<&TableFile> = vpx
        .iter()
        .copied()
        .filter(|tf| {
            tf.authors
                .first()
                .is_some_and(|a| names.iter().any(|n| same_author(n, a)))
        })
        .collect();
    let candidates = if first.is_empty() {
        vpx.iter()
            .copied()
            .filter(|tf| {
                tf.authors
                    .iter()
                    .any(|a| names.iter().any(|n| same_author(n, a)))
            })
            .collect()
    } else {
        first
    };
    let mut candidates = candidates;
    if candidates.len() > 1 {
        let plain: Vec<&TableFile> = candidates
            .iter()
            .copied()
            .filter(|tf| !has_feature(tf, "MOD") && !has_feature(tf, "VR"))
            .collect();
        if !plain.is_empty() {
            candidates = plain;
        }
    }
    if candidates.len() > 1
        && let Some(local_major) = parse_version(&local.version).map(|v| v[0])
    {
        let same_major: Vec<&TableFile> = candidates
            .iter()
            .copied()
            .filter(|tf| {
                tf.version
                    .as_deref()
                    .and_then(parse_version)
                    .is_some_and(|v| v[0] == local_major)
            })
            .collect();
        if same_major.len() == 1 {
            candidates = same_major;
        }
    }
    // still several (an author's editions of the same game): the one whose
    // link or comment carries the table's own name
    let name = norm(&local.name);
    if candidates.len() > 1 && name.len() >= 4 {
        let named: Vec<&TableFile> = candidates
            .iter()
            .copied()
            .filter(|tf| names_the_table(tf, &name))
            .collect();
        if named.len() == 1 {
            candidates = named;
        }
    }
    match candidates.as_slice() {
        [one] => Some(one),
        _ => None,
    }
}

/// Identify the local table among the game's table `files`, and tell
/// whether that file is newer: by version when both can be read, by date
/// (that file's publication against the `.vpx`'s modification time)
/// otherwise. Not identified: no update.
pub fn check<'a>(files: &'a [TableFile], local: &LocalTable) -> UpdateCheck<'a> {
    let Some(file) = identify(files, local) else {
        return UpdateCheck {
            file: None,
            available: false,
        };
    };
    let theirs = file.version.as_deref().and_then(parse_version);
    let available = match (theirs, parse_version(&local.version)) {
        (Some(theirs), Some(ours)) => theirs > ours,
        _ => crate::scan_worker::update_is_available(file.updated_at.unwrap_or(0), local.mtime_ms),
    };
    UpdateCheck {
        file: Some(file),
        available,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf(id: &str, format: &str, version: &str, authors: &[&str], features: &[&str]) -> TableFile {
        TableFile {
            id: id.into(),
            table_format: Some(format.into()),
            version: Some(version.into()),
            authors: authors.iter().map(|s| s.to_string()).collect(),
            urls: vec![],
            features: features.iter().map(|s| s.to_string()).collect(),
            updated_at: Some(1_900_000_000_000),
            comment: None,
        }
    }

    fn local(author: &str, version: &str) -> LocalTable {
        LocalTable {
            author: author.into(),
            version: version.into(),
            name: String::new(),
            mtime_ms: 1_600_000_000_000,
        }
    }

    #[test]
    fn versions_are_read_the_way_authors_write_them() {
        assert_eq!(parse_version("1.2"), Some([1, 2, 0]));
        assert_eq!(parse_version("v2.0.1"), Some([2, 0, 1]));
        assert_eq!(parse_version("1.2 for VPX"), Some([1, 2, 0]));
        assert_eq!(parse_version("1.0 VPX 10.8"), Some([1, 0, 0]));
        assert_eq!(parse_version("VR 1.3"), Some([1, 3, 0]));
        assert_eq!(parse_version("1.2.3.4"), Some([1, 2, 3]));
        // the Visual Pinball build, a date, nothing: not a table version
        assert_eq!(parse_version("VPX 10.1"), None);
        assert_eq!(parse_version("for VPX10"), None);
        assert_eq!(parse_version("2023-05-01"), None);
        assert_eq!(parse_version("final"), None);
        assert_eq!(parse_version(""), None);
    }

    #[test]
    fn authors_match_by_name_or_containment() {
        assert_eq!(
            author_names("jpsalas, Halen & pedator / Some One and Bob+X"),
            ["jpsalas", "halen", "pedator", "someone", "bob"]
        );
        assert!(same_author("jpsalas", "JPSalas"));
        assert!(same_author("mussinger", "Franck Hollinger [Mussinger]"));
        assert!(same_author("cez", "Cez60"));
        assert!(!same_author("abc", "xabcd"));
        assert!(!same_author("bob", "x"));
    }

    /// The case that started it: the JPSalas table of Tales of the Arabian
    /// Nights, among the Williams original's ports and mods.
    fn totan() -> Vec<TableFile> {
        vec![
            tf("fx", "FX", "1.0", &["Zen Studios"], &[]),
            tf("jp", "VPX", "7.0", &["JPSalas", "Apophis"], &["LUT"]),
            tf("mod", "VPX", "7.1", &["Somebody", "JPSalas"], &["MOD"]),
            tf("vr", "VPX", "2.0", &["Rawd", "JPSalas"], &["VR"]),
        ]
    }

    #[test]
    fn a_new_version_of_your_own_table_lights_the_badge() {
        let files = totan();
        let c = check(&files, &local("jpsalas", "6.0.0"));
        assert_eq!(c.file.map(|f| f.id.as_str()), Some("jp"));
        assert!(c.available);
        // the same version: nothing new
        let c = check(&files, &local("JPSalas", "7.0"));
        assert_eq!(c.file.map(|f| f.id.as_str()), Some("jp"));
        assert!(!c.available);
    }

    #[test]
    fn the_same_version_published_later_lights_nothing() {
        let files = vec![
            tf("a", "VPX", "2.0.1", &["Freneticamnesic"], &[]),
            tf("b", "VPX", "1.0", &["Someone Else"], &[]),
        ];
        let c = check(&files, &local("Freneticamnesic", "2.0.1"));
        assert_eq!(c.file.map(|f| f.id.as_str()), Some("a"));
        assert!(!c.available);
    }

    #[test]
    fn other_formats_never_light_the_badge() {
        let files = vec![
            tf("fx", "FX", "9.0", &["Zen Studios"], &[]),
            tf("fp", "FP", "9.0", &["jpsalas"], &[]),
        ];
        let c = check(&files, &local("jpsalas", "1.0"));
        assert!(c.file.is_none());
        assert!(!c.available);
    }

    #[test]
    fn an_unknown_or_ambiguous_table_gets_no_badge() {
        let files = vec![
            tf("a", "VPX", "3.0", &["Alice"], &[]),
            tf("b", "VPX", "4.0", &["Alice"], &[]),
        ];
        // no author
        assert!(check(&files, &local("", "1.0")).file.is_none());
        // nobody known
        assert!(check(&files, &local("Mallory", "1.0")).file.is_none());
        // two files of the same author, no version to tell them apart
        let c = check(&files, &local("Alice", "1.0"));
        assert!(c.file.is_none());
        assert!(!c.available);
        // ... but the major version tells them apart
        let c = check(&files, &local("Alice", "3.0"));
        assert_eq!(c.file.map(|f| f.id.as_str()), Some("a"));
        assert!(!c.available);
    }

    /// Albator (Original 2022): the table signed "CEZ", named "ALBATOR78",
    /// among three VPX editions; the right one is told by its link.
    #[test]
    fn a_short_signature_and_the_table_name_find_the_edition() {
        let with_url = |mut tf: TableFile, url: &str| {
            tf.urls = vec![crate::vpsdb::models::ResourceUrl {
                url: url.into(),
                broken: None,
            }];
            tf
        };
        let files = vec![
            with_url(
                tf("vr", "VPX", "1.0.0", &["Franck", "JPSalas"], &[]),
                "https://vpuniverse.com/files/file/30067-albator-mega-vr-room-edition/",
            ),
            with_url(
                tf(
                    "78",
                    "VPX",
                    "1.0.1",
                    &["Cez60", "Sylvidres", "JPSalas"],
                    &[],
                ),
                "https://vpuniverse.com/files/file/9711-albator-78/",
            ),
            with_url(
                tf("movie", "VPX", "1.0.0", &["Cez60", "JPSalas"], &[]),
                "https://vpuniverse.com/files/file/9712-albator-the-movie/",
            ),
        ];
        let mut mine = local("CEZ", "1.0.0");
        mine.name = "ALBATOR78".into();
        let c = check(&files, &mine);
        assert_eq!(c.file.map(|f| f.id.as_str()), Some("78"));
        assert!(c.available);
        // without the name, the two editions of Cez60 cannot be told apart
        assert!(check(&files, &local("CEZ", "1.0.0")).file.is_none());
    }

    #[test]
    fn the_first_author_wins_over_a_co_author() {
        let files = vec![
            tf("co", "VPX", "5.0", &["Other", "Alice"], &[]),
            tf("own", "VPX", "2.0", &["Alice", "Helper"], &[]),
        ];
        let c = check(&files, &local("Alice", "1.0"));
        assert_eq!(c.file.map(|f| f.id.as_str()), Some("own"));
        assert!(c.available);
    }

    #[test]
    fn without_a_readable_version_the_dates_decide() {
        let files = vec![tf("a", "VPX", "VPX 10.8", &["Kees"], &[])];
        // published long after the local file was saved
        let c = check(&files, &local("-=Kees=-", "VPX 10.1"));
        assert_eq!(c.file.map(|f| f.id.as_str()), Some("a"));
        assert!(c.available);
        let mut fresh = local("Kees", "");
        fresh.mtime_ms = 1_900_000_000_000;
        assert!(!check(&files, &fresh).available);
    }

    /// The rule run over a whole collection: `PINREADY_VPSDB_JSON` (the VPS
    /// database) and `PINREADY_AUTHORS_JSON` (folder name → mtime, author,
    /// version of each local table). Prints how many tables are identified
    /// and how many get the badge.
    #[test]
    #[ignore]
    fn measure_on_a_collection() {
        use std::collections::HashMap;
        let (Ok(db), Ok(loc)) = (
            std::env::var("PINREADY_VPSDB_JSON"),
            std::env::var("PINREADY_AUTHORS_JSON"),
        ) else {
            return;
        };
        let games: Vec<crate::vpsdb::models::Game> =
            serde_json::from_slice(&std::fs::read(db).unwrap()).unwrap();
        let loc: HashMap<String, serde_json::Value> =
            serde_json::from_slice(&std::fs::read(loc).unwrap()).unwrap();
        let mut index: HashMap<(String, String), Vec<&crate::vpsdb::models::Game>> = HashMap::new();
        for g in &games {
            let year = g.year.map(|y| y.to_string()).unwrap_or_default();
            index.entry((norm(&g.name), year)).or_default().push(g);
        }
        let folder = regex::Regex::new(r"^(.*?) \((.*) (\d{4})\)( \(\d+\))?$").unwrap();
        let (mut tables, mut identified, mut arrows) = (0, 0, 0);
        for (dir, r) in &loc {
            let Some(c) = folder.captures(dir) else {
                continue;
            };
            let Some(found) = index.get(&(norm(&c[1]), c[3].to_string())) else {
                continue;
            };
            tables += 1;
            let files: Vec<TableFile> = found
                .iter()
                .flat_map(|g| g.table_files.iter().cloned())
                .collect();
            let local = LocalTable {
                author: r["AuthorName"].as_str().unwrap_or("").into(),
                version: r["TableVersion"].as_str().unwrap_or("").into(),
                name: r["TableName"].as_str().unwrap_or("").into(),
                mtime_ms: (r["mtime"].as_f64().unwrap_or(0.0) * 1000.0) as i64,
            };
            let result = check(&files, &local);
            identified += result.file.is_some() as usize;
            arrows += result.available as usize;
        }
        println!("tables {tables}, identified {identified}, arrows {arrows}");
    }
}
