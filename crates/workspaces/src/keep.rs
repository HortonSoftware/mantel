//! What may be kept of how a program was started. A command line can hold passwords and tokens, so nothing of it is kept but what is
//! understood: documents and folders that are there, and a few switches of browsers. The rest is forgotten at once, and never logged.
use crate::set::{is_path, kind, stem, Kind, What};

/// More than this is no document that somebody opened.
const MOST: usize = 3;

fn plain(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
}

/// `words` with the program in front. `there` says whether a path is a file or folder.
pub fn args(words: &[String], there: &dyn Fn(&str) -> bool) -> Vec<String> {
    let Some((program, words)) = words.split_first() else { return vec![] };
    match kind(program) {
        // Pages are the business of the browser. Which profile it is and which page is an app of its own is not.
        Kind::Browser => words.iter().filter(|w| ["--profile-directory=", "--app-id="].iter().any(|s| w.strip_prefix(s).is_some_and(plain))).cloned().collect(),
        // What runs in a terminal is not run again by itself.
        Kind::Terminal | Kind::Host => vec![],
        Kind::Plain | Kind::Restores => {
            let (mut out, mut behind) = (vec![], false);
            for w in words {
                // What follows a switch belongs to it, and we do not know what it means.
                let was = std::mem::replace(&mut behind, w.starts_with(['-', '/']) && !w.contains(['=', ':']));
                if !was && is_path(w) && out.len() < MOST && there(w) {
                    out.push(w.clone());
                }
            }
            out
        }
    }
}

/// Git Bash writes `MINGW64:/c/Work` into its title, others just the path.
pub fn folder_in(title: &str, there: &dyn Fn(&str) -> bool) -> Option<String> {
    let t = title.trim();
    let t = t.strip_prefix("Administrator: ").unwrap_or(t);
    let path = match t.split_once(":/") {
        Some((shell, rest)) if shell.len() > 1 && shell.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) => {
            let (drive, rest) = rest.split_once('/').unwrap_or((rest, ""));
            if drive.len() != 1 {
                return None;
            }
            format!("{}:\\{}", drive.to_uppercase(), rest.replace('/', "\\"))
        }
        _ => t.into(),
    };
    (is_path(&path) && !path.to_lowercase().ends_with(".exe") && there(&path)).then_some(path)
}

/// How a terminal is opened in a folder. `alias` is `wt.exe`, `there` whether a file is.
pub fn terminal(path: &str, folder: Option<String>, alias: Option<&str>, there: &dyn Fn(&str) -> bool) -> Option<What> {
    let run = |path: &str, args: Vec<String>, folder| Some(What::Program { path: path.into(), args, folder });
    match stem(path).as_str() {
        // A window of its own, whatever its settings say about tabs.
        "windowsterminal" | "wt" => run(alias?, ["-w", "-1"].map(String::from).into_iter().chain(folder.into_iter().flat_map(|f| ["-d".to_string(), f])).collect(), None),
        "mintty" => {
            let bash = format!("{}git-bash.exe", path.to_lowercase().strip_suffix(r"usr\bin\mintty.exe").and_then(|p| path.get(..p.len()))?);
            there(&bash).then_some(())?;
            run(&bash, folder.map(|f| format!("--cd={f}")).into_iter().collect(), None)
        }
        _ => run(path, vec![], folder),
    }
}

/// Windows that nobody would want to find written down.
pub fn private(title: &str) -> bool {
    let t = title.to_lowercase();
    ["inprivate", "(incognito)", "private browsing", "(private)", "private window"].iter().any(|w| t.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(words: &[&str]) -> Vec<String> {
        args(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>(), &|p| p.starts_with(r"C:\Work"))
    }

    #[test]
    fn secrets_in_a_command_line_are_not_kept() {
        assert!(kept(&["boat.exe", "--token=abc", "--password", "secret", "-p", "abc", "/key:abc", "abc", "https://me:secret@example.com/"]).is_empty());
        assert!(kept(&["boat.exe", "--key-file", r"C:\Work\key.pem"]).is_empty(), "alone it would mean something else");
        assert_eq!(kept(&["boat.exe", r"C:\Work\List.txt", "--token", "abc", r"C:\Work\Two.txt"]), [r"C:\Work\List.txt", r"C:\Work\Two.txt"]);
        assert!(kept(&["boat.exe", r"C:\Gone\List.txt", r"\\there\List.txt", "List.txt"]).is_empty());
        assert_eq!(
            kept(&["chrome.exe", "--profile-directory=Profile 1", "--proxy-server=me:secret", "--app-id=abc", "--app-id=a;b", r"C:\Work\a.html"]),
            ["--profile-directory=Profile 1", "--app-id=abc"]
        );
        assert_eq!(
            kept(&["chrome_proxy.exe", "--profile-directory=Default", "--app-id=abc", "--x=y"]),
            ["--profile-directory=Default", "--app-id=abc"],
            "a page that is an app starts through this one"
        );
        assert!(kept(&["cmd.exe", "/c", r"C:\Work\run.bat"]).is_empty() && kept(&["java.exe", "-jar", r"C:\Work\a.jar"]).is_empty());
    }
    #[test]
    fn a_terminal_comes_back_in_its_folder_if_its_title_says_so() {
        let there = |p: &str| p.starts_with(r"C:\Work") || p == r"C:\Git\git-bash.exe";
        for (t, f) in [
            ("MINGW64:/c/Work/Harbour", Some(r"C:\Work\Harbour")),
            (r"Administrator: C:\Work", Some(r"C:\Work")),
            ("Windows PowerShell", None),
            (r"C:\Work\cmd.exe", None),
            ("MINGW64:/etc", None),
            ("http://a", None),
        ] {
            assert_eq!(folder_in(t, &there).as_deref(), f, "{t}");
        }
        let run = |path: &str, args: &[&str], folder: Option<&str>| Some(What::Program { path: path.into(), args: args.iter().map(|a| a.to_string()).collect(), folder: folder.map(Into::into) });
        let f = || Some(r"C:\Work".to_string());
        assert_eq!(terminal(r"C:\Git\usr\bin\mintty.exe", f(), None, &there), run(r"C:\Git\git-bash.exe", &[r"--cd=C:\Work"], None));
        assert_eq!(terminal(r"C:\X\WindowsTerminal.exe", f(), Some("wt.exe"), &there), run("wt.exe", &["-w", "-1", "-d", r"C:\Work"], None));
        assert_eq!(terminal("cmd.exe", f(), None, &there), run("cmd.exe", &[], f().as_deref()));
        assert_eq!(terminal(r"D:\Git\usr\bin\mintty.exe", None, None, &there), None);
    }
}
