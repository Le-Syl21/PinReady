//! Problems the player reports about a table: what is wrong, in one choice,
//! with what is needed to look into it later.
//!
//! The report itself is one row in the database (`table_problem`), written at
//! once. The slower facts (the table's own version, the Visual Pinball build,
//! the transcript of the last launch) are gathered on a worker thread. The
//! whole list is also kept as `problems/problems.csv` next to the database,
//! with one log per report beside it, so it can be opened in a spreadsheet or
//! sent as a folder.

use std::path::{Path, PathBuf};

use crate::db::Database;

/// What is wrong with a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Problem {
    WontStart,
    BlackScreen,
    BackCut,
    NoSound,
    Controls,
    Score,
    Freezes,
    Other,
}

impl Problem {
    pub const ALL: [Problem; 8] = [
        Self::WontStart,
        Self::BlackScreen,
        Self::BackCut,
        Self::NoSound,
        Self::Controls,
        Self::Score,
        Self::Freezes,
        Self::Other,
    ];

    /// Stable name, stored in the database and written to the list.
    pub fn key(self) -> &'static str {
        match self {
            Self::WontStart => "wont_start",
            Self::BlackScreen => "black_screen",
            Self::BackCut => "back_cut",
            Self::NoSound => "no_sound",
            Self::Controls => "controls",
            Self::Score => "score",
            Self::Freezes => "freezes",
            Self::Other => "other",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }

    /// Key of the sentence shown to the player.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::WontStart => "problem_wont_start",
            Self::BlackScreen => "problem_black_screen",
            Self::BackCut => "problem_back_cut",
            Self::NoSound => "problem_no_sound",
            Self::Controls => "problem_controls",
            Self::Score => "problem_score",
            Self::Freezes => "problem_freezes",
            Self::Other => "problem_other",
        }
    }
}

/// One row of `table_problem`, with what the other tables know about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProblemRow {
    pub rel_path: String,
    pub kind: String,
    pub reported_at: i64,
    pub table_version: String,
    pub vpx_version: String,
    pub log_file: String,
    pub vps_id: String,
    pub update_available: bool,
}

/// Where the list and the logs are kept: `problems` next to the database.
pub fn dir() -> Option<PathBuf> {
    Some(crate::db::default_db_path().parent()?.join("problems"))
}

/// The table's file name as it appears in the name of a transcript.
pub fn file_stem_for_log(table: &Path) -> String {
    table
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "table".into())
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .take(60)
        .collect()
}

/// The transcript of the last launch of the table called `stem`, among
/// `names` (`vpx-<time>-<stem>.log`, see `RunLog`).
fn last_transcript<'a>(names: impl Iterator<Item = &'a str>, stem: &str) -> Option<&'a str> {
    names
        .filter_map(|name| {
            let (stamp, rest) = name.strip_prefix("vpx-")?.split_once('-')?;
            let stamp: u128 = stamp.parse().ok()?;
            (rest.strip_suffix(".log")? == stem).then_some((stamp, name))
        })
        .max_by_key(|(stamp, _)| *stamp)
        .map(|(_, name)| name)
}

/// A value for one cell of the list: quoted when it has to be.
fn csv_cell(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// Unix seconds as `2026-12-23 15:30`, in local time when it is known.
fn date(unix: i64) -> String {
    let Ok(utc) = time::OffsetDateTime::from_unix_timestamp(unix) else {
        return String::new();
    };
    let format = time::macros::format_description!("[year]-[month]-[day] [hour]:[minute]");
    match time::UtcOffset::local_offset_at(utc) {
        Ok(offset) => utc.to_offset(offset).format(&format).unwrap_or_default(),
        Err(_) => utc
            .format(&format)
            .map(|d| format!("{d} UTC"))
            .unwrap_or_default(),
    }
}

/// The list as a spreadsheet file, newest report first.
pub fn to_csv(rows: &[ProblemRow]) -> String {
    let mut out = String::from(
        "reported,problem,table,table version,newer version on VPS,VPS page,Visual Pinball,log\n",
    );
    for r in rows {
        let vps_page = if r.vps_id.is_empty() {
            String::new()
        } else {
            format!(
                "https://virtualpinballspreadsheet.github.io/games?game={}",
                r.vps_id
            )
        };
        let cells = [
            date(r.reported_at),
            r.kind.clone(),
            r.rel_path.clone(),
            r.table_version.clone(),
            if r.update_available { "yes" } else { "" }.to_string(),
            vps_page,
            r.vpx_version.clone(),
            r.log_file.clone(),
        ];
        let line: Vec<String> = cells.iter().map(|c| csv_cell(c)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}

/// Write the list again and drop the logs no report uses any more.
fn write_list(db: &Database, dir: &Path) -> std::io::Result<()> {
    let rows = db.get_problem_rows();
    std::fs::create_dir_all(dir)?;
    // Written aside then renamed: the list is never seen half written.
    let tmp = dir.join("problems.csv.tmp");
    std::fs::write(&tmp, to_csv(&rows))?;
    std::fs::rename(&tmp, dir.join("problems.csv"))?;
    for entry in std::fs::read_dir(dir)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".log") && !rows.iter().any(|r| r.log_file == name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// One job at a time: two quick reports must not write the list together.
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Bring the files up to date with the database, on a worker thread.
///
/// `added` is a report just made, `(path of the table, its path in the
/// database, the problem, when)`: its facts are gathered first.
pub fn update_files(
    added: Option<(PathBuf, String, Problem, i64)>,
    vpx_version: String,
    runs_dir: Option<PathBuf>,
) {
    std::thread::spawn(move || {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let Some(dir) = dir() else {
            return;
        };
        let db = match Database::open(None) {
            Ok(db) => db,
            Err(e) => {
                log::error!("problem report: {e}");
                return;
            }
        };
        if let Some((table, rel, problem, at)) = added {
            let version = vpin::vpx::open(&table)
                .and_then(|mut v| v.read_tableinfo())
                .ok()
                .and_then(|t| t.table_version)
                .map(|v| v.trim_matches('\0').trim().to_string())
                .unwrap_or_default();
            let log = keep_log(&table, problem, at, runs_dir.as_deref(), &dir);
            if let Err(e) = db.set_problem_facts(&rel, problem.key(), &version, &vpx_version, &log)
            {
                log::error!("problem report of {rel}: {e}");
            }
        }
        if let Err(e) = write_list(&db, &dir) {
            log::error!("could not write {}: {e}", dir.display());
        }
    });
}

/// Copy the transcript of the table's last launch into `dir`, because only
/// the ten latest are kept. Returns the name of the copy, empty without one.
fn keep_log(
    table: &Path,
    problem: Problem,
    at: i64,
    runs_dir: Option<&Path>,
    dir: &Path,
) -> String {
    let stem = file_stem_for_log(table);
    let Some(runs) = runs_dir else {
        return String::new();
    };
    let names: Vec<String> = std::fs::read_dir(runs)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    let Some(last) = last_transcript(names.iter().map(String::as_str), &stem) else {
        return String::new();
    };
    let name = format!("{at}-{stem}-{}.log", problem.key());
    let copied =
        std::fs::create_dir_all(dir).and_then(|()| std::fs::copy(runs.join(last), dir.join(&name)));
    match copied {
        Ok(_) => name,
        Err(e) => {
            log::warn!("could not keep the log of the report: {e}");
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_read_back() {
        for p in Problem::ALL {
            assert_eq!(Problem::from_key(p.key()), Some(p));
        }
        assert_eq!(Problem::from_key("nonsense"), None);
    }

    #[test]
    fn the_last_transcript_is_the_newest_of_this_very_table() {
        let names = [
            "vpx-100-Medieval-Madness.log",
            "vpx-300-Medieval-Madness.log",
            "vpx-900-JP-s-Medieval-Madness.log",
            "vpx-950-Medieval-Madness.txt",
            "PinReady.log",
        ];
        assert_eq!(
            last_transcript(names.into_iter(), "Medieval-Madness"),
            Some("vpx-300-Medieval-Madness.log")
        );
        // Not a plain text order: 1000 comes after 300.
        let more = ["vpx-300-A.log", "vpx-1000-A.log"];
        assert_eq!(
            last_transcript(more.into_iter(), "A"),
            Some("vpx-1000-A.log")
        );
        assert_eq!(last_transcript(names.into_iter(), "Madness"), None);
    }

    #[test]
    fn the_list_quotes_what_needs_it() {
        let rows = [ProblemRow {
            rel_path: "Guns N' Roses, \"LE\"/gnr.vpx".into(),
            kind: Problem::BackCut.key().into(),
            reported_at: 0,
            table_version: "1.2".into(),
            vps_id: "abc".into(),
            update_available: true,
            ..ProblemRow::default()
        }];
        let csv = to_csv(&rows);
        let line = csv.lines().nth(1).unwrap();
        assert!(line.contains(",back_cut,\"Guns N' Roses, \"\"LE\"\"/gnr.vpx\",1.2,yes,"));
        assert!(line.contains("games?game=abc"));
        assert_eq!(csv.lines().count(), 2);
    }

    #[test]
    fn a_withdrawn_report_leaves_the_list_and_its_log() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(&tmp.path().join("t.db"))).unwrap();
        let dir = tmp.path().join("problems");
        let runs = tmp.path().join("runs");
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::write(runs.join("vpx-1-a.log"), "hello").unwrap();

        db.add_problem("A/a.vpx", "no_sound", 50).unwrap();
        let log = keep_log(
            Path::new("A/a.vpx"),
            Problem::NoSound,
            50,
            Some(&runs),
            &dir,
        );
        assert_eq!(log, "50-a-no_sound.log");
        db.set_problem_facts("A/a.vpx", "no_sound", "1.0", "10.9", &log)
            .unwrap();
        write_list(&db, &dir).unwrap();
        assert!(dir.join(&log).exists());
        let csv = std::fs::read_to_string(dir.join("problems.csv")).unwrap();
        assert!(csv.contains("no_sound,A/a.vpx,1.0,,,10.9,50-a-no_sound.log"));

        db.remove_problem("A/a.vpx", "no_sound").unwrap();
        write_list(&db, &dir).unwrap();
        assert!(!dir.join(&log).exists());
        let csv = std::fs::read_to_string(dir.join("problems.csv")).unwrap();
        assert_eq!(csv.lines().count(), 1);
    }
}
