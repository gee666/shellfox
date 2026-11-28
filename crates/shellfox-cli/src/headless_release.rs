//! The latest stable headless release and its verified, resumable download.
use crate::headless_package as package;
use anyhow::{ensure, Context, Result};
use reqwest::{redirect::Policy, Client, Url};
use semver::Version;
use shellfox_service::update_download::{self, verified, Partial};
use std::{path::Path, path::PathBuf, time::Duration};

pub const RELEASES: &str = "https://github.com/gee666/shellfox/releases";
const LATEST: &str = "https://api.github.com/repos/gee666/shellfox/releases/latest";
const AGENT: &str = "shellfox-updater";
const METADATA_LIMIT: usize = 2 * 1024 * 1024;
const ASSET_LIMIT: u64 = 768 * 1024 * 1024;
/// Partial and verified downloads, in the original installation.
pub const DOWNLOADS: &str = "headless-update-downloads";

pub struct Asset {
    url: Url,
    size: u64,
    sha256: String,
}

pub async fn latest() -> Result<Option<(Version, Option<Asset>)>> {
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect_policy(Policy::none())
        .build()?;
    let mut response = client
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", AGENT)
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    ensure!(
        response.status().is_success(),
        "Release lookup failed with HTTP {}.",
        response.status()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= METADATA_LIMIT,
            "Release metadata is too large."
        );
        bytes.extend(chunk);
    }
    let release: serde_json::Value = serde_json::from_slice(&bytes)?;
    let tag = release["tag_name"]
        .as_str()
        .context("Invalid stable release metadata.")?;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag))?;
    ensure!(
        tag.len() <= 65
            && release["draft"] != true
            && release["prerelease"] != true
            && version.pre.is_empty()
            && version.build.is_empty(),
        "Invalid stable release metadata."
    );
    let name = package::asset_name(&version.to_string());
    let matches: Vec<_> = release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|asset| asset["name"].as_str() == Some(&name))
        .collect();
    let asset = match matches.as_slice() {
        [asset] => parse_asset(asset, tag, &name),
        _ => None,
    };
    Ok(Some((version, asset)))
}

pub fn parse_asset(asset: &serde_json::Value, tag: &str, name: &str) -> Option<Asset> {
    let mut expected = Url::parse(RELEASES).ok()?;
    expected
        .path_segments_mut()
        .ok()?
        .extend(["download", tag, name]);
    let url: Url = asset["browser_download_url"].as_str()?.parse().ok()?;
    let size = asset["size"].as_u64()?;
    let digest = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    (url == expected
        && (1..=ASSET_LIMIT).contains(&size)
        && digest.len() == 64
        && digest.bytes().all(|b| b.is_ascii_hexdigit()))
    .then(|| Asset {
        url,
        size,
        sha256: digest.to_ascii_lowercase(),
    })
}

fn trusted(url: &Url) -> bool {
    url.username().is_empty()
        && url.password().is_none()
        && url.scheme() == "https"
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}

/// Downloads into `<anchor>/headless-update-downloads`, continuing an
/// earlier partial file of the same release. Returns the verified archive.
pub async fn download(asset: &Asset, anchor: &Path, version: &str) -> Result<PathBuf> {
    let destination = update_download::slot(
        &anchor.join(DOWNLOADS),
        &package::asset_name(version),
        &asset.sha256,
    )?;
    if verified(&destination, asset.size, &asset.sha256)? {
        return Ok(destination);
    }
    let mut partial = Partial::open(&destination, asset.size, &asset.sha256)?;
    let client = Client::builder()
        .timeout(Duration::from_secs(1800))
        .connect_timeout(Duration::from_secs(10))
        .redirect_policy(Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 || !trusted(attempt.url()) {
                attempt.error("Untrusted update redirect")
            } else {
                attempt.follow()
            }
        }))
        .build()?;
    let mut request = client.get(asset.url.clone()).header("User-Agent", AGENT);
    if let Some(range) = partial.range() {
        request = request.header("Range", range);
    }
    let mut response = request.send().await?;
    ensure!(trusted(response.url()), "Untrusted update asset origin.");
    let range = response
        .headers()
        .get("content-range")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    partial.accept(response.status().as_u16(), range.as_deref())?;
    while let Some(chunk) = response.chunk().await? {
        partial.write(&chunk)?;
    }
    partial.finish()
}
