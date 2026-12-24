//! Collects the licences of everything that ends up in the app, as those licences ask for. Same texts
//! are given once, with all the packages they are for.

use crate::{cargo, said, Result};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// muxboard has no browser, no cloud and no remote access, which is why it has no policies to lock
/// them on managed computers either. See "Managed Macs" in SECURITY.md before letting one of these in.
const NETWORK: &[&str] = &[
    "reqwest", "hyper", "ureq", "curl", "isahc", "attohttpc", "h2", "h3", "quinn", "iroh", "tungstenite", "tokio-tungstenite", "russh", "ssh2",
    "rustls", "native-tls", "openssl", "async-tungstenite", "surf", "minreq", "socket2", "async-net", "smol",
];

struct Package {
    name: String,
    title: String,
    texts: Vec<String>,
}

/// The names of files that licences are in.
fn is_licence(file: &str) -> bool {
    let file = file.to_lowercase();
    ["license", "licence", "copying", "notice", "copyright"].iter().any(|start| file.starts_with(start))
}

fn package(about: &Value) -> Option<Package> {
    let text = |key: &str| about[key].as_str();
    let folder = Path::new(text("manifest_path")?).parent()?;
    let mut files: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|file| is_licence(&file.file_name().to_string_lossy())).collect();
    files.sort_by_key(|file| file.file_name());
    let texts = files.iter().filter_map(|file| std::fs::read_to_string(file.path()).ok());
    let home = text("repository").map(|home| format!("  {home}")).unwrap_or_default();
    Some(Package {
        name: text("name")?.to_string(),
        title: format!("{} {} ({}){home}", text("name")?, text("version")?, text("license").unwrap_or("see its text")),
        texts: texts.map(|text| text.replace("\r\n", "\n").trim().to_string()).collect(),
    })
}

/// `targets` are the systems it is built for. Empty for this one.
pub fn collect(targets: &[&str]) -> Result<String> {
    let version = said(std::process::Command::new("rustc").arg("-vV"))?;
    let here = version.lines().find_map(|line| line.strip_prefix("host: ")).ok_or("rustc does not say what this system is")?;
    let here = [here];
    // Not a package: some of the window's icons.
    let icons = include_str!("../../window/icons/LICENSE").replace("\r\n", "\n").trim().to_string();
    let mut packages = vec![Package { name: "phosphor".into(), title: "Phosphor Icons (MIT)  https://phosphoricons.com".into(), texts: vec![icons] }];
    for target in if targets.is_empty() { &here } else { targets } {
        let tree = ["tree", "-q", "-p", "muxboard-window", "-p", "muxboard", "-e", "normal", "--prefix", "none", "--format", "{p}", "--target", *target];
        let tree = said(cargo().args(tree))?;
        let shipped: BTreeSet<Vec<&str>> = tree.lines().map(|line| line.split(' ').take(2).collect()).collect();
        let about: Value = serde_json::from_str(&said(cargo().args(["metadata", "--format-version", "1", "--filter-platform", target]))?)?;
        let from_others = about["packages"].as_array().ok_or("cargo lists no packages")?.iter().filter(|one| !one["source"].is_null());
        for one in from_others {
            let version = format!("v{}", one["version"].as_str().unwrap_or_default());
            if shipped.contains(&vec![one["name"].as_str().unwrap_or_default(), &version]) {
                packages.extend(package(one).filter(|one| packages.iter().all(|other| other.title != one.title)));
            }
        }
    }

    let online: Vec<&str> = packages.iter().map(|one| one.name.as_str()).filter(|name| NETWORK.contains(name)).collect();
    if !online.is_empty() {
        return Err(format!("These can go online, and are not meant to be in the app: {}", online.join(", ")).into());
    }
    Ok(write(&packages))
}

fn write(packages: &[Package]) -> String {
    let line = "=".repeat(80);
    let mut texts: Vec<(&str, Vec<&str>)> = vec![];
    for one in packages {
        for text in &one.texts {
            match texts.iter_mut().find(|(other, _)| other == text) {
                Some((_, users)) => users.push(&one.title),
                None => texts.push((text, vec![&one.title])),
            }
        }
    }
    let without: Vec<&str> = packages.iter().filter(|one| one.texts.is_empty()).map(|one| one.title.as_str()).collect();
    println!("{} packages, {} licence texts, {} packages without one", packages.len(), texts.len(), without.len());
    let mut all = "muxboard contains the following open source software. Thank you to everyone who wrote it.\n\n".to_string();
    for (text, users) in texts {
        all += &format!("{line}\n{}\n{line}\n\n{text}\n\n", users.join("\n"));
    }
    all + &format!("{line}\nThese came without a licence text of their own. Their licence is the one named.\n{line}\n\n{}\n", without.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_given_once_with_all_that_it_is_for() {
        let one = |name: &str, texts: &[&str]| Package { name: name.into(), title: format!("{name} 1.0 (MIT)"), texts: texts.iter().map(|text| text.to_string()).collect() };
        let text = write(&[one("a", &["MIT text"]), one("b", &["Apache text", "MIT text"]), one("c", &[])]);
        assert_eq!(text.matches("MIT text").count(), 1);
        assert!(text.contains("a 1.0 (MIT)\nb 1.0 (MIT)\n"));
        assert!(text.contains("is the one named.") && text.trim_end().ends_with("c 1.0 (MIT)"));
    }

    #[test]
    fn licences_go_by_many_names() {
        assert!(["LICENSE", "License-MIT.md", "LICENCE.txt", "COPYING", "NOTICE"].into_iter().all(is_licence));
        assert!(!["README.md", "src", "Cargo.toml"].into_iter().any(is_licence));
    }
}
