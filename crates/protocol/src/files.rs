//! How a module that makes files offers them to others. Each owns its files and its list; whoever shows them asks for no more than this.
//!
//! The module has the event [`FILES`] with a [`Files`], the command [`LIST`], and the commands [`SHOW`], [`COPY`] and [`DELETE`], each
//! with an [`OfFile`]. Deleting is `destructive`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Component, Path, Prefix};

/// The event of the module, a [`Files`].
pub const FILES: &str = "files";
/// Command: a [`ListInput`]. Answers with a [`Files`] without a count.
pub const LIST: &str = "files.list";
/// Command: an [`OfFile`]. Shows it in its folder.
pub const SHOW: &str = "show";
/// Command: an [`OfFile`]. Puts it on the clipboard.
pub const COPY: &str = "copy";
/// Command: an [`OfFile`].
pub const DELETE: &str = "delete";
/// How many a topic has at most. More of them would go out again with every new one.
pub const LATEST: usize = 200;
/// How many can be asked for at once, so that the answer fits on a line even with long paths.
pub const PAGE: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Picture,
    Video,
    /// From a newer version.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct File {
    /// Given once by the module, and never to another file.
    pub id: u64,
    pub kind: FileKind,
    /// All of it, with the drive.
    pub path: String,
    /// A small picture of it, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    /// For people, so without the ending.
    pub name: String,
    /// When it was made, in milliseconds since 1970, UTC.
    pub time: u64,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    /// How long a video is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}

/// Newest first. With the same time, the higher id is the newer one.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Files {
    pub files: Vec<File>,
    /// In the topic: how many there are in all, so that others see when an older one has gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
}
impl Files {
    /// What another program says. An entry that cannot be read is left out, and the others stay. A module that is off has none.
    pub fn read(data: &Value) -> Files {
        let all = data["files"].as_array().map(Vec::as_slice).unwrap_or_default();
        Files { files: all.iter().filter_map(|f| File::deserialize(f).ok()).collect(), count: data["count"].as_u64() }
    }
}

/// Whether a path begins with a drive. One into the network would make Windows sign in at whatever computer it names.
pub fn on_drive(path: &Path) -> bool {
    matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))) && path.is_absolute()
}

/// What makes one newer than the other.
pub fn newer(f: &File) -> (u64, u64) {
    (f.time, f.id)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListInput {
    /// An id: only what is older than this one. It fails with `gone` if there is no such file any more. Without it from the newest on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// From 1 to [`PAGE`]. Fewer in the answer mean that there are no more.
    pub limit: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OfFile {
    pub id: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn files_are_read_as_documented_and_strange_ones_left_out() {
        let docs = include_str!("../../../docs/PROTOCOL.md");
        let sample = docs.split("```json files").nth(1).and_then(|s| s.split("```").next()).expect("the document has an example");
        let v: Value = serde_json::from_str(sample).unwrap();
        let f = Files::read(&v);
        assert_eq!((f.files.len(), f.count), (2, Some(214)));
        assert_eq!((f.files[0].kind, f.files[0].seconds, f.files[1].kind), (FileKind::Video, Some(83.5), FileKind::Picture));
        assert_eq!(serde_json::to_value(&f).unwrap(), v, "and written the same");
        let mut odd = v.clone();
        odd["files"][0]["kind"] = json!("hologram");
        odd["files"][1] = json!({ "id": "one" });
        assert_eq!(Files::read(&odd).files.iter().map(|f| f.kind).collect::<Vec<_>>(), [FileKind::Unknown]);
        assert_eq!(Files::read(&json!({})), Files::default());
        let on = |p: &str| on_drive(Path::new(p));
        assert!(on(r"C:\a.png") && !on(r"\\host\share\a.png") && !on("a.png") && !on("C:a.png") && !on(""));
    }
}
