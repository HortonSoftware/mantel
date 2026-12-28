use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
/// As far as the size, which is all that is looked at here.
fn png(w: u32, h: u32) -> Vec<u8> {
    [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &w.to_be_bytes(), &h.to_be_bytes(), &[8, 6, 0, 0, 0, 1, 2, 3, 4]].concat()
}
fn answer(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    [format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n{headers}\r\n", body.len()).as_bytes(), body].concat()
}
fn moved(to: &str) -> Vec<u8> {
    answer("302 Found", &format!("Location: {to}\r\nSet-Cookie: seen=1\r\n"), b"")
}

/// A made-up web on 127.0.0.1. It ends with the test program. The log has each request as it came.
struct Web {
    way: Way,
    log: Arc<Mutex<Vec<String>>>,
}
fn web(says: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> Web {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let (seen, says) = (log.clone(), Arc::new(says));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (seen, says) = (seen.clone(), says.clone());
            std::thread::spawn(move || {
                let (mut text, mut part) = (Vec::new(), [0; 4096]);
                while !text.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut part) {
                        Ok(n) if n > 0 => text.extend_from_slice(&part[..n]),
                        _ => return,
                    }
                }
                let text = String::from_utf8_lossy(&text).into_owned();
                let path = text.split(' ').nth(1).unwrap_or_default().to_string();
                seen.lock().unwrap().push(text);
                let _ = stream.write_all(&says(&path));
            });
        }
    });
    let find: Find = Arc::new(|name| match name {
        "inside.example" => vec![[192, 168, 0, 1].into()],
        "both.example" => vec![HERE, [10, 0, 0, 1].into()],
        "nowhere.example" => vec![],
        // Nothing listens at the first.
        "second.example" => vec![[127, 0, 0, 9].into(), HERE],
        _ => vec![HERE],
    });
    Web { way: Way { find, fits: |ip| public(ip) || ip.is_loopback(), port, secure: false, time: TIME }, log }
}
impl Web {
    fn fetch(&self, address: &str) -> Result<Picture, Refused> {
        fetch_by(&self.way, address, &|| false)
    }
    fn asked(&self) -> Vec<String> {
        self.log.lock().unwrap().drain(..).map(|r| r.split(' ').nth(1).unwrap().to_string()).collect()
    }
}

#[test]
fn a_picture_follows_few_redirects_and_only_to_public_names() {
    let web = web(|path| match path {
        "/a/one" => moved("two?x=1#part"),
        "/a/two?x=1" => moved("//other.example/../b/./three"),
        "/b/three" => moved("http://PICTURES.example/logo"),
        "/logo" => answer("200 OK", "Content-Type: text/html\r\n", &png(20, 10)),
        "/four" => moved("/a/one"),
        "/round" => moved("/round"),
        "/inside" => moved("https://inside.example/x"),
        "/both" => moved("https://both.example/x"),
        "/number" => moved("https://127.0.0.1/x"),
        "/port" => moved("https://pictures.example:8443/x"),
        "/file" => moved("file:///C:/x.png"),
        "/me" => moved("https://me@pictures.example/x"),
        "/none" => answer("302 Found", "", b""),
        _ => answer("404 Not Found", "", &png(20, 10)),
    });
    // Three are followed, relative ones too, and what was plain HTTP is asked for with HTTPS.
    assert_eq!(web.fetch("http://pictures.example/a/one"), Ok(Picture { kind: "image/png", bytes: png(20, 10) }));
    assert_eq!(web.asked(), ["/a/one", "/a/two?x=1", "/b/three", "/logo"]);
    assert_eq!(web.fetch("https://pictures.example/four"), Err(Refused::Redirects));
    assert_eq!(web.fetch("https://pictures.example/round"), Err(Refused::Redirects));
    assert_eq!(web.asked().len(), 8);
    for to in ["inside", "both", "number", "port", "file", "me"] {
        assert_eq!(web.fetch(&format!("https://pictures.example/{to}")), Err(Refused::Address), "{to}");
        assert_eq!(web.asked(), [format!("/{to}")]);
    }
    for address in ["https://inside.example/", "https://both.example/", "https://localhost/", "https://printer.local/", "https://192.168.0.1/", "https://[::1]/", "cid:logo", "data:image/png,x", ""] {
        assert_eq!(web.fetch(address), Err(Refused::Address), "{address}");
    }
    assert_eq!(web.fetch("https://nowhere.example/logo"), Err(Refused::Answer));
    assert!(web.asked().is_empty());
    assert_eq!(web.fetch("https://pictures.example/none"), Err(Refused::Answer));
    assert_eq!(web.fetch("https://pictures.example/gone"), Err(Refused::Answer));
}

#[test]
fn a_name_that_changes_in_between_changes_nothing() {
    let mut web = web(|_| answer("200 OK", "", &png(20, 10)));
    let times = Arc::new(AtomicUsize::new(0));
    let count = times.clone();
    web.way.find = Arc::new(move |_| vec![if count.fetch_add(1, Ordering::SeqCst) == 0 { HERE } else { [192, 168, 0, 1].into() }]);
    // No name server knows a name in .example, so WinHTTP cannot have looked for itself.
    assert!(web.fetch("https://pictures.example/logo").is_ok());
    assert_eq!(times.load(Ordering::SeqCst), 1);
    assert_eq!(web.fetch("https://pictures.example/logo"), Err(Refused::Address));
    assert_eq!(web.asked(), ["/logo"]);
}

#[test]
fn the_next_address_is_tried_when_one_does_not_answer() {
    let web = web(|_| answer("200 OK", "", &png(20, 10)));
    assert!(web.fetch("https://second.example/logo").is_ok());
    let [a, b, c, d]: [IpAddr; 4] = ["9.9.9.1", "9.9.9.2", "2600::1", "2600::2"].map(|a| a.parse().unwrap());
    assert_eq!(in_turn(&[a, b, c, d]), [a, c, b]);
    assert_eq!(in_turn(&[c, d]), [c, d]);
    assert!(in_turn(&[]).is_empty());
}

#[test]
fn a_picture_that_is_none_is_refused() {
    let web = web(|path| match path {
        "/page" => answer("200 OK", "Content-Type: image/png\r\n", b"<!DOCTYPE html><p>Hello</p>"),
        "/svg" => answer("200 OK", "Content-Type: image/svg+xml\r\n", b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
        "/empty" => answer("200 OK", "", b""),
        "/cut" => answer("200 OK", "", &png(20, 10)[..20]),
        "/dot" => answer("200 OK", "", &png(1, 1)),
        "/huge" => answer("200 OK", "", &png(40_000, 40_000)),
        // It says how much comes, and one that does not.
        "/long" => b"HTTP/1.1 200 OK\r\nContent-Length: 9000000\r\n\r\n".to_vec(),
        "/longer" => [b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec(), png(20, 10), vec![0; MAX_PAGE_PICTURE]].concat(),
        "/most" => answer("200 OK", "", &[png(20, 10), vec![0; MAX_PAGE_PICTURE - png(20, 10).len()]].concat()),
        "/less" => [b"HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\n".to_vec(), png(20, 10)].concat(),
        "/packed" => answer("200 OK", "Content-Encoding: gzip\r\n", b"\x1f\x8b\x08\0\0\0\0\0\0\x03\x03\0\0\0\0\0\0\0\0\0"),
        _ => b"nonsense\r\n\r\n".to_vec(),
    });
    for (path, why) in [
        ("page", Refused::Kind),
        ("svg", Refused::Kind),
        ("empty", Refused::Kind),
        ("cut", Refused::Kind),
        ("packed", Refused::Kind),
        ("dot", Refused::Size),
        ("huge", Refused::Size),
        ("long", Refused::Size),
        ("longer", Refused::Size),
        ("less", Refused::Answer),
        ("nonsense", Refused::Answer),
    ] {
        assert_eq!(web.fetch(&format!("https://pictures.example/{path}")), Err(why), "{path}");
    }
    assert_eq!(web.fetch("https://pictures.example/most").unwrap().bytes.len(), MAX_PAGE_PICTURE);
}

#[test]
fn no_cookie_or_referrer_goes_with_a_picture() {
    let web = web(|path| match path {
        "/first" => moved("/second"),
        "/second" => answer("401 Unauthorized", "WWW-Authenticate: NTLM\r\nWWW-Authenticate: Negotiate\r\nWWW-Authenticate: Basic realm=\"x\"\r\nSet-Cookie: a=b\r\n", b""),
        _ => answer("200 OK", "", &png(20, 10)),
    });
    assert_eq!(web.fetch("https://pictures.example/first"), Err(Refused::Answer));
    assert!(web.fetch("https://pictures.example/third").is_ok());
    let log = web.log.lock().unwrap();
    // The sign-in was not even begun.
    assert_eq!(log.len(), 3);
    for asked in log.iter() {
        let mut lines: Vec<&str> = asked.trim_end().lines().skip(1).collect();
        lines.sort_unstable();
        let host = format!("Host: pictures.example:{}", web.way.port);
        assert_eq!(lines, ["Accept: image/png,image/jpeg,image/gif,image/webp", "Connection: Close", &host, "User-Agent: Mozilla/5.0"]);
    }
}

#[test]
fn a_slow_picture_is_given_up() {
    let mut web = web(|path| {
        if path == "/silent" {
            std::thread::sleep(Duration::from_secs(5));
        }
        vec![]
    });
    web.way.time = Duration::from_millis(400);
    let from = Instant::now();
    assert_eq!(web.fetch("https://pictures.example/silent"), Err(Refused::Time));
    let fast = web.way.find.clone();
    web.way.find = Arc::new(|_| {
        std::thread::sleep(Duration::from_secs(5));
        vec![HERE]
    });
    assert_eq!(web.fetch("https://pictures.example/name"), Err(Refused::Time));
    web.way.find = fast;
    web.way.time = TIME;
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            stop.store(true, Ordering::Relaxed);
        });
        assert_eq!(fetch_by(&web.way, "https://pictures.example/silent", &|| stop.load(Ordering::Relaxed)), Err(Refused::Time));
    });
    assert!(from.elapsed() < Duration::from_secs(4), "{:?}", from.elapsed());
    // Stopped before it began: nobody is asked.
    web.asked();
    let names = Arc::new(AtomicUsize::new(0));
    let count = names.clone();
    web.way.find = Arc::new(move |_| {
        count.fetch_add(1, Ordering::Relaxed);
        vec![HERE]
    });
    assert_eq!(fetch_by(&web.way, "https://pictures.example/late", &|| true), Err(Refused::Time));
    std::thread::sleep(Duration::from_millis(100));
    assert!(web.asked().is_empty() && names.load(Ordering::Relaxed) == 0, "not even for its name");
}

#[test]
fn only_public_addresses_count_as_the_web() {
    for ip in [
        "1.1.1.1",
        "100.63.255.255",
        "100.128.0.1",
        "172.15.0.1",
        "172.32.0.1",
        "192.0.1.1",
        "198.17.0.1",
        "198.20.0.1",
        "223.255.255.255",
        "2001:4860:4860::8888",
        "2606:4700::1",
        "2a00::1",
        "64:ff9b::101:101",
    ] {
        assert!(public(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "0.0.0.0",
        "0.1.2.3",
        "10.0.0.1",
        "100.64.0.1",
        "100.127.255.255",
        "127.0.0.1",
        "127.8.9.1",
        "169.254.169.254",
        "172.16.0.1",
        "172.31.255.255",
        "192.0.0.1",
        "192.0.2.1",
        "192.88.99.1",
        "192.168.1.1",
        "198.18.0.1",
        "198.19.255.255",
        "198.51.100.1",
        "203.0.113.1",
        "224.0.0.251",
        "239.255.255.250",
        "240.0.0.1",
        "255.255.255.255",
        // The same in version 6, and what holds one of version 4.
        "::",
        "::1",
        "::127.0.0.1",
        "::ffff:127.0.0.1",
        "::ffff:192.168.1.1",
        "::ffff:1.1.1.1",
        "::ffff:0:1.1.1.1",
        "64:ff9b::c0a8:101",
        "64:ff9b::7f00:1",
        "64:ff9b:1::101:101",
        "2002:c0a8:101::1",
        "2001::1",
        "2001:1ff::1",
        "2001:db8::1",
        "3fff::1",
        "fe80::1",
        "fec0::1",
        "fc00::1",
        "fd12:3456::1",
        "ff02::1",
        "100::1",
        "4000::1",
    ] {
        assert!(!public(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn addresses_and_where_they_lead() {
    let read = |a: &str| Place::read(a).map(|p| format!("{}{}", p.host, p.path));
    assert_eq!(read("HTTP://Pictures.Example").as_deref(), Some("pictures.example/"));
    assert_eq!(read("https://pictures.example?a=1#b").as_deref(), Some("pictures.example/?a=1"));
    assert_eq!(read("https://pictures.example/a/../c%20d?u=https://x.example/").as_deref(), Some("pictures.example/c%20d?u=https://x.example/"));
    for bad in [
        "https://",
        "https:///x",
        "https://pictures/x",
        "https://pictures.example./x",
        "https://pictures.example:443/x",
        "https://a@pictures.example/",
        "https://pictures.example/\r\nX: y",
        "https://pictures.example\\@inside.example/",
        "https://0x7f.1/",
        "https://2130706433/",
        "https://\u{ff50}ictures.example/",
        " https://pictures.example/",
    ] {
        assert_eq!(read(bad), None, "{bad:?}");
    }
    let at = Place::read("https://pictures.example/a/b?c").unwrap();
    for (to, there) in [
        ("d", "pictures.example/a/d"),
        ("../d", "pictures.example/d"),
        ("../../../d", "pictures.example/d"),
        ("./", "pictures.example/a/"),
        ("..", "pictures.example/"),
        ("/d/../e/.?f=../g", "pictures.example/e/?f=../g"),
        ("?d", "pictures.example/a/b?d"),
        ("#d", "pictures.example/a/b?c"),
        ("", "pictures.example/a/b?c"),
        (" //other.example ", "other.example/"),
        ("d?at=12:30", "pictures.example/a/d?at=12:30"),
    ] {
        assert_eq!(at.join(to).map(|p| format!("{}{}", p.host, p.path)).as_deref(), Some(there), "{to:?}");
    }
    for bad in ["ftp://other.example/", "javascript:x", "https:/x", "https:x", "//inside", "//127.0.0.1/", "d e", "\u{e4}", "/\u{0}"] {
        assert_eq!(at.join(bad), None, "{bad:?}");
    }
}

/// One of each kind, 300 by 200, with what can stand in front of the size.
fn samples() -> Vec<(&'static str, Vec<u8>)> {
    let jpeg = [
        b"\xff\xd8\xff\xe0\0\x04JF".as_slice(),
        // A small copy inside, with a size of its own.
        b"\xff\xe1\0\x0d\xff\xd8\xff\xc0\0\x0b\x08\0\x01\0\x01",
        b"\xff\xff\xff\xc4\0\x03\0junk\xff\0\xff\xd0",
        b"\xff\xc2\0\x0b\x08\0\xc8\x01\x2c\x01\x01\x11\0\xff\xda",
    ]
    .concat();
    // Two colours, a word, and a picture that is larger than the screen.
    let gif = [b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff".as_slice(), b"!\xf9\x04\0\0\0\0\0", b",\x2c\0\x14\0\0\x01\xb4\0\x81\0\0\0\0\0\0\0\0\0\0\0\0\x02\x02\x4c\x01\0;"].concat();
    let webp = |rest: &[u8]| [b"RIFF\x40\0\0\0WEBP".as_slice(), rest].concat();
    let bits = (299u32 | 199 << 14).to_le_bytes();
    vec![
        ("image/png", png(300, 200)),
        ("image/jpeg", jpeg),
        ("image/gif", gif),
        ("image/webp", webp(b"VP8X\x0a\0\0\0\0\0\0\0\x2b\x01\0\xc7\0\0")),
        ("image/webp", webp(b"VP8 \x20\0\0\0\x10\0\0\x9d\x01\x2a\x2c\x41\xc8\0")),
        ("image/webp", webp(&[b"VP8L\x20\0\0\0\x2f".as_slice(), &bits].concat())),
    ]
}

#[test]
fn the_size_is_read_from_the_header() {
    for (n, (what, bytes)) in samples().into_iter().enumerate() {
        assert_eq!((kind(&bytes), size(&bytes)), (Some(what), Some((300, 200))), "{n}");
        assert_eq!(check(bytes.clone()).unwrap(), Picture { kind: what, bytes });
    }
    let says = |w, h| check(png(w, h)).map(|_| ());
    assert_eq!([says(3, 3), says(1, 2), says(8000, 5001), says(u32::MAX, u32::MAX)], [Err(Refused::Size); 4]);
    assert_eq!([says(0, 9), says(9, 0)], [Err(Refused::Kind); 2]);
    assert_eq!([says(4, 1), says(1, 600), says(8000, 5000)], [Ok(()); 3]);
}

#[test]
fn odd_and_cut_off_pictures_break_nothing() {
    for (what, whole) in samples() {
        for n in 0..whole.len() {
            // Cut off anywhere: a size that is said is never more than the whole one says.
            if let Some((w, h)) = size(&whole[..n]) {
                assert!(w <= 300 && h <= 200, "{what} {n}");
            }
            // Every byte with other values in its place.
            for b in [0, 1, 0x7f, 0x80, 0xff] {
                let mut odd = whole.clone();
                odd[n] = b;
                let _ = check(odd);
            }
        }
        // Any noise after the first bytes, always the same one.
        let mut seed = 7u32;
        for round in 0..2000 {
            let mut noise = whole[..FIRST.min(4 + round % 9)].to_vec();
            noise.extend((0..200).map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            }));
            let _ = check(noise);
        }
    }
    // Long runs without an end.
    assert_eq!(size(&vec![0xff; 100_000]), None);
    assert_eq!(size(&[b"\xff\xd8\xff".as_slice(), &[0; 100_000]].concat()), None);
    assert_eq!(size(&[b"GIF89a\x05\0\x05\0\0\0\0".as_slice(), &b"!\0\0".repeat(50_000)].concat()), Some((5, 5)));
    for text in ["", "GIF", "GIF88a", "BM", "\0\0\0 ftypavif", "<svg", "%PDF-1.7", "RIFF1234WAVE"] {
        assert_eq!(kind(text.as_bytes()), None, "{text}");
    }
}

/// Needs the `openssl` that comes with Git. Its server shows a certificate that says where its issuer is: here.
#[test]
#[ignore]
fn a_certificate_sends_windows_nowhere() {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    let issuer = web(|_| answer("404 Not Found", "", b""));
    let folder = std::env::temp_dir().join(format!("mantel-pictures-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let here = issuer.way.port;
    std::fs::write(folder.join("ext"), format!("subjectAltName=DNS:pictures.example\nauthorityInfoAccess=caIssuers;URI:http://127.0.0.1:{here}/{}.cer\n", std::process::id())).unwrap();
    std::fs::write(folder.join("none"), "").unwrap();
    let openssl = |line: &str| {
        let mut c = Command::new("C:/Program Files/Git/usr/bin/openssl.exe");
        // No window.
        c.args(line.split(' ')).current_dir(&folder).env("OPENSSL_CONF", "none").creation_flags(0x0800_0000).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        c
    };
    for line in [
        "req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -subj /CN=Made-up -days 9",
        "req -newkey rsa:2048 -nodes -keyout leaf.key -out leaf.csr -subj /CN=pictures.example",
        "x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out leaf.pem -days 9 -extfile ext",
    ] {
        assert!(openssl(line).status().unwrap().success(), "{line}");
    }
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut server = openssl(&format!("s_server -accept 127.0.0.1:{port} -cert leaf.pem -key leaf.key -quiet")).spawn().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let running = server.try_wait().unwrap().is_none();
    let said = fetch_by(&Way { port, secure: true, ..web(|_| vec![]).way }, "https://pictures.example/logo", &|| false);
    std::thread::sleep(Duration::from_millis(500));
    let _ = server.kill();
    let _ = server.wait();
    let _ = std::fs::remove_dir_all(&folder);
    assert!(running);
    assert_eq!(said, Err(Refused::Answer));
    assert_eq!(issuer.asked(), [""; 0]);
}

/// Asks the real web, so it is run by hand.
#[test]
#[ignore]
fn a_real_picture_comes_with_the_certificate_of_its_name() {
    let logo = "http://www.google.com/images/branding/googlelogo/1x/googlelogo_color_272x92dp.png";
    let picture = fetch(logo, &|| false).unwrap();
    assert_eq!((picture.kind, size(&picture.bytes)), ("image/png", Some((272, 92))));
    // The same name at somebody else's address.
    let wrong = Way { find: Arc::new(|_| look_up("github.com")), fits: public, port: 443, secure: true, time: TIME };
    assert_eq!(fetch_by(&wrong, logo, &|| false), Err(Refused::Answer));
}
