//! A page of HTML from a module, such as a mail as its sender made it: everything about it that needs no browser. Nothing a module or a
//! page says is believed. `smooth-platform`'s `webview` shows it.
use crate::{rect, Rect};
use mantel_protocol::item::{host, MAX_LINK};
use mantel_protocol::page::{PagePicture, PageText, MAX_PAGE_PICTURE, MAX_PAGE_PICTURES};
pub use mantel_protocol::page::{MAX_PAGE, MAX_PAGE_TAGS};
use mantel_protocol::site::{fools, site};
use serde::Deserialize;

/// Where a page of ours lives, with its number behind it. `.invalid` is a name that never leads anywhere.
pub const SITE: &str = "https://mail.invalid/";
/// Dots of a view from its top to its end. Windows draws no larger surface than 16,384, and what is below it stays blank.
pub const MAX_HIGH: i32 = 16_000;
/// Dots of one picture. They take four bytes each in memory, however small the file is. A photo of a phone has 12 to 50 million.
pub const MAX_DOTS: u64 = 50_000_000;
/// The same for a whole page.
pub const MAX_DOTS_OF_A_PAGE: u64 = 100_000_000;
/// Pictures a page may ask for.
pub const MAX_ASKS: u32 = 200;
/// Smaller than this and nobody can read it. What does not fit then is cut at the right.
const MIN_ZOOM: f64 = 0.6;
/// The page is measured in a view this high, in units. A part that is as high as its window would otherwise grow with it.
pub const LOW: f32 = 600.0;
const MAX_LINKS: usize = 200;
const MAX_SPOTS: usize = 20;
const MAX_WORDS: usize = 200;
/// A page of [`MAX_PAGE`] comes in two or three.
const MAX_PIECES: u32 = 64;

/// The headers of the page. A second wall behind the bar, which refuses every request anyway: no script, nothing from elsewhere. With `web` it
/// may ask for pictures from the web. The browser never fetches one: the bar is asked, and has them from the module.
pub fn headers(web: bool) -> String {
    format!(
        "Content-Type: text/html; charset=utf-8\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'none'; img-src cid: {}{}; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'; frame-src 'none'; sandbox\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-DNS-Prefetch-Control: off\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Cache-Control: no-store",
        SITE.trim_end_matches('/'),
        if web { " http: https:" } else { "" }
    )
}

/// Whether the page may ask the bar for this picture. What it is then worth is up to whoever has the pictures.
pub fn may_ask(name: &str, web: bool) -> bool {
    if name.len() > MAX_LINK {
        return false;
    }
    match name.strip_prefix(SITE) {
        Some(p) => !p.starts_with("favicon"),
        // A browser leaves these as they are behind the name, where the rule for links has none.
        None => name.starts_with("cid:") || web && host(&name.replace(['^', '`', '{', '|', '}', '\\'], "_")).is_some_and(|h| !ours(h)),
    }
}
fn ours(host: &str) -> bool {
    SITE.ends_with(&format!("/{host}/"))
}

/// Whether the browser may be given it at all.
pub fn fits(html: &str) -> bool {
    html.len() <= MAX_PAGE && html.bytes().filter(|b| *b == b'<').count() <= MAX_PAGE_TAGS
}

/// Tags that stand alone, and what takes their place: it stands alone as well, may be in the head, and does nothing.
const ALONE: [&str; 5] = ["link", "base", "meta", "embed", "frame"];
const NOTHING: &str = "basefont";
/// Tags with something in them. With another name they show that, as an old browser would.
const AROUND: [&str; 11] = ["iframe", "frameset", "object", "applet", "portal", "fencedframe", "controlledframe", "webview", "video", "audio", "marquee"];

/// The page without the tags that load something, lead away or move. They are renamed wherever they stand, also in comments and attributes:
/// whoever looks for the real ones has to read HTML exactly as the browser does, and one mistake is a hole. `<` in the text of a page is
/// written `&lt;`, so nothing that can be read changes.
pub fn harmless(html: &str) -> String {
    let mut out = String::with_capacity(html.len() + html.len() / 16);
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        let (before, tag) = rest.split_at(at + 1);
        out.push_str(before);
        let name_at = tag.starts_with('/') as usize;
        let name = &tag[name_at..];
        let name = &name[..name.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(name.len())];
        let ends = tag[name_at + name.len()..].chars().next().is_none_or(|c| c.is_ascii_whitespace() || matches!(c, '/' | '>'));
        let is = |all: &[&str]| ends && all.iter().any(|n| n.eq_ignore_ascii_case(name));
        out.push_str(&tag[..name_at]);
        if is(&ALONE) {
            out.push_str(NOTHING);
        } else {
            if is(&AROUND) {
                out.push_str("x-");
            }
            out.push_str(name);
        }
        rest = &tag[name_at + name.len()..];
    }
    out.push_str(rest);
    out
}

/// What comes after a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// Ask for the next one from here.
    From(u64),
    Whole,
    /// Too much, or it does not go on. The page, or the picture, has failed.
    Bad,
}
#[derive(Default)]
struct Way {
    from: u64,
    pieces: u32,
}
impl Way {
    fn then(&mut self, next: Option<u64>, grew: bool) -> Then {
        self.pieces += 1;
        match next {
            None => Then::Whole,
            Some(n) if n > self.from && grew && self.pieces < MAX_PIECES => {
                self.from = n;
                Then::From(n)
            }
            Some(_) => Then::Bad,
        }
    }
}

/// The page as it comes in.
#[derive(Default)]
pub struct Pieces {
    pub html: String,
    way: Way,
}
impl Pieces {
    pub fn add(&mut self, piece: PageText) -> Then {
        if self.html.len() + piece.html.len() > MAX_PAGE {
            return Then::Bad;
        }
        self.html.push_str(&piece.html);
        self.way.then(piece.next, !piece.html.is_empty())
    }
}
/// A picture as it comes in.
#[derive(Default)]
pub struct PicturePieces {
    pub bytes: Vec<u8>,
    way: Way,
}
impl PicturePieces {
    pub fn add(&mut self, piece: PagePicture) -> Then {
        if self.bytes.len() + piece.data.len() / 4 * 3 > MAX_PAGE_PICTURE + 3 {
            return Then::Bad;
        }
        let was = self.bytes.len();
        if unbase64(&piece.data, &mut self.bytes).is_none() || self.bytes.len() > MAX_PAGE_PICTURE {
            return Then::Bad;
        }
        self.way.then(piece.next, self.bytes.len() > was)
    }
}
/// Every piece is whole by itself, with or without `=` at its end.
fn unbase64(text: &str, out: &mut Vec<u8>) -> Option<()> {
    let text = text.trim_end_matches('=').as_bytes();
    if text.len() % 4 == 1 {
        return None;
    }
    for four in text.chunks(4) {
        let mut v = 0u32;
        for c in four {
            let n = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            v = v << 6 | n as u32;
        }
        v <<= 6 * (4 - four.len());
        out.extend_from_slice(&v.to_be_bytes()[1..four.len()]);
    }
    Some(())
}

/// What the pictures of a page have used up.
#[derive(Default)]
pub struct Album {
    bytes: usize,
    dots: u64,
}
impl Album {
    /// The kind of a picture for the browser, if it is one and there is still room for it. Its bytes tell, never a name. No SVG: that is a
    /// page of its own.
    pub fn add(&mut self, bytes: &[u8]) -> Option<&'static str> {
        let (kind, wide, high) = picture(bytes)?;
        let dots = wide as u64 * high as u64;
        if dots == 0 || dots > MAX_DOTS || self.dots + dots > MAX_DOTS_OF_A_PAGE || bytes.len() > MAX_PAGE_PICTURE || self.bytes + bytes.len() > MAX_PAGE_PICTURES {
            return None;
        }
        self.bytes += bytes.len();
        self.dots += dots;
        Some(kind)
    }
}
/// Kind and size.
fn picture(b: &[u8]) -> Option<(&'static str, u32, u32)> {
    let at = |i: usize, n: usize| b.get(i..i + n);
    let le = |i: usize, n: usize| at(i, n).map(|b| b.iter().rev().fold(0u32, |v, b| v << 8 | *b as u32));
    let be = |i: usize, n: usize| at(i, n).map(|b| b.iter().fold(0u32, |v, b| v << 8 | *b as u32));
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (at(12, 4)? == b"IHDR").then_some(("image/png", be(16, 4)?, be(20, 4)?));
    }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        let (w, h) = gif(b)?;
        return Some(("image/gif", w, h));
    }
    if b.starts_with(b"RIFF") && at(8, 4)? == b"WEBP" {
        let (w, h) = match at(12, 4)? {
            b"VP8 " if at(23, 3)? == [0x9D, 0x01, 0x2A] => (le(26, 2)? & 0x3FFF, le(28, 2)? & 0x3FFF),
            b"VP8L" if at(20, 1)? == [0x2F] => ((le(21, 4)? & 0x3FFF) + 1, (le(21, 4)? >> 14 & 0x3FFF) + 1),
            b"VP8X" => (le(24, 3)? + 1, le(27, 3)? + 1),
            _ => return None,
        };
        return Some(("image/webp", w, h));
    }
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let mut i = 2;
        loop {
            while be(i, 2)? == 0xFFFF {
                i += 1;
            }
            let [0xFF, mark] = *at(i, 2)? else { return None };
            match mark {
                0xC0..=0xCF if !matches!(mark, 0xC4 | 0xC8 | 0xCC) => return Some(("image/jpeg", be(i + 7, 2)?, be(i + 5, 2)?)),
                // The picture itself, before any size.
                0xDA | 0xD9 => return None,
                0x01 | 0xD0..=0xD7 => i += 2,
                _ => i += 2 + be(i + 2, 2)?.max(2) as usize,
            }
        }
    }
    None
}
/// The largest there is in it: a frame can be larger than the whole says it is.
fn gif(b: &[u8]) -> Option<(u32, u32)> {
    let two = |i: usize| b.get(i..i + 2).map(|b| b[0] as u32 | (b[1] as u32) << 8);
    let table = |flags: u8| if flags & 0x80 != 0 { 3usize << ((flags & 7) + 1) } else { 0 };
    let (mut w, mut h) = (two(6)?, two(8)?);
    let mut i = 13 + table(*b.get(10)?);
    // One that ends too early is drawn as far as it goes.
    while let Some(kind) = b.get(i) {
        match kind {
            0x2C => {
                let (Some(x), Some(y), Some(fw), Some(fh), Some(f)) = (two(i + 1), two(i + 3), two(i + 5), two(i + 7), b.get(i + 9)) else { break };
                (w, h) = (w.max(x + fw), h.max(y + fh));
                i += 11 + table(*f);
            }
            0x21 => i += 2,
            _ => break,
        }
        while let Some(n) = b.get(i).filter(|n| **n != 0) {
            i += 1 + *n as usize;
        }
        i += 1;
    }
    Some((w, h))
}

/// Run in the page once it is laid out, and `again` once its pictures have come: makes it fit and says how large it is and where its links are.
/// A page can hide the functions of `document` and of its forms behind names of its own, so they are taken from where it cannot reach.
///
/// - A picture that did not come is a calm grey place with its words, not the broken frame of the browser. It has to be `relative` for that.
/// - Text that would touch the edge of the paper gets room, unless it stands on a ground of its own.
/// - Of a link only what can be seen and is on top counts. The browser is asked for that, so the page is not inert for that moment.
pub fn look_script(again: bool) -> String {
    LOOK.replace("$AGAIN", if again { "true" } else { "false" })
        .replace("$ZOOM", &MIN_ZOOM.to_string())
        .replace("$LINKS", &MAX_LINKS.to_string())
        .replace("$SPOTS", &MAX_SPOTS.to_string())
        .replace("$WORDS", &MAX_WORDS.to_string())
        .replace("$LONG", &MAX_LINK.to_string())
}
const LOOK: &str = r##"(()=>{
const D=Document.prototype,E=Element.prototype,again=$AGAIN,all=s=>Array.from(D.querySelectorAll.call(document,s)),box=e=>E.getBoundingClientRect.call(e),attr=(e,n)=>E.getAttribute.call(e,n)||'';
const above=Object.getOwnPropertyDescriptor(Node.prototype,'parentElement').get,styles=new Map(),css=e=>{let s=styles.get(e);if(!s)styles.set(e,s=getComputedStyle(e));return s};
const root=all(':root')[0],body=all('body')[0]||root,pictures=all('img').slice(0,2000);
const meet=(a,b)=>{const x=Math.max(a.x,b.x),y=Math.max(a.y,b.y);return{x,y,width:Math.min(a.x+a.width,b.x+b.width)-x,height:Math.min(a.y+a.height,b.y+b.height)-y}};
const drawn=e=>E.checkVisibility.call(e,{visibilityProperty:true,opacityProperty:true});
const within=(e,r)=>{let at=css(e).position;
for(let p=above.call(e);p&&p!==body&&p!==root&&at!=='fixed';p=above.call(p)){const s=css(p);if(at==='absolute'&&s.position==='static')continue;at=s.position;if(s.overflow!=='visible'&&s.display!=='inline'&&s.display!=='contents')r=meet(r,box(p))}
return r};
if(!again){
const style=(text,first)=>{const s=D.createElement.call(document,'style');s.textContent=text;const to=all('head')[0]||root;first?to.prepend(s):root.append(s)};
style(':where(html){font-family:"Segoe UI",sans-serif}:where(body){display:flow-root}:where(body:not([leftmargin],[topmargin],[marginwidth],[marginheight])){margin:16px 20px}',true);
const any=':is(#m-a#m-b#m-c#m-d,*)';
style(any+','+any+'::before,'+any+'::after{animation:none!important;transition:none!important}html:is(#m-a#m-b#m-c#m-d,*){overflow:hidden!important;height:max-content!important}body:is(#m-a#m-b#m-c#m-d,*){overflow:visible!important;height:max-content!important;max-height:none!important}img:is(#m-a#m-b#m-c#m-d,*)::after{content:attr(alt)!important;display:block!important;visibility:inherit!important;opacity:1!important;position:absolute!important;inset:0!important;width:auto!important;height:auto!important;box-sizing:border-box!important;margin:0!important;padding:0 min(4px,10%)!important;border:0!important;overflow:hidden!important;background:#eef0f2!important;color:#667!important;font:12px/16px "Segoe UI",sans-serif!important;text-align:start!important;text-indent:0!important;text-transform:none!important;letter-spacing:normal!important}');
for(const d of all('details')){d.removeAttribute('name');d.setAttribute('open','')}
for(const i of pictures)if(i.loading==='lazy')i.loading='eager';
for(const s of all('svg'))if(s.pauseAnimations)s.pauseAnimations();
body.inert=true;
}
root.style.setProperty('zoom','1','important');
const sheet=Object.getOwnPropertyDescriptor(D,'scrollingElement').get.call(document)||root,wide=sheet.clientWidth,page={x:0,y:0,width:wide,height:1e9};
let bare=[];
if(again){
for(const[i,css]of self.mantelPage.cut)i.style.cssText=css;
bare=self.mantelPage.bare;
for(const[i,names]of bare)if(i.naturalWidth)for(const n of names)i.style.removeProperty(n);
}else{
bare=pictures.filter(i=>!i.naturalWidth).map(i=>{const b=box(i),s=css(i),names=[];
if(s.position==='static')names.push('position');
if(b.width>0&&b.height>0&&Math.min(b.width,b.height)<24&&!attr(i,'alt').trim()&&s.visibility==='visible'&&!i.closest('a[href]'))names.push('visibility');
return[i,names]});
for(const[i,names]of bare)for(const n of names)i.style.setProperty(n,n==='position'?'relative':'hidden','important');
const ground=e=>{for(;e&&e!==body&&e!==root;e=above.call(e)){const s=css(e);if(s.backgroundImage!=='none'||!/^(transparent|rgba\(\d+, \d+, \d+, 0\)|rgb\(255, 255, 255\))/.test(s.backgroundColor))return true}return false};
const walk=D.createTreeWalker.call(document,body,4),rtl=css(body).direction==='rtl';
let side=false,top=false,t;
for(let n=0;n<3000&&!(side&&top)&&(t=walk.nextNode());n++){
if(!t.data.trim())continue;
const e=above.call(t),span=D.createRange.call(document);span.selectNodeContents(t);
let r=meet(page,span.getBoundingClientRect());
const beside=r=>rtl?r.x+r.width>wide-12:r.x<12;
if(r.width<1||r.height<8||!(beside(r)||r.y<12)||!drawn(e)||ground(e))continue;
if(css(e).overflow!=='visible'&&css(e).display!=='inline')r=meet(r,box(e));
r=within(e,r);
if(r.width<1||r.height<8)continue;
side=side||beside(r);top=top||r.y<12;
}
const room=(names,v)=>{for(const n of names)body.style.setProperty('padding-'+n,v,'important')};
if(side||top)body.style.setProperty('box-sizing','border-box','important');
if(side)room(['left','right'],'20px');
if(top)room(['top','bottom'],'16px');
}
const cut=pictures.filter(i=>box(i).width>wide+1).map(i=>[i,i.style.cssText,box(i).width]);
const limit=(i,to)=>{i.style.setProperty('max-width',to+'px','important');i.style.setProperty('height','auto','important')};
for(const[i]of cut)limit(i,wide);
const full=sheet.scrollWidth;
for(const[i,css,w]of cut){i.style.cssText=css;if(w>Math.max(full,wide)+1)limit(i,Math.max(full,wide))}
const zoom=full>wide+1?Math.max($ZOOM,wide/full):1,below=Math.max(0,parseFloat(css(body).marginBottom)||0);
const over=sheet.scrollHeight>sheet.clientHeight?Math.max(0,sheet.scrollHeight-box(body).bottom-below):0;
if(zoom<1)root.style.setProperty('zoom',zoom,'important');
let high=box(body).bottom+(below+(over>40?over:0))*zoom;
const tall=pictures.map(i=>box(i).height);
if(again){const was=self.mantelPage;let grown=0;tall.forEach((h,i)=>grown+=Math.max(0,h-(was.tall[i]||0)));high=Math.min(high,was.high+grown);self.mantelPage={...was,cut}}
else Object.defineProperty(self,'mantelPage',{value:{high,tall,cut,bare},writable:true,configurable:true});
if(high<60&&!body.innerText.trim()&&!pictures.some(i=>box(i).width>2&&box(i).height>2&&drawn(i)))high=0;
const links=[],start=box(root).top;
const on=(r,good)=>[[.5,.5],[.25,.25],[.75,.25],[.25,.75],[.75,.75]].some(([x,y])=>{
const at=()=>r.y+r.height*y+box(root).top-start;
for(let n=0;n<3&&(at()<0||at()>=innerHeight);n++)self.scrollBy({top:at()-innerHeight/2,behavior:'instant'});
const e=D.elementsFromPoint.call(document,r.x+r.width*x,at()).find(drawn);
return!!e&&good(e)});
const home=()=>{if(box(root).top!==start)self.scrollTo({left:0,top:0,behavior:'instant'})};
let asks=6000;
body.inert=false;
try{
for(const a of all('a[href],area[href],svg a')){
if(links.length>=$LINKS||asks<0)break;
const to=a instanceof HTMLAnchorElement||a instanceof HTMLAreaElement?a.href:attr(a,'href')||attr(a,'xlink:href');
if(!/^https?:/i.test(to)||to.length>$LONG)continue;
home();
let spots=[],good=e=>Node.prototype.contains.call(a,e);
if(a instanceof HTMLAreaElement){
const map=a.closest('map'),name='#'+(map?attr(map,'name'):''),img=pictures.find(i=>attr(i,'usemap')===name),c=attr(a,'coords').split(/[\s,;]+/).map(Number);
if(img&&drawn(img)){const b=box(img),shape=attr(a,'shape').toLowerCase();let x=c.filter((_,i)=>i%2===0),y=c.filter((_,i)=>i%2===1);
good=e=>e===img||e===a;
if(shape.startsWith('c')){x=[c[0]-c[2],c[0]+c[2]];y=[c[1]-c[2],c[1]+c[2]]}
if(shape==='default')spots=[b];
else if(x.length>1&&y.length>1&&x.length<500){const l=Math.min(...x),t=Math.min(...y);spots=[{x:b.x+l*zoom,y:b.y+t*zoom,width:(Math.max(...x)-l)*zoom,height:(Math.max(...y)-t)*zoom}]}
spots=spots.map(r=>within(img,meet(r,b)))}
}else spots=[a,...Array.from(a.querySelectorAll('*')).slice(0,60)].filter(drawn).flatMap(e=>{const cut=within(e,page);return Array.from(E.getClientRects.call(e)).slice(0,60).map(r=>meet(r,cut))});
spots=spots.map(r=>meet(r,page)).filter(r=>r.width>=1&&r.height>=1).sort((a,b)=>b.width*b.height-a.width*a.height);
const kept=[];
for(const r of spots){if(kept.length>=$SPOTS||--asks<0)break;if(!kept.some(k=>r.x>=k.x-1&&r.y>=k.y-1&&r.x+r.width<=k.x+k.width+1&&r.y+r.height<=k.y+k.height+1)&&on(r,good))kept.push(r)}
if(!kept.length)continue;
const img=a.querySelector('img[alt]');
const words=[a.innerText,a.textContent,img&&attr(img,'alt'),attr(a,'alt'),attr(a,'title'),attr(a,'aria-label')].find(w=>w&&w.trim())||'';
links.push([to,words.trim().slice(0,$WORDS*2),kept.map(r=>[r.x,r.y,r.width,r.height].map(v=>Math.round(v*10)/10))]);
}
}finally{body.inert=true;home()}
return{w:wide,h:high,links,waits:pictures.some(i=>!i.complete),side:full*zoom>wide*1.02}})()"##;

/// How a page lies in its view, in units.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Look {
    pub high: f32,
    /// It goes on below, where it cannot be shown.
    pub cut: bool,
    /// It is wider than what is shown, although it was made smaller.
    pub side: bool,
    pub links: Vec<Link>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// One that may be opened, see [`host`].
    pub link: String,
    /// Its website, for the tip.
    pub site: String,
    /// What the page calls it. With the website behind it where the words name another one, and only the website where there are none.
    pub label: String,
    /// Where it is in the page.
    pub spots: Vec<Rect>,
}

#[derive(Deserialize)]
struct Answer {
    w: f64,
    h: f64,
    links: Vec<(String, String, Vec<[f64; 4]>)>,
    /// Pictures are still on their way.
    #[serde(default)]
    waits: bool,
    #[serde(default)]
    side: bool,
}
fn read(answer: &str, wide: f32) -> Option<Answer> {
    let a: Answer = serde_json::from_str(answer).ok().filter(|_| answer.len() <= 4 << 20)?;
    ((a.w - wide as f64).abs() <= 2.0 && a.links.len() <= MAX_LINKS).then_some(a)
}
/// Whether there is nothing to see only because its pictures have not come yet.
pub fn waits(answer: &str, wide: f32) -> bool {
    read(answer, wide).is_some_and(|a| a.waits && (0.0..1.0).contains(&a.h))
}
/// Reads what [`look_script`] says of a page that is `wide` and may be `highest`. None: it is not an answer, or there is nothing to see.
pub fn look(answer: &str, wide: f32, highest: f32) -> Option<Look> {
    let a = read(answer, wide).filter(|a| a.h >= 1.0)?;
    // A page may say that it is as high as it likes.
    let high = a.h.min(1e7).ceil() as f32;
    let mut links = vec![];
    for (link, words, spots) in a.links {
        if spots.len() > MAX_SPOTS {
            return None;
        }
        // One that leads to a place in the page itself has no way there in the browser of the person.
        if host(&link).is_none_or(ours) {
            continue;
        }
        let spots: Vec<Rect> = spots
            .iter()
            .filter_map(|[x, y, w, h]| {
                let (l, t) = (x.max(0.0) as f32, y.max(0.0) as f32);
                let (r, b) = (((x + w) as f32).min(wide), ((y + h) as f32).min(high.min(highest)));
                (r - l >= 1.0 && b - t >= 1.0).then(|| rect(l, t, r - l, b - t))
            })
            .collect();
        if spots.is_empty() {
            continue;
        }
        let (site, words) = (site(&link).to_string(), tidy(&words));
        let label = match () {
            _ if words.is_empty() => site.clone(),
            _ if fools(&words, &site) => format!("{words} ({site})"),
            _ => words,
        };
        links.push(Link { link, site, label, spots });
    }
    Some(Look { high: high.min(highest), cut: high > highest, side: a.side, links })
}
/// On one line, without letters that nobody sees or that turn the others around.
fn tidy(words: &str) -> String {
    let seen = |c: &char| {
        !c.is_control()
            && !matches!(*c, '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E007F}')
    };
    let words: String = words.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(seen).collect();
    let words = words.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    words.chars().take(MAX_WORDS).collect::<String>().trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_page_has_its_headers() {
        let h = headers(false);
        let lines: Vec<&str> = h.split("\r\n").collect();
        let has = |l: &str| assert!(lines.contains(&l), "{l}: {h}");
        has("Content-Type: text/html; charset=utf-8");
        has("Referrer-Policy: no-referrer");
        has("Cache-Control: no-store");
        has("X-DNS-Prefetch-Control: off");
        let csp = lines.iter().find_map(|l| l.strip_prefix("Content-Security-Policy: ")).unwrap();
        for d in [
            "default-src 'none'",
            "script-src 'none'",
            "img-src cid: https://mail.invalid",
            "style-src 'unsafe-inline'",
            "form-action 'none'",
            "base-uri 'none'",
            "frame-src 'none'",
            // With nothing behind it, so that nothing is allowed.
            "sandbox",
        ] {
            assert!(csp.split("; ").any(|p| p == d), "{d}: {csp}");
        }
        assert!(lines.iter().all(|l| !l.is_empty() && !l.contains('\n')), "an empty line would end them: {h:?}");
        assert_eq!(headers(true).replace(" http: https:;", ";"), h, "pictures from the web change nothing else");
    }

    #[test]
    fn a_page_asks_for_pictures_from_the_web_only_when_it_may() {
        for (name, off, on) in [
            ("cid:logo", true, true),
            ("https://mail.invalid/a", true, true),
            ("https://mail.invalid/favicon.ico", false, false),
            ("https://pics.example/a.png?b=c", false, true),
            ("http://pics.example/a.png", false, true),
            ("https://pics.example/a|b.png?c={d}^`\\", false, true),
            ("https://pics.example|a.example/b.png", false, false),
            ("http://mail.invalid/a", false, false),
            ("https://mail.invalid.pics.example/a", false, true),
            ("http://192.168.1.1/a", false, false),
            ("http://127.0.0.1:81/a", false, false),
            ("http://[::1]/a", false, false),
            ("http://router.local/a", false, false),
            ("https://pics.example:444/a", false, false),
            ("https://kim:tide@pics.example/a", false, false),
            ("ftp://pics.example/a", false, false),
            ("file://pics.example/a", false, false),
            ("data:image/png;base64,AA", false, false),
            ("", false, false),
        ] {
            assert_eq!((may_ask(name, false), may_ask(name, true)), (off, on), "{name}");
        }
        assert!(!may_ask(&format!("cid:{}", "a".repeat(MAX_LINK)), true));
    }

    #[test]
    fn tags_that_load_are_renamed() {
        for (from, to) in [
            ("<iframe src=a></iframe>", "<x-iframe src=a></x-iframe>"),
            ("<IFrame\nsrc=a>", "<x-IFrame\nsrc=a>"),
            ("<iframe/src=a>", "<x-iframe/src=a>"),
            ("<iframe\u{c}src=a>", "<x-iframe\u{c}src=a>"),
            ("<<iframe>", "<<x-iframe>"),
            ("</<iframe>", "</<x-iframe>"),
            ("<object data=a><p>b</object >", "<x-object data=a><p>b</x-object >"),
            ("<svg><foreignObject><iframe></iframe>", "<svg><foreignObject><x-iframe></x-iframe>"),
            ("<video poster=a><img></video>", "<x-video poster=a><img></x-video>"),
            ("<marquee>a</marquee>", "<x-marquee>a</x-marquee>"),
            ("<META http-equiv=refresh content='0;url=a'>", "<basefont http-equiv=refresh content='0;url=a'>"),
            ("<link rel=stylesheet href=a><base href=b><embed src=c><frame src=d>", "<basefont rel=stylesheet href=a><basefont href=b><basefont src=c><basefont src=d>"),
            ("<iframe", "<x-iframe"),
            // Others that only begin like them, and none at all.
            ("<iframes><linked><metal><base64><frames>", "<iframes><linked><metal><base64><frames>"),
            ("<picture><source><table><p>a < b, <3 &lt;iframe&gt; ü<é", "<picture><source><table><p>a < b, <3 &lt;iframe&gt; ü<é"),
            ("", ""),
        ] {
            assert_eq!(harmless(from), to);
        }
        for name in ALONE.iter().chain(&AROUND) {
            let out = harmless(&format!("<{name} a><{} b></{name}>", name.to_uppercase())).to_lowercase();
            assert!(!out.contains(&format!("<{name} ")) && !out.contains(&format!("</{name}>")), "{out}");
        }
        assert_eq!(harmless(&harmless("<iframe><link>")), harmless("<iframe><link>"), "twice is the same as once");
    }

    #[test]
    fn a_tag_in_an_attribute_or_comment_stays_harmless() {
        // Wherever the browser thinks such a place ends, no tag that loads is left in it.
        for html in [
            r#"<a title="<iframe src=a>">b</a>"#,
            r#"<a title='"><iframe src=a>'>b</a>"#,
            "<!-- <iframe src=a> -->",
            "<!--> <iframe src=a> -->",
            "<!-- --!><iframe src=a>",
            "<![CDATA[<iframe src=a>]]>",
            "<svg><![CDATA[ > ]]><iframe src=a></svg>",
            "<style><iframe src=a></style>",
            "<title><iframe src=a></title>",
            "<noscript><iframe src=a></noscript>",
            "<template><iframe src=a></template>",
            "<xmp><iframe src=a></xmp><plaintext><iframe src=a>",
            "<table><iframe src=a><tr><td>",
            "<p <iframe src=a>",
        ] {
            let out = harmless(html);
            assert!(!out.contains("<iframe") && out.contains("<x-iframe src=a>"), "{out}");
            assert_eq!(out.replace("x-iframe", "iframe"), html, "all else stays");
        }
    }

    #[test]
    fn a_page_within_its_limits() {
        let piece = |html: &str, next| PageText { html: html.into(), next };
        let mut p = Pieces::default();
        assert_eq!([p.add(piece("<p>", Some(3))), p.add(piece("a", Some(9))), p.add(piece("b", None))], [Then::From(3), Then::From(9), Then::Whole]);
        assert_eq!(p.html, "<p>ab");
        // It has to go on.
        for next in [0, 3, 2] {
            let mut p = Pieces::default();
            p.add(piece("a", Some(3)));
            assert_eq!(p.add(piece("b", Some(next))), Then::Bad);
        }
        assert_eq!(Pieces::default().add(piece("", Some(1))), Then::Bad, "nothing in it, and more to come");
        let mut p = Pieces::default();
        assert_eq!((1..100).map(|n| p.add(piece("a", Some(n)))).position(|t| t == Then::Bad), Some(MAX_PIECES as usize - 1));
        // The last byte fits, the next one does not.
        let mut p = Pieces::default();
        assert_eq!(p.add(piece(&"a".repeat(MAX_PAGE), Some(1))), Then::From(1));
        assert_eq!(p.add(piece("a", None)), Then::Bad);

        assert!(fits(&"a".repeat(MAX_PAGE)) && !fits(&"a".repeat(MAX_PAGE + 1)));
        assert!(fits(&"<b>".repeat(MAX_PAGE_TAGS)) && !fits(&"<b>".repeat(MAX_PAGE_TAGS + 1)));

        let picture = |data: &str, next| PagePicture { kind: "image/png".into(), data: data.into(), next };
        let mut p = PicturePieces::default();
        assert_eq!([p.add(picture("aGFy", Some(1))), p.add(picture("Ym91cg==", None))], [Then::From(1), Then::Whole]);
        assert_eq!(p.bytes, b"harbour");
        for bad in ["a", "aGF*", "aG=y", "ü"] {
            assert_eq!(PicturePieces::default().add(picture(bad, None)), Then::Bad, "{bad}");
        }
        assert_eq!(PicturePieces::default().add(picture(&"AAAA".repeat(MAX_PAGE_PICTURE / 3 + 2), None)), Then::Bad);

        // Both together are never higher than what Windows draws.
        let tall = look(
            &json!({ "w": 528, "h": 90000, "links": [["https://harbour.example/", "a", [[0, 15990, 9, 90]]], ["https://harbour.example/", "b", [[0, 16001, 9, 9]]]] }).to_string(),
            528.0,
            16000.0,
        )
        .unwrap();
        assert_eq!((tall.high, tall.cut, tall.links.len(), tall.links[0].spots[0]), (16000.0, true, 1, rect(0.0, 15990.0, 9.0, 10.0)));
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &w.to_be_bytes(), &h.to_be_bytes(), &[8, 2, 0, 0, 0]].concat()
    }

    #[test]
    fn only_real_pictures_are_passed_on() {
        let kind = |b: &[u8]| Album::default().add(b);
        let gif = |w: u16, h: u16, more: &[u8]| [b"GIF89a".as_slice(), &w.to_le_bytes(), &h.to_le_bytes(), &[0, 0, 0], more].concat();
        let jpeg = |w: u16, h: u16| [&[0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 9, 9, 0xFF, 0xFF, 0xC2, 0, 17, 8], h.to_be_bytes().as_slice(), &w.to_be_bytes(), &[3]].concat();
        let webp = |chunk: &[u8; 4], more: &[u8]| [b"RIFF\0\0\0\0WEBP".as_slice(), chunk, &[0; 4], more].concat();
        let lossless = webp(b"VP8L", &[&[0x2F][..], &(39u32 | 29 << 14).to_le_bytes()].concat());
        // The last number: how much of it has to be there to know the size.
        for (b, is, needs) in [
            (png(40, 30), "image/png", 24),
            (gif(40, 30, b";"), "image/gif", 11),
            (jpeg(40, 30), "image/jpeg", 18),
            (webp(b"VP8 ", &[0, 0, 0, 0x9D, 1, 0x2A, 40, 0, 30, 0]), "image/webp", 30),
            (lossless, "image/webp", 25),
            (webp(b"VP8X", &[0, 0, 0, 0, 39, 0, 0, 29, 0, 0]), "image/webp", 30),
        ] {
            assert_eq!(picture(&b), Some((is, 40, 30)));
            assert_eq!(kind(&b), Some(is));
            for n in 0..needs {
                assert_eq!(kind(&b[..n]), None, "{is} cut after {n}");
            }
        }
        for not in [&b"<svg xmlns='http://www.w3.org/2000/svg'/>"[..], b"<!doctype html>", b"BM\0\0", b"\0\0\x01\0", b"%PDF-1.7", b"", &[0xFF, 0xD8, 0xFF, 0xDA, 0, 2]] {
            assert_eq!(kind(not), None);
        }
        // Small files that unpack to something huge.
        assert_eq!((kind(&png(50_000, 1_000)), kind(&png(50_000, 1_001)), kind(&png(0, 9)), kind(&png(u32::MAX, u32::MAX))), (Some("image/png"), None, None, None));
        // The frame is larger than the whole, behind an extension.
        let frame = [&[0x21, 0xF9, 1, 0, 0, 0x2C, 0, 0, 0, 0][..], &60_000u16.to_le_bytes(), &60_000u16.to_le_bytes(), &[0, 2, 0]].concat();
        assert_eq!(kind(&gif(1, 1, &frame)), None);
        // Each is fine, but not all of them.
        let mut a = Album::default();
        assert_eq!([0, 1, 2].map(|_| a.add(&png(10_000, 4_000)).is_some()), [true, true, false]);
        assert!(a.add(&png(10, 10)).is_some(), "a small one still has room");
        let heavy = [png(1, 1), vec![0; MAX_PAGE_PICTURE - 33]].concat();
        let mut a = Album::default();
        assert_eq!([0, 1, 2, 3].map(|_| a.add(&heavy).is_some()), [true, true, true, false]);
    }

    #[test]
    fn links_of_a_page_are_checked() {
        let answer = json!({ "w": 528, "h": 400.2, "links": [
            ["https://www.harbour.example/plan", "  See\n the\u{202E} plan ", [[10, 20, 100, 20], [-5, 390, 1000, 90]]],
            ["https://evil.example/", "bank.example", [[0, 0, 10, 10]]],
            ["https://pics.example/", "", [[0, 0, 10, 10]]],
            ["file:///C:/a", "a", [[0, 0, 10, 10]]],
            ["https://10.0.0.1/", "a", [[0, 0, 10, 10]]],
            ["https://ola@harbour.example/", "a", [[0, 0, 10, 10]]],
            ["https://harbour.example/", "outside", [[600, 0, 10, 10], [0, 500, 10, 10], [5, 5, -9, 3]]],
            ["https://harbour.example/", "nowhere", []],
            ["https://harbour.example/", "far away", [[0, 1e30, 9, 9], [0, 2e7, 1e300, 9]]],
            // `#`, `#news`, nothing and `view.html`, as the browser completes them.
            ["https://mail.invalid/7#", "Back to top", [[0, 0, 10, 10]]],
            ["https://mail.invalid/7#news", "a", [[0, 0, 10, 10]]],
            ["https://mail.invalid/7", "a", [[0, 0, 10, 10]]],
            ["http://mail.invalid/view.html", "a", [[0, 0, 10, 10]]],
        ] });
        let l = look(&answer.to_string(), 528.0, 16000.0).unwrap();
        assert_eq!((l.high, l.cut), (401.0, false));
        let said: Vec<(&str, &str, &str)> = l.links.iter().map(|l| (l.link.as_str(), l.site.as_str(), l.label.as_str())).collect();
        assert_eq!(
            said,
            [
                ("https://www.harbour.example/plan", "harbour.example", "See the plan"),
                ("https://evil.example/", "evil.example", "bank.example (evil.example)"),
                ("https://pics.example/", "pics.example", "pics.example")
            ]
        );
        assert_eq!(l.links[0].spots, [rect(10.0, 20.0, 100.0, 20.0), rect(0.0, 390.0, 528.0, 11.0)]);
        assert_eq!(tidy(&"ab ".repeat(500)).chars().count(), MAX_WORDS);
    }

    #[test]
    fn a_page_of_nothing_but_pictures_is_waited_for() {
        let answer = |h: f64, waits: bool| json!({ "w": 528, "h": h, "links": [], "waits": waits }).to_string();
        for (h, waiting, want) in [(0.0, true, true), (0.0, false, false), (300.0, true, false), (-1.0, true, false)] {
            assert_eq!(waits(&answer(h, waiting), 528.0), want);
            assert_eq!(look(&answer(h, waiting), 528.0, 16000.0).is_some(), h > 1.0);
        }
        assert!(!waits("null", 528.0) && !waits(&answer(0.0, true), 900.0));
    }

    #[test]
    fn an_odd_answer_of_the_page_is_refused() {
        let good = json!({ "w": 528, "h": 400, "links": [["https://harbour.example/", "a", [[0, 0, 9, 9]]]] });
        assert!(look(&good.to_string(), 528.0, 16000.0).is_some());
        let with = |key: &str, v: serde_json::Value| {
            let mut a = good.clone();
            a[key] = v;
            a.to_string()
        };
        let many = |n: usize| json!(vec![json!(["https://harbour.example/", "a", [[0, 0, 9, 9]]]); n]);
        for odd in [
            "".to_string(),
            "null".into(),
            "[]".into(),
            "\"a\"".into(),
            "{}".into(),
            with("h", json!(null)),
            with("h", json!("400")),
            with("h", json!(-3)),
            with("h", json!(0)),
            with("w", json!(9999)),
            with("links", json!({})),
            with("links", json!([["https://harbour.example/", "a"]])),
            with("links", json!([["https://harbour.example/", "a", [[0, 0, 9]]]])),
            with("links", json!([["https://harbour.example/", "a", [[0, 0, 9, null]]]])),
            with("links", json!([["https://harbour.example/", "a", vec![[0, 0, 9, 9]; 21]]])),
            with("links", many(201)),
            format!("{}{}", " ".repeat(4 << 20), good),
        ] {
            assert_eq!(look(&odd, 528.0, 16000.0), None, "{}", odd.chars().take(90).collect::<String>());
        }
        assert_eq!(look(&with("links", many(200)), 528.0, 16000.0).unwrap().links.len(), 200);
        // As high as it likes, but no higher than what is shown.
        for h in [2e7, 1e300] {
            let l = look(&with("h", json!(h)), 528.0, 16000.0).unwrap();
            assert_eq!((l.high, l.cut, l.side), (16000.0, true, false));
        }
        assert!(look(&with("side", json!(true)), 528.0, 16000.0).unwrap().side);
        assert!(!look_script(true).contains('$') && look_script(false) != look_script(true), "every place is filled");
    }
}
