//! How the module that arranges windows had each screen: with its layout, or in the rows and columns that the person has made. It is kept as
//! that module says it. The windows in it are numbers of then, and [`crate::set::Item::tile`] says which item each of them was.
use crate::geom::{pair, Screen};
use mantel_protocol::{json, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tiles {
    /// Which of the screens of the set.
    pub screen: usize,
    pub how: Value,
}
/// An item with its window of now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub tile: Option<isize>,
    pub window: isize,
    pub screen: usize,
    pub hidden: bool,
}

/// What that module calls the screens that lie here.
fn name<'a>(state: &'a Value, s: &Screen) -> Option<(&'a String, &'a Value)> {
    let a = json!([s.area.x, s.area.y, s.area.w, s.area.h]);
    state["screens"].as_object()?.iter().find(|(_, v)| v["area"] == a)
}
/// Out of what it answers to `state`: the screens on which windows are arranged.
pub fn tiles(state: &Value, screens: &[Screen]) -> Vec<Tiles> {
    let one = |(screen, s): (usize, &Screen)| {
        let (_, v) = name(state, s).filter(|(_, v)| v["on"] == true)?;
        let how = ["layout", "windows", "sizes", "tree"].into_iter().filter_map(|k| Some((k.to_string(), v.get(k)?.clone()))).collect();
        Some(Tiles { screen, how: Value::Object(how) })
    };
    screens.iter().enumerate().filter_map(one).collect()
}
/// The same tree with other numbers, without the windows that are not there.
fn renamed(t: &Value, to: &dyn Fn(isize) -> Option<isize>) -> Option<Value> {
    if let Some(id) = t.as_i64() {
        return to(id as isize).map(|w| json!(w));
    }
    let parts: Vec<Value> = t["parts"].as_array()?.iter().filter_map(|p| Some(json!([p[0], renamed(&p[1], to)?]))).collect();
    Some(json!({ "across": t["across"], "parts": parts }))
}
fn has(t: &Value, w: isize) -> bool {
    t.as_i64() == Some(w as i64) || t["parts"].as_array().is_some_and(|all| all.iter().any(|p| has(&p[1], w)))
}
/// What has to be asked of that module with `set`, so that the screens of now are arranged as those of then. `state` is how it is now.
pub fn asks(all: &[Tiles], then: &[Screen], now: &[Screen], state: &Value, placed: &[Placed]) -> Vec<Value> {
    let (to, mut used) = (pair(then, now), vec![]);
    let window = |id: isize| placed.iter().find(|p| p.tile == Some(id)).map(|p| p.window);
    let mut out = vec![];
    for t in all {
        // Two screens of then may have become one. The first counts.
        let Some((at, s)) = to.get(t.screen).and_then(|at| Some((*at, now.get(*at)?))).filter(|(at, _)| !used.contains(at)) else { continue };
        let Some((name, _)) = name(state, s) else { continue };
        let windows: Vec<isize> = t.how["windows"].as_array().into_iter().flatten().filter_map(|v| window(v.as_i64()? as isize)).collect();
        let tree = t.how.get("tree").and_then(|t| renamed(t, &window));
        let mut ask = json!({ "screen": name, "on": true, "layout": t.how["layout"], "windows": windows, "sizes": t.how["sizes"] });
        let within = |w: isize| windows.contains(&w) || tree.as_ref().is_some_and(|t| has(t, w));
        ask["floats"] = placed.iter().filter(|p| p.screen == t.screen && !p.hidden && !within(p.window)).map(|p| p.window).collect();
        if let Some(tree) = tree {
            ask["tree"] = tree;
        }
        if windows.is_empty() {
            continue;
        }
        used.push(at);
        out.push(ask);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::tests::three;

    fn state(names: [&str; 3]) -> Value {
        let tree = json!({ "across": true, "parts": [[1.0, 11], [2.0, { "across": false, "parts": [[1.0, 12], [1.0, 13]] }]] });
        json!({ "held": false, "screens": {
            names[0]: { "on": false, "layout": "columns", "area": [-1920, 0, 1920, 1080], "windows": [], "sizes": {} },
            names[1]: { "on": true, "layout": "hand", "area": [0, 0, 2560, 1440], "windows": [11, 12], "sizes": {}, "tree": tree },
            names[2]: { "on": true, "layout": "main", "area": [2560, 0, 1920, 1080], "windows": [14], "sizes": { "main/2": [0.7, 0.3] } }
        } })
    }
    #[test]
    fn a_stack_is_the_same_with_the_windows_of_now() {
        let all = tiles(&state(["A", "B", "C"]), &three());
        assert_eq!(all.iter().map(|t| t.screen).collect::<Vec<_>>(), [1, 2]);
        let p = |tile: isize, window, screen| Placed { tile: Some(tile), window, screen, hidden: tile == 13 };
        // 15 floated, and 14 did not come. The screens are called something else now.
        let placed = [p(11, 21, 1), p(12, 22, 1), p(13, 23, 1), p(15, 25, 1)];
        let asks = |placed: &[Placed]| asks(&all, &three(), &three(), &state(["X", "Y", "Z"]), placed);
        let tree = json!({ "across": true, "parts": [[1.0, 21], [2.0, { "across": false, "parts": [[1.0, 22], [1.0, 23]] }]] });
        assert_eq!(asks(&placed), [json!({ "screen": "Y", "on": true, "layout": "hand", "windows": [21, 22], "sizes": {}, "tree": tree, "floats": [25] })]);
        let less = &asks(&placed[..2])[0];
        assert_eq!((&less["tree"]["parts"][1][1]["parts"], &less["floats"]), (&json!([[1.0, 22]]), &json!([])));
        // Nothing of it is there, or nobody arranges windows any more.
        assert!(asks(&[]).is_empty() && super::asks(&all, &three(), &three(), &Value::Null, &placed).is_empty());
        assert!(tiles(&Value::Null, &three()).is_empty());
    }
}
