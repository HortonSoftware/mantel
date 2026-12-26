//! What Core itself offers: its topics and commands, and the names everybody shares.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Where calls for Core itself go.
pub const CORE: &str = "core";
/// Ids no module may have.
pub const TAKEN: [&str; 4] = [CORE, "bar", "tool", "mantel"];

/// Topic: a [`Modules`]. All that are installed, also those that are off.
pub const MODULES: &str = "core/modules";
/// Topic: a [`crate::Look`], or an empty object while no bar has said it.
pub const LOOK: &str = "core/look";
/// The event with everything a module shows in the bar: an [`crate::item::Items`]. It has to be in the manifest like any other.
pub const ITEMS: &str = "items";

/// Command: a [`ModuleInput`]. Also gives one that is held another try.
pub const MODULE_ON: &str = "module.on";
/// Command: a [`ModuleInput`]. Answers once the process has ended.
pub const MODULE_OFF: &str = "module.off";
/// Command: a [`ModuleInput`]. Answers with the [`crate::Manifest`].
pub const MODULE_MANIFEST: &str = "module.manifest";
/// Command: a [`SettingInput`].
pub const SETTINGS_SET: &str = "settings.set";
/// Command without input. Looks for modules that came or went; those that run are left alone. Answers with [`Modules`].
pub const MODULES_SCAN: &str = "modules.scan";
/// Command: a [`crate::Look`]. Only from the bar: when it connects and whenever something of it is different.
pub const LOOK_SET: &str = "look.set";
/// Command without input. Ends all modules, answers, and then Core ends.
pub const QUIT: &str = "quit";

/// "capture/items": an event of a module, as others name it.
pub fn topic(module: &str, event: &str) -> String {
    format!("{module}/{event}")
}

/// The other way round.
pub fn split_topic(topic: &str) -> Option<(&str, &str)> {
    topic.split_once('/').filter(|(m, e)| !m.is_empty() && !e.is_empty())
}

/// Topic with all settings of a module, those at their default included: an object of key and value.
pub fn settings_topic(module: &str) -> String {
    format!("{CORE}/settings.{module}")
}

pub type Modules = BTreeMap<String, ModuleStatus>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModuleStatus {
    pub state: ModuleState,
    pub name: String,
    pub version: String,
    /// For people: why it failed or is held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleState {
    /// Only once the process has ended.
    Off,
    /// The process runs, its hello has not come yet.
    Starting,
    On,
    Updating,
    /// Asked to end, still running.
    Stopping,
    /// Ended by itself; Core tries again.
    Failed,
    /// Failed three times in quick succession. Core waits for [`MODULE_ON`].
    Held,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModuleInput {
    pub module: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingInput {
    pub module: String,
    pub key: String,
    /// Null goes back to the default.
    #[serde(default)]
    pub value: Value,
}

/// What the command that a manifest marks with `search` gets. It answers with an [`crate::item::Results`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchInput {
    pub query: String,
}
