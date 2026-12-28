//! Newer versions from GitHub.
//!
//! A release has three files: `mantel.json` with the version, size and checksum of the package, `mantel.json.sig` with its signature, and
//! `mantel.zip`. Only the signature decides, so it does not matter who carries the files. While the repository is private they are fetched
//! by the GitHub program (`gh`), in the name of whoever is signed in there; Mantel never sees or keeps a token. Once the repository is
//! public the plain address answers, which is always tried first.
use crate::package::version;
use crate::places::Places;
use crate::{files, folder, procs, running, sign, Result};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const REPOSITORY: &str = "HortonSoftware/mantel";
const LIST: &str = "mantel.json";
const SIGNATURE: &str = "mantel.json.sig";
const PACKAGE: &str = "mantel.zip";
/// Nothing Mantel has a reason to be larger than.
const LARGEST: u64 = 1 << 30;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Release {
    pub version: String,
    pub size: u64,
    pub sha256: String,
}

fn system(name: &str) -> PathBuf {
    Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join("System32").join(name)
}
/// `tag`: nothing for the newest release.
fn fetch(p: &Places, name: &str, tag: Option<&str>, most: u64, to: &Path) -> Result<()> {
    if let Some(root) = &p.root {
        // A test publishes into a folder.
        return fs::copy(root.join("release").join(name), to.join(name)).map(|_| ()).map_err(|_| "GitHub does not answer.".into());
    }
    let time = Duration::from_secs(if most > 1 << 20 { 1800 } else { 40 });
    let place = tag.map_or("latest/download".into(), |t| format!("download/{t}"));
    let url = format!("https://github.com/{REPOSITORY}/releases/{place}/{name}");
    let words = format!("--silent --fail --location --proto =https --proto-redir =https --connect-timeout 15 --max-filesize {most} --output \"{}\" {url}", to.join(name).display());
    let there = |r: Result<procs::Said>| r.is_ok_and(|s| s.code == 0) && to.join(name).is_file();
    if there(procs::ask(p, &system("curl.exe"), &words, time, &[])) {
        return Ok(());
    }
    let words = format!("release download {} --repo {REPOSITORY} --pattern {name} --dir \"{}\" --clobber", tag.unwrap_or_default(), to.display());
    let quiet = [("GH_PROMPT_DISABLED", "1"), ("GH_NO_UPDATE_NOTIFIER", "1")];
    if there(procs::ask(p, Path::new("gh"), &words, time, &quiet)) {
        return Ok(());
    }
    Err("GitHub does not answer, or has no version for you.".into())
}

fn scratch(p: &Places, name: &str) -> Result<PathBuf> {
    let d = p.home().join(name);
    files::delete_folder(p, &d)?;
    fs::create_dir_all(&d).map_err(|e| files::wrong("This folder could not be made", &d, e))?;
    Ok(d)
}

/// The newest release, if it is newer than what is installed. Without a key nobody is asked, because no answer could be believed.
pub fn look(p: &Places) -> Result<Option<Release>> {
    newest(p, "look")
}
/// In a folder of its own for each purpose, because the bar may look while somebody updates.
fn newest(p: &Places, name: &str) -> Result<Option<Release>> {
    if p.keys.is_empty() {
        return Ok(None);
    }
    let Some(had) = folder::installed(p) else { return Ok(None) };
    let d = scratch(p, name)?;
    let r = read(p, &d);
    let _ = files::delete_folder(p, &d);
    Ok(r?.into_iter().find(|r| version(&r.version) > version(&had)))
}
fn read(p: &Places, d: &Path) -> Result<Option<Release>> {
    for name in [LIST, SIGNATURE] {
        fetch(p, name, None, 100_000, d)?;
    }
    let of = |name: &str| fs::read(d.join(name)).map_err(|e| e.to_string());
    let (list, signature) = (of(LIST)?, of(SIGNATURE)?);
    let signature = sign::unhex(&String::from_utf8_lossy(&signature)).unwrap_or_default();
    if !sign::signed(&p.keys, &list, &signature)? {
        return Err("What GitHub offers is not signed by the makers of Mantel.".into());
    }
    let r: Release = serde_json::from_slice(&list).map_err(|_| "What GitHub offers cannot be read.".to_string())?;
    if version(&r.version).is_none() || r.size > LARGEST {
        return Err("What GitHub offers makes no sense.".into());
    }
    Ok(Some(r))
}

/// Fetches the newest release and installs it.
pub fn update(p: &Places) -> Result<String> {
    if p.keys.is_empty() {
        return Err("This version does not know whom to believe, so it fetches nothing. Give it the folder of a package.".into());
    }
    let Some(r) = newest(p, "look-update")? else { return Err("This is the newest version.".into()) };
    running::free(p)?;
    p.say(&format!("Fetching Mantel {}", r.version));
    let d = p.home().join("download");
    let done = unpack(p, &r, &d).and_then(|f| folder::install(p, &f, false));
    // The package itself stays if it could not be installed, for the next try.
    let _ = files::delete_folder(p, &d.join("package"));
    done
}
fn unpack(p: &Places, r: &Release, d: &Path) -> Result<PathBuf> {
    let (zip, to) = (d.join(PACKAGE), d.join("package"));
    let whole = || fs::read(&zip).is_ok_and(|b| b.len() as u64 == r.size && sign::sha256(&b).is_ok_and(|s| sign::hex(&s).eq_ignore_ascii_case(&r.sha256)));
    // It may be there from the last try.
    if !whole() {
        files::delete_folder(p, d)?;
        fs::create_dir_all(d).map_err(|e| files::wrong("This folder could not be made", d, e))?;
        fetch(p, PACKAGE, Some(&format!("v{}", r.version)), r.size, d)?;
        if !whole() {
            return Err("What arrived is not what was published.".into());
        }
    }
    files::delete_folder(p, &to)?;
    fs::create_dir_all(&to).map_err(|e| files::wrong("This folder could not be made", &to, e))?;
    let said = procs::ask(p, &system("tar.exe"), &format!("-xf \"{}\" -C \"{}\"", zip.display(), to.display()), Duration::from_secs(300), &[])?;
    if said.code != 0 {
        return Err("The package could not be unpacked.".into());
    }
    // Signed as this version, so it may not call itself another one.
    if crate::package::Package::read(&to)?.version != r.version {
        return Err("The package is damaged: it is of another version.".into());
    }
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sign::tests::sign as make;

    /// Published by hand into a folder, up to the point where it would be installed.
    #[test]
    fn a_release_counts_only_if_it_is_signed_and_whole() {
        let root = std::env::temp_dir().join(format!("mantel-release-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut p = Places::at(&root);
        let (from, pack) = (root.join("release"), root.join("pack"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&pack).unwrap();
        let entry = |n: &str| serde_json::json!({ "path": n, "size": 1, "sha256": "" });
        let files = ["mantel.exe", "mantel-core.exe", "mantel-setup.exe"].map(entry);
        let list = serde_json::json!({ "version": "0.7.0", "files": files });
        fs::write(pack.join("package.json"), list.to_string()).unwrap();
        // The same tar that unpacks it.
        let made = std::process::Command::new(system("tar.exe")).args(["-a", "-cf"]).arg(from.join(PACKAGE)).arg("-C").arg(&pack).arg("package.json").status().unwrap();
        assert!(made.success());
        let zip = fs::read(from.join(PACKAGE)).unwrap();
        let publish = |version: &str| {
            let list = serde_json::json!({ "version": version, "size": zip.len(), "sha256": sign::hex(&sign::sha256(&zip).unwrap()) }).to_string();
            let (key, s) = make(list.as_bytes());
            fs::write(from.join(LIST), list).unwrap();
            fs::write(from.join(SIGNATURE), sign::hex(&s) + "\r\n").unwrap();
            key
        };
        let key = publish("0.7.0");
        assert_eq!(look(&p), Ok(None), "without a key nobody is asked");
        assert!(update(&p).is_err());
        p.keys = vec![key];
        assert_eq!(look(&p), Ok(None), "nothing is installed");
        let have = |v: &str| {
            fs::create_dir_all(p.package()).unwrap();
            fs::write(p.package().join("package.json"), list.to_string().replace("0.7.0", v)).unwrap();
        };
        have("0.7.0");
        assert_eq!(look(&p), Ok(None));
        have("0.6.9");
        let r = look(&p).unwrap().unwrap();
        assert_eq!(r.version, "0.7.0");
        let d = scratch(&p, "download").unwrap();
        assert!(unpack(&p, &r, &d).unwrap().join("package.json").is_file());

        // It waits there, and is not fetched again.
        fs::remove_file(from.join(PACKAGE)).unwrap();
        assert!(unpack(&p, &r, &d).unwrap().join("package.json").is_file());

        // Another zip, with the same signature.
        let mut other = zip.clone();
        other[10] ^= 1;
        fs::write(from.join(PACKAGE), &other).unwrap();
        assert!(unpack(&p, &r, &scratch(&p, "download").unwrap()).unwrap_err().contains("not what was published"));
        fs::write(from.join(PACKAGE), &zip).unwrap();
        // Another list, with the same signature.
        let text = fs::read_to_string(from.join(LIST)).unwrap();
        fs::write(from.join(LIST), text.replace("0.7.0", "0.8.0")).unwrap();
        assert!(look(&p).unwrap_err().contains("not signed"));
        // Signed, but the package calls itself something else.
        p.keys = vec![publish("0.8.0")];
        let r = look(&p).unwrap().unwrap();
        assert!(unpack(&p, &r, &scratch(&p, "download").unwrap()).unwrap_err().contains("another version"));
        fs::remove_file(from.join(SIGNATURE)).unwrap();
        assert!(look(&p).unwrap_err().contains("does not answer"));
        let _ = fs::remove_dir_all(&root);
        p.forget_test();
    }
}
