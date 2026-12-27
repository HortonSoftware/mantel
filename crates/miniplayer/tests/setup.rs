//! The set-up and what comes after it, with a real browser that nobody sees; see `browser.rs` for how.
//!
//! MANTEL_TEST_CHROME=<chrome.exe of Chrome for Testing> cargo test -p mantel-miniplayer --test setup -- --ignored
#[allow(dead_code)]
mod lab;

use lab::*;
use mantel_browser::lab::{extension, prepare, Browser};
use mantel_browser::native;
use mantel_miniplayer::HOST;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

/// A silent browser says of no tab that it is heard.
const HEARD: (&str, &str, &str) = ("back.js", "const heard = tab => tab.audible;", "const heard = tab => tab.status === 'complete' || tab.audible;");
const TOOLBAR: &str = "document.querySelector('extensions-manager').shadowRoot.querySelector('extensions-toolbar').shadowRoot";
const OURS: &str = "chrome.developerPrivate.getExtensionsInfo({ includeDisabled: true }).then(a => a.filter(e => e.name.includes('Mantel')).map(e => [e.version, e.state]))";

fn settle(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
/// What an update and every start of a trial do: the folder goes, and another one stands in its place.
fn replace(folder: &Path) {
    std::fs::remove_dir_all(folder.join("extension")).unwrap();
    extension(folder, &[HEARD]);
}

#[test]
#[ignore = "needs Chrome for Testing"]
fn the_set_up_ends_by_itself_and_outlives_an_update() {
    if !hidden("the_set_up_ends_by_itself_and_outlives_an_update") {
        return;
    }
    let folder = std::env::temp_dir().join(format!("mantel-mini-setup-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(include_str!("../../browser/extension/manifest.json")).unwrap();
    let now = manifest["version"].as_str().unwrap();
    let old = ("manifest.json", format!("\"version\": \"{now}\""), "\"version\": \"0.1.0\"");
    extension(&folder, &[HEARD, (old.0, &old.1, old.2)]);
    prepare(&folder, false);
    let site = serve(&folder, Default::default());
    let mut b = Browser::open(&folder, false);
    b.target("page", "about:blank");

    // The video plays already, and there is no extension yet.
    b.call("Target.createTarget", None, json!({ "url": format!("{site}/play.html") }));
    let page = b.target("page", "/play.html");
    settle(1000);
    let born = b.eval(&page, "born");
    let core = Core::start(&folder);
    wait("the set-up is offered", || core.items()["setup"]["setup"] == json!(true));

    // The person does the three steps.
    b.call("Target.createTarget", None, json!({ "url": "chrome://extensions" }));
    let manager = b.target("page", "chrome://extensions");
    settle(1000);
    b.eval(&manager, &format!("{TOOLBAR}.querySelector('#devMode').click()"));
    settle(500);
    b.load(&folder);
    wait("the module notices, and has the video", || core.items()["video"]["title"] == "Mini player");
    assert_eq!(b.eval(&page, "born"), born, "the page was not loaded again");
    settle(500);
    b.shot(&manager, "miniplayer-extensions-page");
    assert_eq!(b.eval(&manager, OURS), json!([["0.1.0", "ENABLED"]]));

    // An update while the browser is open: the module starts again, and the extension sees that its folder is newer.
    core.kill();
    replace(&folder);
    let core = Core::start(&folder);
    let worker = b.target("service_worker", "/back.js");
    b.eval(&worker, "new Promise(r => setTimeout(() => { connect(); r(); }, 500))");
    settle(3000);
    assert_eq!(b.eval(&manager, OURS), json!([[now, "ENABLED"]]), "the new one runs");
    wait("the video is there again", || core.items()["video"]["title"] == "Mini player");
    assert_eq!(core.toggle(), json!("ok"));
    settle(800);
    assert_eq!(core.toggle(), json!("ok"));
    settle(800);
    assert_eq!(b.eval(&page, "born"), born);

    // Without developer mode Chrome keeps it, or not; the set-up says to leave it on.
    b.eval(&manager, &format!("{TOOLBAR}.querySelector('#devMode').click()"));
    settle(1000);
    println!("without developer mode: {}", b.eval(&manager, OURS));
    b.eval(&manager, &format!("{TOOLBAR}.querySelector('#devMode').click()"));
    settle(1000);

    // The browser is closed, the folder replaced, and the browser started again.
    b.quit();
    replace(&folder);
    let mut b = Browser::open(&folder, false);
    b.target("page", "about:blank");
    b.target("service_worker", "/back.js");
    b.call("Target.createTarget", None, json!({ "url": format!("{site}/play.html") }));
    wait("it is still there after a restart", || core.items()["video"]["title"] == "Mini player");

    core.kill();
    b.quit();
    native::unregister(&HOST, &folder);
    for _ in 0..40 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        settle(50);
    }
}
