//! One-click install of the headtracking plugin + demo.
//!
//! Wired to the outputs (cab peripherals) page: for cabs with a Kinect or
//! a camera on the backglass/topper. Downloads the latest release of
//! Le-Syl21/headtracking (`releases/latest` — the `-preview` channel
//! publishes as the Latest release by policy), extracts the whole ZIP into
//! `<vpx_install>/headtracking-tools/` (so the demo keeps its `setup/`
//! driver installer next to it and can be relaunched any time), copies the
//! plugin where VPX looks for its user's plugins (`plugin_dir`), enables it in
//! `VPinballX.ini`, then launches the demo so the user can install the
//! camera drivers (Windows WinUSB / Linux udev banner) and see themselves
//! tracked before ever starting VPX.

use anyhow::{Context, Result, bail};
use crossbeam_channel::{Receiver, Sender};
use std::path::{Path, PathBuf};

const HT_REPO: &str = "Le-Syl21/headtracking";

/// Release-asset suffixes for the current platform, the preferred one first.
/// Empty = headtracking publishes no build for it (macOS Intel, Windows ARM):
/// the button greys out with an explanation instead of failing at download
/// time. The ARM builds were named `aarch64` up to headtracking 0.0.56.
fn platform_asset_suffixes() -> &'static [&'static str] {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        &["linux-x86_64.tar.gz"]
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        &["linux-arm64.tar.gz", "linux-aarch64.tar.gz"]
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        &["windows-x86_64.zip"]
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        &["macos-arm64.tar.gz", "macos-aarch64.tar.gz"]
    } else {
        &[]
    }
}

/// Does headtracking publish a build for this platform?
pub fn is_supported() -> bool {
    !platform_asset_suffixes().is_empty()
}

/// The file of a release to download: its name and its address.
fn find_asset<'a>(release: &'a serde_json::Value, suffixes: &[&str]) -> Option<(&'a str, &'a str)> {
    let assets = release["assets"].as_array()?;
    suffixes.iter().find_map(|suffix| {
        assets.iter().find_map(|asset| {
            let name = asset["name"].as_str()?;
            (name.starts_with("headtracking-") && name.ends_with(suffix))
                .then_some((name, asset["browser_download_url"].as_str()?))
        })
    })
}

fn plugin_lib_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "headtracking.dll"
    } else if cfg!(target_os = "macos") {
        "libheadtracking.dylib"
    } else {
        "libheadtracking.so"
    }
}

fn demo_bin_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "headtracking-demo.exe"
    } else {
        "headtracking-demo"
    }
}

/// The demo on macOS, since headtracking 0.0.55. `headtracking-demo` is then a
/// link to the program inside.
const DEMO_APP: &str = "Headtracking Demo.app";

fn tools_dir(vpx_install_dir: &Path) -> PathBuf {
    vpx_install_dir.join("headtracking-tools")
}

/// Where the plugin goes. Since 10.9 VPX also reads the `plugins` folder of
/// its settings, which outlives a reinstallation of VPX and is the only one
/// that can be written on macOS, where its own is in the signed application.
/// 10.8 knows the folder next to its program only.
fn plugin_dir(vpx_install_dir: &Path, pref_dir: &Path) -> PathBuf {
    if pref_dir.ends_with("10.8") {
        beside_vpx(vpx_install_dir)
    } else {
        pref_dir.join("plugins").join("headtracking")
    }
}

/// Where PinReady put the plugin up to 0.34.2. VPX reads this folder first
/// and keeps the first copy it finds, except on macOS where it never looks.
fn beside_vpx(vpx_install_dir: &Path) -> PathBuf {
    vpx_install_dir.join("plugins").join("headtracking")
}

/// Take the plugin out of a folder VPX must no longer load it from. Only its
/// own two files: anything else there is the user's.
fn remove_plugin(dir: &Path) -> Result<()> {
    for name in ["plugin.cfg", plugin_lib_name()] {
        let file = dir.join(name);
        if file.is_file() {
            std::fs::remove_file(&file).with_context(|| format!("remove {}", file.display()))?;
        }
    }
    let _ = std::fs::remove_dir(dir); // refused, rightly, unless empty
    Ok(())
}

/// Version of the plugin VPX loads, read from its `plugin.cfg`.
/// `None` = not installed.
pub fn installed_version(vpx_install_dir: &Path) -> Option<String> {
    loaded_version(vpx_install_dir, &crate::config::vpx_pref_dir())
}

fn loaded_version(vpx_install_dir: &Path, pref_dir: &Path) -> Option<String> {
    let old = (!cfg!(target_os = "macos")).then(|| beside_vpx(vpx_install_dir));
    old.and_then(|dir| version_in(&dir))
        .or_else(|| version_in(&plugin_dir(vpx_install_dir, pref_dir)))
}

fn version_in(plugin_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(plugin_dir.join("plugin.cfg")).ok()?;
    text.lines().find_map(|l| {
        let l = l.trim();
        let rest = l.strip_prefix("version")?.trim_start();
        let v = rest.strip_prefix('=')?.trim().trim_matches('"');
        (!v.is_empty()).then(|| v.to_string())
    })
}

/// The release the button would install, as its bare version (`0.0.30`,
/// tags carry a `v` prefix the plugin.cfg does not).
fn latest_release() -> Result<serde_json::Value> {
    let url = format!("https://api.github.com/repos/{HT_REPO}/releases/latest");
    let response = ureq::get(&url)
        .header("User-Agent", "PinReady")
        .header("Accept", "application/vnd.github.v3+json")
        .call()
        .context("query headtracking release")?;
    let body = response.into_body().read_to_string()?;
    serde_json::from_str(&body).context("parse release JSON")
}

/// Strip the `v` a git tag carries so `v0.0.30` and the plugin.cfg's
/// `0.0.30` compare equal.
pub fn bare_version(tag: &str) -> &str {
    tag.trim().strip_prefix('v').unwrap_or(tag.trim())
}

/// Fire-and-forget lookup of the available version, so the button can
/// name where the update *goes*, not just where it comes from. Sends
/// exactly one message: the version, or `None` when offline.
pub fn spawn_latest_version() -> Receiver<Option<String>> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    std::thread::Builder::new()
        .name("pinready-ht-version".into())
        .spawn(move || {
            let version = latest_release().ok().and_then(|json| {
                json["tag_name"]
                    .as_str()
                    .map(|t| bare_version(t).to_string())
            });
            let _ = tx.send(version);
        })
        .expect("spawn headtracking version thread");
    rx
}

#[derive(Debug, Clone)]
pub enum HtEvent {
    /// Translation key of the current step (checking / downloading /
    /// installing) — the UI renders `t!(key)`.
    Status(&'static str),
    Done {
        tag: String,
    },
    Error(String),
}

/// Fire-and-forget install worker. Progress arrives on the receiver;
/// the final event is always `Done` or `Error`.
pub fn spawn_install(vpx_install_dir: PathBuf) -> Receiver<HtEvent> {
    let (tx, rx) = crossbeam_channel::unbounded();
    std::thread::Builder::new()
        .name("pinready-ht-install".into())
        .spawn(move || match install(&vpx_install_dir, &tx) {
            Ok(tag) => {
                let _ = tx.send(HtEvent::Done { tag });
            }
            Err(e) => {
                let _ = tx.send(HtEvent::Error(format!("{e:#}")));
            }
        })
        .expect("spawn headtracking install thread");
    rx
}

fn install(vpx_install_dir: &Path, tx: &Sender<HtEvent>) -> Result<String> {
    let suffixes = platform_asset_suffixes();
    if suffixes.is_empty() {
        bail!("no headtracking build for this platform");
    }

    let _ = tx.send(HtEvent::Status("ht_status_checking"));
    let json = latest_release()?;
    let tag = json["tag_name"]
        .as_str()
        .context("missing tag_name")?
        .to_string();
    let (asset_name, asset_url) = find_asset(&json, suffixes)
        .with_context(|| format!("no asset ending in {} on release {tag}", suffixes[0]))?;

    let _ = tx.send(HtEvent::Status("ht_status_downloading"));
    let tools = tools_dir(vpx_install_dir);
    std::fs::create_dir_all(&tools).context("create headtracking-tools dir")?;
    let tmp = tools.join(if asset_name.ends_with(".zip") {
        ".ht_download.zip"
    } else {
        ".ht_download.tar.gz"
    });
    {
        let response = ureq::get(asset_url)
            .header("User-Agent", "PinReady")
            .call()
            .context("download headtracking release")?;
        let mut reader = response.into_body().into_reader();
        let mut file = std::fs::File::create(&tmp).context("create download temp file")?;
        std::io::copy(&mut reader, &mut file).context("write download")?;
    }

    let _ = tx.send(HtEvent::Status("ht_status_installing"));
    // A file the new version no longer has would break its signature.
    let _ = std::fs::remove_dir_all(tools.join(DEMO_APP));
    let extract_result = if asset_name.ends_with(".zip") {
        crate::updater::extract_zip(&tmp, &tools)
    } else {
        crate::updater::extract_tar_gz(&tmp, &tools)
    };
    let _ = std::fs::remove_file(&tmp);
    extract_result.context("extract headtracking release")?;

    // The demo and its setup/ folder stay in headtracking-tools.
    let dest = plugin_dir(vpx_install_dir, &crate::config::vpx_pref_dir());
    install_plugin(&tools, &dest, &beside_vpx(vpx_install_dir))?;
    // Archives extracted by the zip path lose the exec bit; harmless
    // elsewhere.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let demo = tools.join(demo_bin_name());
        if demo.is_file() {
            let _ = std::fs::set_permissions(&demo, std::fs::Permissions::from_mode(0o755));
        }
    }

    // Enable the plugin in the ini — installing without enabling would
    // leave the user staring at a table that doesn't move.
    match crate::config::VpxConfig::load(None) {
        Ok(mut ini) => {
            ini.set("Plugin.HeadTracking", "Enable", "1");
            // ...and put the view set on the Window projection, the only one
            // that reads the eye position the plugin feeds VPX. Same reason as
            // above: an installed-but-inert feature just looks broken.
            // Absent key = VPX's own default (0, Desktop); guessing "cabinet"
            // here would write the projection into a view set VPX never reads.
            let view_mode = ini.get_i32("Player", "BGSet").unwrap_or(0);
            ini.set_window_projection(view_mode);
            if let Err(e) = ini.save() {
                log::warn!("headtracking: enabling in ini failed: {e:#}");
            }
        }
        Err(e) => log::warn!("headtracking: ini not loadable, plugin not auto-enabled: {e:#}"),
    }

    Ok(tag)
}

/// Copy the plugin from the extracted release into `dest`, and leave no copy
/// in `old`, which VPX would load instead.
fn install_plugin(tools: &Path, dest: &Path, old: &Path) -> Result<()> {
    std::fs::create_dir_all(dest).with_context(|| format!("create {}", dest.display()))?;
    for name in [plugin_lib_name(), "plugin.cfg"] {
        let src = tools.join(name);
        if !src.is_file() {
            bail!("release archive is missing {name}");
        }
        std::fs::copy(&src, dest.join(name)).with_context(|| format!("copy {name}"))?;
    }
    if old != dest {
        remove_plugin(old)?;
    }
    Ok(())
}

/// Launch the demo (non-blocking) from the tools dir so its `setup/`
/// driver installer resolves next to the binary.
pub fn launch_demo(vpx_install_dir: &Path) -> Result<()> {
    let tools = tools_dir(vpx_install_dir);
    let app = tools.join(DEMO_APP);
    if cfg!(target_os = "macos") && app.is_dir() {
        // Started as an application, it asks for the camera in its own name. As
        // our child it would ask in ours, and we have no reason to give.
        let status = std::process::Command::new("/usr/bin/open")
            .arg(&app)
            .status()
            .context("run open")?;
        if !status.success() {
            bail!("macOS could not open {}", app.display());
        }
        return Ok(());
    }
    let demo = tools.join(demo_bin_name());
    if !demo.is_file() {
        bail!("demo not found at {}", demo.display());
    }
    std::process::Command::new(&demo)
        .current_dir(&tools)
        .spawn()
        .with_context(|| format!("launch {}", demo.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_former_name_of_the_arm_builds_is_still_found() {
        let release = |names: &[&str]| {
            let assets: Vec<_> = names
                .iter()
                .map(|n| serde_json::json!({ "name": n, "browser_download_url": format!("https://x/{n}") }))
                .collect();
            serde_json::json!({ "assets": assets })
        };
        let suffixes = ["macos-arm64.tar.gz", "macos-aarch64.tar.gz"];
        let former = "headtracking-0.0.56-preview-app-macos-aarch64.tar.gz";
        let current = "headtracking-0.0.57-preview-app-macos-arm64.tar.gz";

        let old = release(&["headtracking-0.0.56-preview-linux-aarch64.tar.gz", former]);
        assert_eq!(find_asset(&old, &suffixes).unwrap().0, former);
        // both names are there for a while
        let both = release(&[
            "headtracking-0.0.57-preview-app-macos-aarch64.tar.gz",
            current,
        ]);
        assert_eq!(
            find_asset(&both, &suffixes),
            Some((current, format!("https://x/{current}").as_str()))
        );
        assert_eq!(find_asset(&release(&[]), &suffixes), None);
    }

    fn write_plugin(dir: &Path, version: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(plugin_lib_name()), version).unwrap();
        std::fs::write(
            dir.join("plugin.cfg"),
            format!("[plugin]\nid=HeadTracking\nversion = {version}\n"),
        )
        .unwrap();
    }

    #[test]
    fn the_plugin_moves_to_the_settings_of_vpx() {
        let dir = tempfile::tempdir().unwrap();
        let (vpx, pref) = (dir.path().join("vpx"), dir.path().join("10.9"));
        let tools = tools_dir(&vpx);
        let old = beside_vpx(&vpx);
        assert_eq!(loaded_version(&vpx, &pref), None);

        // What PinReady 0.34.2 left: read by VPX, except on macOS.
        write_plugin(&old, "0.0.54");
        let before = (!cfg!(target_os = "macos")).then_some("0.0.54");
        assert_eq!(loaded_version(&vpx, &pref).as_deref(), before);

        write_plugin(&tools, "0.0.55");
        std::fs::write(old.join("notes.txt"), "mine").unwrap();
        let dest = plugin_dir(&vpx, &pref);
        assert_eq!(dest, pref.join("plugins").join("headtracking"));
        install_plugin(&tools, &dest, &old).unwrap();
        assert_eq!(loaded_version(&vpx, &pref).as_deref(), Some("0.0.55"));
        assert!(dest.join(plugin_lib_name()).is_file());
        assert!(!old.join(plugin_lib_name()).exists());
        assert!(old.join("notes.txt").is_file());

        // Again, with nothing but our own files in the old folder.
        std::fs::remove_file(old.join("notes.txt")).unwrap();
        install_plugin(&tools, &dest, &old).unwrap();
        assert!(!old.exists());
    }

    #[test]
    fn vpx_10_8_keeps_its_plugins_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let (vpx, pref) = (dir.path().join("vpx"), dir.path().join("10.8"));
        write_plugin(&tools_dir(&vpx), "0.0.55");
        let dest = plugin_dir(&vpx, &pref);
        assert_eq!(dest, beside_vpx(&vpx));
        install_plugin(&tools_dir(&vpx), &dest, &beside_vpx(&vpx)).unwrap();
        assert_eq!(version_in(&dest).as_deref(), Some("0.0.55"));
    }

    /// Up to 0.0.54 the demo was a bare program, now a link of the same name
    /// takes its place.
    #[cfg(unix)]
    #[test]
    fn the_macos_application_replaces_the_bare_program() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("ht.tar.gz");
        let program = format!("{DEMO_APP}/Contents/MacOS/headtracking-demo");
        let gz = flate2::write::GzEncoder::new(
            std::fs::File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        );
        let mut tar = tar::Builder::new(gz);
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_size(0);
        tar.append_link(&mut link, "headtracking-demo", &program)
            .unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_size(3);
        file.set_mode(0o755);
        tar.append_data(&mut file, &program, &b"new"[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap();

        let tools = dir.path().join("headtracking-tools");
        std::fs::create_dir(&tools).unwrap();
        std::fs::write(tools.join("headtracking-demo"), "old").unwrap();
        // Twice: the second time over the link.
        for _ in 0..2 {
            crate::updater::extract_tar_gz(&archive, &tools).unwrap();
            let demo = tools.join("headtracking-demo");
            assert!(demo.is_symlink() && demo.is_file());
            assert_eq!(std::fs::read_to_string(demo).unwrap(), "new");
        }
    }
}
