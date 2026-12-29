use anyhow::{anyhow, bail, Context, Result};
use flate2::read::GzDecoder;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;

const RELEASES_LATEST: &str = "https://api.github.com/repos/inasaku86/himo/releases/latest";

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

pub fn run(check_only: bool) -> Result<()> {
    if offline() {
        bail!("HIMO_OFFLINE is set; cannot query GitHub Releases");
    }
    let current = current_version()?;
    let release = fetch_latest_release()?;
    let latest = parse_release_version(&release.tag_name)?;
    if current >= latest {
        println!("himo {current} is already up to date.");
        return Ok(());
    }
    if check_only {
        println!("update available: {current} -> {latest}");
        return Ok(());
    }
    apply_upgrade(&release)?;
    println!("upgraded himo {current} -> {latest}");
    Ok(())
}

fn offline() -> bool {
    matches!(
        std::env::var("HIMO_OFFLINE").ok().as_deref(),
        Some("1" | "true" | "yes")
    )
}

fn current_version() -> Result<Version> {
    Version::parse(env!("CARGO_PKG_VERSION")).context("parse CARGO_PKG_VERSION")
}

pub fn parse_release_version(tag: &str) -> Result<Version> {
    let trimmed = tag.trim().trim_start_matches('v');
    Version::parse(trimmed).with_context(|| format!("parse release version `{tag}`"))
}

pub fn is_up_to_date(current: &Version, latest: &Version) -> bool {
    current >= latest
}

fn user_agent() -> String {
    format!("himo/{}", env!("CARGO_PKG_VERSION"))
}

fn fetch_latest_release() -> Result<GithubRelease> {
    let response = crate::http::get(RELEASES_LATEST)
        .set("User-Agent", &user_agent())
        .set("Accept", "application/vnd.github+json")
        .call()
        .context("query GitHub Releases latest")?;
    let body = response
        .into_string()
        .context("read GitHub Releases latest response")?;
    parse_release_json(&body)
}

fn parse_release_json(body: &str) -> Result<GithubRelease> {
    serde_json::from_str(body).context("parse GitHub Releases latest JSON")
}

pub fn asset_name_for_target(os: &str, arch: &str) -> Result<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Ok("himo-aarch64-apple-darwin.tar.gz"),
        ("macos", "x86_64") => Ok("himo-x86_64-apple-darwin.tar.gz"),
        ("linux", "x86_64") => Ok("himo-x86_64-unknown-linux-gnu.tar.gz"),
        ("linux", "aarch64") => Ok("himo-aarch64-unknown-linux-gnu.tar.gz"),
        ("windows", "x86_64") => Ok("himo-x86_64-pc-windows-msvc.zip"),
        _ => bail!("no prebuilt himo release for {arch}-{os}"),
    }
}

fn current_asset_name() -> Result<&'static str> {
    asset_name_for_target(std::env::consts::OS, std::env::consts::ARCH)
}

fn apply_upgrade(release: &GithubRelease) -> Result<()> {
    let asset_name = current_asset_name()?;
    let archive = release
        .assets
        .iter()
        .find(|asset| asset.name == asset_name)
        .ok_or_else(|| anyhow!("latest release is missing asset `{asset_name}`"))?;
    let bytes = download_bytes(&archive.browser_download_url)?;
    let checksum_name = format!("{asset_name}.sha256");
    if let Some(checksum) = release
        .assets
        .iter()
        .find(|asset| asset.name == checksum_name)
    {
        let checksum_text = download_text(&checksum.browser_download_url)?;
        verify_sha256(&bytes, &checksum_text, asset_name)?;
    }
    let binary = extract_himo_binary(&bytes, asset_name)?;
    replace_current_exe(&binary)
}

fn download_bytes(url: &str) -> Result<Vec<u8>> {
    let response = crate::http::get(url)
        .set("User-Agent", &user_agent())
        .call()
        .with_context(|| format!("download {url}"))?;
    let mut reader = response.into_reader();
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .with_context(|| format!("read {url}"))?;
    Ok(bytes)
}

fn download_text(url: &str) -> Result<String> {
    let bytes = download_bytes(url)?;
    String::from_utf8(bytes).with_context(|| format!("{url} is not valid UTF-8"))
}

pub fn parse_sha256_checksum(text: &str, asset_name: &str) -> Result<String> {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        if hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            if let Some(name) = parts.next() {
                let name = name.trim_start_matches('*');
                if name != asset_name
                    && Path::new(name).file_name().and_then(|n| n.to_str()) != Some(asset_name)
                {
                    continue;
                }
            }
            return Ok(hash.to_ascii_lowercase());
        }
    }
    bail!("checksum file for `{asset_name}` did not contain a SHA-256 digest");
}

pub fn verify_sha256(bytes: &[u8], checksum_text: &str, asset_name: &str) -> Result<()> {
    let expected = parse_sha256_checksum(checksum_text, asset_name)?;
    let actual = hex::encode(Sha256::digest(bytes));
    if actual != expected {
        bail!("SHA-256 mismatch for `{asset_name}`: expected {expected}, got {actual}");
    }
    Ok(())
}

pub fn extract_himo_binary(archive: &[u8], asset_name: &str) -> Result<Vec<u8>> {
    if asset_name.ends_with(".tar.gz") {
        extract_from_tar_gz(archive)
    } else if asset_name.ends_with(".zip") {
        extract_from_zip(archive)
    } else {
        bail!("unsupported release archive `{asset_name}`");
    }
}

fn is_himo_binary_name(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some("himo" | "himo.exe")
    )
}

fn extract_from_tar_gz(archive: &[u8]) -> Result<Vec<u8>> {
    let decoder = GzDecoder::new(Cursor::new(archive));
    let mut tar = tar::Archive::new(decoder);
    for entry in tar.entries().context("read tar.gz archive")? {
        let mut entry = entry.context("read tar.gz entry")?;
        let path = entry.path().context("read tar.gz entry path")?.into_owned();
        if is_himo_binary_name(&path) {
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .context("read himo binary from tar.gz")?;
            return Ok(bytes);
        }
    }
    bail!("release archive did not contain a `himo` binary");
}

fn extract_from_zip(archive: &[u8]) -> Result<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(archive)).context("read zip archive")?;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).context("read zip entry")?;
        let name = file.name().replace('\\', "/");
        if is_himo_binary_name(Path::new(&name)) {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .context("read himo binary from zip")?;
            return Ok(bytes);
        }
    }
    bail!("release archive did not contain a `himo` binary");
}

fn replace_current_exe(binary: &[u8]) -> Result<()> {
    let current = std::env::current_exe().context("resolve current himo executable")?;
    let current = current.canonicalize().unwrap_or(current);
    let dir = current
        .parent()
        .ok_or_else(|| anyhow!("current executable has no parent directory"))?;
    let tmp = dir.join(format!(
        ".himo-upgrade-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::write(&tmp, binary).with_context(|| format!("write {}", tmp.display()))?;
    set_executable(&tmp)?;
    replace_file(&tmp, &current)?;
    Ok(())
}

fn set_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path)
            .with_context(|| format!("stat {}", path.display()))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).with_context(|| format!("chmod {}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn replace_file(tmp: &Path, current: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        fs::rename(tmp, current)
            .with_context(|| format!("replace {} with {}", current.display(), tmp.display()))?;
    }
    #[cfg(windows)]
    {
        let backup = current.with_extension("old");
        let _ = fs::remove_file(&backup);
        if current.exists() {
            fs::rename(current, &backup)
                .with_context(|| format!("move running binary {} aside", current.display()))?;
        }
        if let Err(err) = fs::rename(tmp, current) {
            let _ = fs::rename(&backup, current);
            let _ = fs::remove_file(tmp);
            return Err(err).with_context(|| format!("replace {}", current.display()));
        }
        let _ = fs::remove_file(&backup);
    }
    #[cfg(not(any(unix, windows)))]
    {
        fs::rename(tmp, current).with_context(|| format!("replace {}", current.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn semver_comparison_strips_v_prefix_and_orders_releases() {
        let current = parse_release_version("0.3.1").unwrap();
        let latest = parse_release_version("v0.4.0").unwrap();
        assert!(latest > current);
        assert!(!is_up_to_date(&current, &latest));
        assert!(is_up_to_date(&latest, &current));
        assert!(is_up_to_date(&current, &current));
        assert!(parse_release_version("v1.0.0").unwrap() > parse_release_version("0.9.9").unwrap());
    }

    #[test]
    fn maps_supported_targets_to_cargo_dist_archives() {
        assert_eq!(
            asset_name_for_target("macos", "aarch64").unwrap(),
            "himo-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(
            asset_name_for_target("macos", "x86_64").unwrap(),
            "himo-x86_64-apple-darwin.tar.gz"
        );
        assert_eq!(
            asset_name_for_target("linux", "x86_64").unwrap(),
            "himo-x86_64-unknown-linux-gnu.tar.gz"
        );
        assert_eq!(
            asset_name_for_target("linux", "aarch64").unwrap(),
            "himo-aarch64-unknown-linux-gnu.tar.gz"
        );
        assert_eq!(
            asset_name_for_target("windows", "x86_64").unwrap(),
            "himo-x86_64-pc-windows-msvc.zip"
        );
        assert!(asset_name_for_target("linux", "riscv64").is_err());
    }

    #[test]
    fn verifies_sha256_checksum_files() {
        let bytes = b"himo-archive";
        let digest = hex::encode(Sha256::digest(bytes));
        let gnu = format!("{digest} *himo-x86_64-unknown-linux-gnu.tar.gz\n");
        verify_sha256(bytes, &gnu, "himo-x86_64-unknown-linux-gnu.tar.gz").unwrap();
        verify_sha256(bytes, &digest, "himo-x86_64-unknown-linux-gnu.tar.gz").unwrap();
        let err =
            verify_sha256(b"other", &gnu, "himo-x86_64-unknown-linux-gnu.tar.gz").unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"));
    }

    #[test]
    fn extracts_himo_from_tar_gz_and_zip() {
        let payload = b"#!/bin/fake-himo\n";
        let tar_gz = tar_gz_with_himo(payload);
        assert_eq!(
            extract_himo_binary(&tar_gz, "himo-x86_64-unknown-linux-gnu.tar.gz").unwrap(),
            payload
        );
        let zip = zip_with_himo(payload);
        assert_eq!(
            extract_himo_binary(&zip, "himo-x86_64-pc-windows-msvc.zip").unwrap(),
            payload
        );
    }

    fn tar_gz_with_himo(payload: &[u8]) -> Vec<u8> {
        let mut tar_bytes = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_bytes);
            let mut header = tar::Header::new_gnu();
            header
                .set_path("himo-x86_64-unknown-linux-gnu/himo")
                .unwrap();
            header.set_size(payload.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append(&header, payload).unwrap();
            builder.finish().unwrap();
        }
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&tar_bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn zip_with_himo(payload: &[u8]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default();
            writer
                .start_file("himo-x86_64-pc-windows-msvc/himo.exe", options)
                .unwrap();
            writer.write_all(payload).unwrap();
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn parses_github_latest_release_json() {
        let json = r#"{
            "tag_name": "v0.4.0",
            "assets": [
                {"name": "himo-x86_64-unknown-linux-gnu.tar.gz", "browser_download_url": "https://example.invalid/himo.tar.gz"}
            ]
        }"#;
        let release = parse_release_json(json).unwrap();
        assert_eq!(release.tag_name, "v0.4.0");
        assert_eq!(
            release.assets[0].name,
            "himo-x86_64-unknown-linux-gnu.tar.gz"
        );
    }
}
