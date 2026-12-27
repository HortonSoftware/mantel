//! What a window remembers for the next one: list or grid, the order, hidden files, and how large it was.
use crate::seen::{By, Order};
use serde_json::{json, Value};
use std::path::Path;

pub const SIZE: (f32, f32) = (1040.0, 680.0);
pub const LEAST: (f32, f32) = (420.0, 320.0);
const BY: [(&str, By); 4] = [("name", By::Name), ("changed", By::Changed), ("kind", By::Kind), ("size", By::Size)];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kept {
    pub grid: bool,
    pub order: Order,
    pub size: (f32, f32),
}
impl Default for Kept {
    fn default() -> Self {
        Kept { grid: false, order: Order::default(), size: SIZE }
    }
}
impl Kept {
    /// What cannot be read is as if it had never been chosen.
    pub fn of(v: &Value) -> Kept {
        let mut k = Kept::default();
        k.grid = v["view"] == "grid";
        k.order.by = BY.iter().find(|b| v["by"] == b.0).map_or(By::Name, |b| b.1);
        k.order.down = v["down"] == true;
        k.order.hidden = v["hidden"] == true;
        // A screen that is no more may have been larger; Windows keeps the window on what there is.
        let side = |name: &str, least: f32, or: f32| v[name].as_f64().map(|n| n as f32).filter(|n| n.is_finite()).map_or(or, |n| n.clamp(least, 8000.0));
        k.size = (side("width", LEAST.0, SIZE.0), side("height", LEAST.1, SIZE.1));
        k
    }
    pub fn value(&self) -> Value {
        let by = BY.iter().find(|b| b.1 == self.order.by).map_or("name", |b| b.0);
        json!({
            "view": if self.grid { "grid" } else { "list" }, "by": by, "down": self.order.down, "hidden": self.order.hidden,
            "width": self.size.0.round(), "height": self.size.1.round(),
        })
    }
    pub fn read(from: &Path) -> Kept {
        std::fs::read(from).ok().and_then(|b| serde_json::from_slice(&b).ok()).map_or_else(Kept::default, |v| Kept::of(&v))
    }
    /// Beside it first, so that it is never half there.
    pub fn write(&self, to: &Path) -> std::io::Result<()> {
        let new = to.with_extension("new");
        std::fs::write(&new, self.value().to_string())?;
        std::fs::rename(&new, to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_chosen_is_there_again() {
        let k = Kept { grid: true, order: Order { by: By::Size, down: true, hidden: true }, size: (900.0, 500.0) };
        assert_eq!(Kept::of(&k.value()), k);
        for odd in [json!(null), json!([]), json!({ "view": 3, "by": "colour", "down": "yes", "width": "wide", "height": null })] {
            assert_eq!(Kept::of(&odd), Kept::default());
        }
        assert_eq!(Kept::of(&json!({ "width": -4, "height": 1e30 })).size, (LEAST.0, 8000.0));
    }
    #[test]
    fn it_lies_in_the_folder_of_the_module() {
        let folder = std::env::temp_dir().join(format!("mantel-files-keep-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let to = folder.join("window.json");
        assert_eq!(Kept::read(&to), Kept::default());
        let k = Kept { grid: true, ..Kept::default() };
        k.write(&to).unwrap();
        k.write(&to).unwrap();
        assert_eq!(Kept::read(&to), k);
        std::fs::write(&to, "{\"view\":").unwrap();
        assert_eq!(Kept::read(&to), Kept::default());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
