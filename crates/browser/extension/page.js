// Runs in every frame of a tab that makes a sound. Says whether a video plays, and on demand lets it fill the window, with controls that
// look like Mantel. Nothing is moved in the page: the player goes into the top layer where it stands, and everything is undone exactly.
(() => {
  if (self.__mantel) return self.__mantel.tell();
  const say = m => { try { chrome.runtime.sendMessage(m).catch(() => {}); } catch { /* the extension is gone */ } };
  const PLAYER = '#movie_player';
  let on = false, undo = [], tops = [], guard = 0, colours = null, held = null, player = null, layer = null, told = null;

  // --- the video ---

  const videos = (root, out = []) => {
    for (const e of root.querySelectorAll('*')) {
      if (e.tagName === 'VIDEO') out.push(e);
      if (e.shadowRoot) videos(e.shadowRoot, out);
    }
    return out;
  };
  const area = v => v.clientWidth * v.clientHeight;
  /** Not the small previews that play under the pointer, and nothing that has only sound. */
  const fit = v => v.readyState > 0 && v.videoWidth > 0 && v.clientWidth >= 160 && !v.closest('#inline-preview-player, #video-preview');
  const best = () => videos(document).filter(fit).sort((a, b) => a.paused - b.paused || area(b) - area(a))[0];
  /** YouTube sometimes puts another element in its place. */
  const video = () => player?.querySelector('video') ?? held;
  const ratio = () => { const v = video(); return v?.videoWidth ? v.videoWidth / v.videoHeight : 16 / 9; };
  const tell = () => {
    const v = best(), playing = !!v && !v.paused && !v.ended;
    if (playing !== told) say({ playing: told = playing });
  };
  for (const n of ['playing', 'pause', 'ended', 'emptied', 'loadeddata']) document.addEventListener(n, () => { tell(); layer?.draw(); }, true);
  addEventListener('pagehide', () => { if (told) say({ playing: told = false }); });
  addEventListener('pageshow', tell);

  // --- filling the window ---

  const FILL = {
    position: 'fixed', inset: '0', margin: '0', padding: '0', border: '0', width: '100vw', height: '100vh', 'max-width': 'none', 'max-height': 'none',
    'min-width': '0', 'min-height': '0', transform: 'none', 'z-index': '2147483647', background: '#000', overflow: 'hidden', 'border-radius': '0', opacity: '1', visibility: 'visible',
  };
  function put(e, css, top) {
    const style = e.getAttribute('style'), popover = e.getAttribute('popover');
    if (top) { e.setAttribute('popover', 'manual'); e.showPopover(); tops.push(e); guard ||= setInterval(stay, 250); }
    for (const k in css) e.style.setProperty(k, css[k], 'important');
    undo.push(() => {
      if (top) {
        try { e.hidePopover(); } catch { /* it has left the page */ }
        popover === null ? e.removeAttribute('popover') : e.setAttribute('popover', popover);
      }
      // YouTube writes into the style of its player meanwhile, so only ours is taken out.
      for (const k in css) e.style.removeProperty(k);
      const left = e.getAttribute('style');
      if (e.id !== 'movie_player' || !left) style === null ? e.removeAttribute('style') : e.setAttribute('style', style);
    });
  }
  const above = m => { if (window !== parent) parent.postMessage({ __mantel: m }, '*'); };
  const resized = () => window.dispatchEvent(new Event('resize'));

  /** A page that moves its player about, as YouTube does while it is still being built, takes it out of the top layer without a word. */
  function stay() {
    if (tops.every(e => e.isConnected && e.matches(':popover-open') && e.style.position === 'fixed')) return;
    if (tops.some(e => !e.isConnected)) {
      // Another one stands in its place, or will in a moment.
      if (!layer || !best()) return;
      empty(false, true);
      return void fill(colours);
    }
    for (const e of tops) {
      if (!e.matches(':popover-open')) { e.setAttribute('popover', 'manual'); e.showPopover(); }
      for (const k in FILL) e.style.setProperty(k, FILL[k], 'important');
    }
    layer?.raise();
    resized();
  }

  function fill(look) {
    if (on) return ratio();
    colours = look;
    held = best();
    if (!held) return null;
    player = held.closest(PLAYER);
    if (player) put(player, FILL, true);
    else put(held, { ...FILL, 'object-fit': 'contain' }, true);
    put(document.documentElement, { overflow: 'hidden' }, false);
    on = true;
    layer = controls(look);
    above('fill');
    resized();
    watch();
    return ratio();
  }
  /** `quiet`: the frames around are not told, because it is filled again at once. */
  function empty(pause, quiet) {
    if (!on) return;
    if (pause) video()?.pause();
    on = false;
    clearInterval(guard);
    layer?.end();
    for (const f of undo.reverse()) f();
    [undo, tops, guard, held, player, layer] = [[], [], 0, null, null, null];
    if (!quiet) above('empty');
    resized();
  }
  /** The extension was removed while the tab is out: nobody else is left to undo this. */
  function watch() {
    try {
      chrome.runtime.connect().onDisconnect.addListener(() => setTimeout(() => { if (on) chrome.runtime?.id ? watch() : empty(); }, 300));
    } catch { empty(); }
  }
  // A video in a frame: each frame around it gives it all of its own room.
  addEventListener('message', e => {
    const m = e.data?.__mantel;
    if (!m || e.source === window) return;
    const frame = [...document.querySelectorAll('iframe')].find(f => f.contentWindow === e.source);
    if (!frame) return;
    if (m === 'fill' && !on) {
      put(frame, FILL, true);
      put(document.documentElement, { overflow: 'hidden' }, false);
      on = true;
      above('fill');
    }
    if (m === 'empty') empty();
  });
  document.addEventListener('resize', e => { if (on && e.target === video()) say({ ratio: ratio() }); }, true);

  // --- moving it by the picture ---

  // While YouTube shows an advertisement its own controls are there and work as ever.
  const THEIRS = '.ytp-chrome-bottom, .ytp-popup, .ytp-ad-module, .ytp-ce-element, button, a, input, [role=slider], [role=menu]';
  let from = null, eat = false;
  const hear = (n, f) => addEventListener(n, e => { if (on && layer && e.target !== layer.host) f(e); }, true);
  hear('pointerdown', e => {
    eat = false;
    from = e.button === 0 && !e.composedPath().some(n => n.matches?.(THEIRS)) ? [e.screenX, e.screenY] : null;
  });
  hear('pointermove', e => {
    if (from && e.buttons & 1 && Math.hypot(e.screenX - from[0], e.screenY - from[1]) > 5) {
      [from, eat] = [null, true];
      say({ drag: 'move' });
    }
  });
  hear('pointerup', () => { from = null; });
  hear('click', e => {
    const stop = () => { e.preventDefault(); e.stopImmediatePropagation(); };
    if (eat) { eat = false; stop(); }
    // YouTube does this by itself. Another video stands here without the controls of its page.
    else if (!player && e.target === held) { stop(); toggle(); }
  });
  hear('dblclick', e => { e.preventDefault(); e.stopImmediatePropagation(); });
  const toggle = () => { const v = video(); if (v) v.paused ? v.play().catch(() => {}) : v.pause(); };

  // --- the controls ---

  const NS = 'http://www.w3.org/2000/svg';
  const SIGNS = {
    play: 'M8 5.2v13.6a.8.8 0 0 0 1.2.7l11-6.8a.8.8 0 0 0 0-1.4l-11-6.8a.8.8 0 0 0-1.2.7z',
    pause: 'M7 4.5h2.4a.8.8 0 0 1 .8.8v13.4a.8.8 0 0 1-.8.8H7a.8.8 0 0 1-.8-.8V5.3a.8.8 0 0 1 .8-.8zM14.6 4.5H17a.8.8 0 0 1 .8.8v13.4a.8.8 0 0 1-.8.8h-2.4a.8.8 0 0 1-.8-.8V5.3a.8.8 0 0 1 .8-.8z',
    back: ['M7.6 5.2A8 8 0 1 0 12 4', 'M10.6 1.6 7.4 5.1l3.6 3'],
    on: ['M16.4 5.2A8 8 0 1 1 12 4', 'M13.4 1.6l3.2 3.5-3.6 3'],
    tab: ['M20 11.5V7a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h4.5', 'M20 19l-6-6', 'M14 17.5V13h4.5'],
    close: ['M6 6l12 12', 'M18 6 6 18'],
    sound: ['M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z', 'M15.5 9a4 4 0 0 1 0 6', 'M18 6.5a7.5 7.5 0 0 1 0 11'],
    mute: ['M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z', 'M16 9.5l5 5', 'M21 9.5l-5 5'],
  };
  const CSS = `
    :host { all: initial !important; position: fixed !important; inset: 0 !important; width: 100vw !important; height: 100vh !important; margin: 0 !important; padding: 0 !important; border: 0 !important;
      background: none !important; pointer-events: none !important; overflow: hidden !important; display: block !important; z-index: 2147483647 !important; }
    * { box-sizing: border-box; }
    .all { position: absolute; inset: 0; font: 600 12px 'Segoe UI Variable Text', 'Segoe UI', sans-serif; color: #fff; user-select: none; container-type: size; }
    .ring { position: absolute; inset: 0; border-radius: calc(12px * var(--round)); box-shadow: inset 0 0 0 1px rgb(255 255 255 / .18); }
    .shown { position: absolute; inset: 0; opacity: 0; transition: opacity .16s; }
    .shade { position: absolute; inset: 0; background: linear-gradient(rgb(0 0 0 / .42), transparent 34%, transparent 52%, rgb(0 0 0 / .62)); }
    .awake .shown, .shown:focus-within { opacity: 1; }
    .awake .shown button, .awake .shown .bar, .shown:focus-within button, .shown:focus-within .bar { pointer-events: auto; }
    button { all: unset; box-sizing: border-box; position: relative; display: grid; place-items: center; width: 32px; height: 32px; border-radius: 50%; cursor: default;
      background: rgb(24 24 28 / .58); backdrop-filter: blur(18px) saturate(1.5); transition: background .12s, transform .12s; }
    button:hover { background: rgb(62 62 70 / .78); }
    button:active { transform: scale(.94); }
    button:focus-visible, .bar:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
    svg { width: 17px; height: 17px; fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; }
    .solid svg { fill: currentColor; stroke: none; }
    .top { position: absolute; top: 12px; right: 12px; display: flex; gap: 8px; }
    .middle { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; gap: 18px; }
    .middle button { width: 40px; height: 40px; }
    .middle svg { width: 24px; height: 24px; }
    .middle .play { width: 52px; height: 52px; background: rgb(255 255 255 / .94); color: #111114; }
    .middle .play:hover { background: #fff; }
    .ten { position: absolute; top: 15px; left: 0; right: 0; text-align: center; font-size: 9px; font-weight: 700; line-height: 13px; }
    .low { position: absolute; left: 16px; right: 16px; bottom: 10px; }
    .row { display: flex; align-items: center; gap: 8px; height: 28px; font-variant-numeric: tabular-nums; }
    .row .time { flex: 1; text-shadow: 0 1px 3px rgb(0 0 0 / .6); }
    .row button { width: 28px; height: 28px; background: none; backdrop-filter: none; }
    .bar { position: relative; height: 16px; cursor: default; touch-action: none; outline: none; border-radius: calc(6px * var(--round)); }
    .bar::before, .bar i { content: ''; position: absolute; left: 0; top: 6px; height: 4px; border-radius: 2px; }
    .bar::before { width: 100%; background: rgb(255 255 255 / .3); }
    .bar i { width: calc(var(--at) * 100%); min-width: 4px; background: var(--fill); }
    .bar b { position: absolute; top: 3px; left: calc(var(--at) * 100% - 5px); width: 10px; height: 10px; border-radius: 50%; background: #fff; box-shadow: 0 1px 4px rgb(0 0 0 / .5); }
    .seek { --fill: var(--accent); }
    .volume { --fill: #fff; width: 68px; }
    .row .air { display: none; grid-auto-flow: column; gap: 6px; width: auto; padding: 0 8px; margin-left: -8px; border-radius: 14px; font-variant-numeric: normal; text-shadow: 0 1px 3px rgb(0 0 0 / .6); }
    .air::before { content: ''; width: 7px; height: 7px; border-radius: 50%; background: rgb(255 255 255 / .5); }
    .head .air::before { background: #ff4040; }
    .live .air { display: grid; }
    /* A stream that can only be watched as it comes. */
    .fixed :is(.seek, .jump) { display: none; }
    .edge { position: absolute; pointer-events: auto; }
    /* An advertisement is left alone: it keeps the controls of its page, and none of ours that would pass over it. */
    .ad .middle, .ad .low, .ad .shade { display: none; }
    @container (max-width: 319px) { .volume { display: none; } .middle { gap: 12px; } .middle button { width: 34px; height: 34px; } .middle .play { width: 44px; height: 44px; } .ten { top: 11.5px; } }
    @container (max-height: 169px) { .middle { inset: 0 0 26px; } }
    @media (prefers-reduced-motion: reduce) { * { transition: none !important; } }`;
  // Those of YouTube would lie under ours.
  const QUIET = `${PLAYER}:popover-open:not(.ad-showing) :is(.ytp-chrome-bottom, .ytp-chrome-top, .ytp-gradient-bottom, .ytp-gradient-top) { visibility: hidden !important; }`;

  const clock = s => { s = Math.max(0, Math.floor(s)); const two = n => String(n).padStart(2, '0'), h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60; return (h ? `${h}:${two(m)}` : m) + ':' + two(s % 60); };
  const make = (tag, name, ...inner) => { const e = document.createElement(tag); if (name) e.className = name; e.append(...inner); return e; };
  function sign(name) {
    const s = document.createElementNS(NS, 'svg');
    s.setAttribute('viewBox', '0 0 24 24');
    for (const d of [SIGNS[name]].flat()) { const p = document.createElementNS(NS, 'path'); p.setAttribute('d', d); s.append(p); }
    return s;
  }
  function press(name, icon, act, kind) {
    const b = make('button', kind, sign(icon));
    b.ariaLabel = name; b.tabIndex = 0; b.setAttribute('role', 'button');
    b.addEventListener('click', act);
    return b;
  }
  function slide(name, kind, set) {
    const b = make('div', `bar ${kind}`, make('i'), make('b'));
    b.setAttribute('role', 'slider'); b.ariaLabel = name; b.ariaValueMin = '0'; b.ariaValueMax = '100'; b.tabIndex = 0;
    const at = e => { const r = b.getBoundingClientRect(); set(Math.min(1, Math.max(0, (e.clientX - r.x) / r.width))); };
    b.addEventListener('pointerdown', e => { if (e.button === 0) { b.setPointerCapture(e.pointerId); at(e); } });
    b.addEventListener('pointermove', e => { if (b.hasPointerCapture(e.pointerId)) at(e); });
    b.at = v => { b.style.setProperty('--at', v); b.ariaValueNow = String(Math.round(v * 100)); };
    return b;
  }

  function controls(look) {
    const host = make('div'), root = host.attachShadow({ mode: 'closed' });
    const sheet = new CSSStyleSheet(), quiet = new CSSStyleSheet();
    sheet.replaceSync(CSS); quiet.replaceSync(QUIET);
    root.adoptedStyleSheets = [sheet];
    if (player) document.adoptedStyleSheets = [...document.adoptedStyleSheets, quiet];
    // A live stream of YouTube, as its player last told, and when that was. The number of the last question: older answers no longer count.
    let film = null, asked = 0, turn = 0, wait = 0, next = null;
    const live = v => player ? !!player.querySelector('.ytp-time-display.ytp-live') : v.duration === Infinity;
    async function ask(wish) {
      asked = performance.now();
      const mine = ++turn;
      let r = null;
      try { r = await chrome.runtime.sendMessage({ live: wish ?? null }); } catch { /* the extension is gone */ }
      if (mine === turn) { film = r; draw(); }
    }
    /** From where to where one can go, and where it is. */
    function span(v) {
      if (!live(v)) return { from: 0, to: v.duration || 0, at: v.currentTime, can: Number.isFinite(v.duration) };
      if (player) return film ?? { from: 0, to: 0, at: 0, can: false, head: true };
      const r = v.seekable, from = r.length ? r.start(0) : 0, to = r.length ? r.end(r.length - 1) : 0;
      // The newest part is always some seconds behind, and many keep only the last few for going back.
      return { from, to, at: v.currentTime, can: Number.isFinite(to) && to - from > 60, head: to - v.currentTime < 20 };
    }
    /** `wish`: to a time (`at`), some seconds on or back (`by`), or to the newest part (`head`). */
    function go(wish) {
      const v = video();
      if (!v || ad()) return;
      const s = span(v), air = live(v);
      // To the newest part leads a way even where there is none back.
      if (!s.can && !(air && wish.head)) return;
      const to = wish.head ? s.to : Math.min(Math.max(s.from, wish.at ?? s.at + wish.by), air ? s.to : s.to - 0.1);
      if (air && player) {
        // Shown at once. The player is told where the pointer comes to rest, and of several quick steps all together.
        film = { ...s, at: to, head: to === s.to };
        if (wish.by && next?.by) next = { by: next.by + wish.by };
        else if (wish.by && next?.at) next = { at: next.at + wish.by };
        else next = wish;
        turn++;
        clearTimeout(wait);
        asked = Infinity;
        wait = setTimeout(() => { const w = next; next = null; ask(w); }, 120);
      } else if (Number.isFinite(to)) v.currentTime = to;
      draw();
    }
    // How loud the player of YouTube says it is. Its video alone is not asked or told: the player would soon put its own back.
    let tone = null, want = null, again = false, busy = false;
    // Shorts have a player of their own, which is not the one that is filled.
    const voice = () => video()?.closest('.html5-video-player')?.id;
    const loudness = v => (voice() && tone) || { volume: v.volume, muted: v.muted };
    let level = 1;
    /** `wish`: `volume`, `muted`, or both. Without one it only asks. While one is on its way, the newest waits. */
    async function sound(wish) {
      const v = video();
      if (!v) return;
      if (!voice()) { Object.assign(v, wish); return draw(); }
      if (wish) { tone = { ...loudness(v), ...wish }; want = { ...want, ...wish }; draw(); }
      again = true;
      if (busy) return;
      busy = true;
      while (again) {
        const w = want;
        [want, again] = [null, false];
        let r = null;
        try { r = await chrome.runtime.sendMessage({ sound: w, of: voice() }); } catch { /* the extension is gone */ }
        if (!r && w) Object.assign(v, w);
        if (!want) tone = r;
      }
      busy = false;
      draw();
    }
    const changed = e => { if (voice() && e.target === video()) sound(); };
    const jump = s => go({ by: s });
    const ad = () => !!player?.classList.contains('ad-showing');
    const ten = (name, icon, s) => { const b = press(name, icon, () => jump(s)); b.classList.add('jump'); b.append(make('span', 'ten', '10')); return b; };
    const play = press('Pause', 'pause', () => toggle(), 'play solid');
    const loud = press('Mute', 'sound', () => {
      const v = video(), t = v && loudness(v);
      if (!t) return;
      // Pulled down to nothing, it goes back to where it was before.
      if (t.muted || !t.volume) sound(t.volume ? { muted: false } : { volume: level, muted: false });
      else sound({ muted: true });
    });
    const time = make('span', 'time');
    const seek = slide('Position', 'seek', f => { const v = video(), s = v && span(v); if (s) go({ at: s.from + f * (s.to - s.from) }); });
    const air = make('button', 'air', 'Live');
    air.ariaLabel = 'Go to live'; air.tabIndex = 0; air.setAttribute('role', 'button');
    air.addEventListener('click', () => go({ head: true }));
    const volume = slide('Volume', 'volume', f => sound({ volume: f, muted: f === 0 }));
    volume.addEventListener('pointerdown', () => { const v = video(), t = v && loudness(v); if (t?.volume) level = t.volume; }, true);
    const shown = make('div', 'shown', make('div', 'shade'),
      make('div', 'middle', ten('Back 10 seconds', 'back', -10), play, ten('Forward 10 seconds', 'on', 10)),
      make('div', 'low', make('div', 'row', air, time, loud, volume), seek),
      make('div', 'top', press('Back to the tab', 'tab', () => say({ back: true })), press('Close', 'close', () => say({ close: true }))));
    const all = make('div', 'all', make('div', 'ring'), shown);
    const dress = look => {
      all.style.setProperty('--accent', /^#[0-9a-f]{6}$/i.test(look?.accent) ? look.accent : '#4cc2ff');
      // From 0, which is square, to 1. The window is cut to the same shape from outside.
      all.style.setProperty('--round', Number.isFinite(look?.corners) ? Math.min(100, Math.max(0, look.corners)) / 100 : 1);
    };
    dress(look);
    // Everything outside the picture is cut away, the edges of the window with it. So these are the edges.
    const E = 7, C = 16;
    for (const [way, css] of Object.entries({
      n: `left:${C}px;right:${C}px;top:0;height:${E}px;cursor:ns-resize`, s: `left:${C}px;right:${C}px;bottom:0;height:${E}px;cursor:ns-resize`,
      w: `top:${C}px;bottom:${C}px;left:0;width:${E}px;cursor:ew-resize`, e: `top:${C}px;bottom:${C}px;right:0;width:${E}px;cursor:ew-resize`,
      nw: `left:0;top:0;width:${C}px;height:${C}px;cursor:nwse-resize`, se: `right:0;bottom:0;width:${C}px;height:${C}px;cursor:nwse-resize`,
      ne: `right:0;top:0;width:${C}px;height:${C}px;cursor:nesw-resize`, sw: `left:0;bottom:0;width:${C}px;height:${C}px;cursor:nesw-resize`,
    })) {
      const e = make('div', 'edge');
      e.style.cssText = css;
      e.addEventListener('pointerdown', p => { if (p.button === 0) say({ drag: way }); });
      all.append(e);
    }
    root.append(all);
    document.documentElement.append(host);
    host.setAttribute('popover', 'manual');
    host.showPopover();

    let icon = '', sleep = 0;
    function draw() {
      const v = video();
      if (!v || icon && !all.classList.contains('awake') && !shown.matches(':focus-within')) return;
      const { volume: high, muted } = loudness(v), silent = muted || high === 0, now = `${v.paused}${silent}`;
      all.classList.toggle('ad', ad());
      const onAir = live(v), s = span(v);
      if (onAir && player && performance.now() - asked > 1000) ask();
      all.classList.toggle('live', onAir);
      all.classList.toggle('head', !!s.head);
      all.classList.toggle('fixed', onAir && !s.can);
      time.textContent = !onAir ? `${clock(s.at)} / ${clock(s.to)}` : s.head ? '' : `-${clock(s.to - s.at)}`;
      seek.at(s.head ? 1 : (s.at - s.from) / (s.to - s.from || 1));
      volume.at(silent ? 0 : high);
      if (now === icon) return;
      icon = now;
      play.replaceChildren(sign(v.paused ? 'play' : 'pause'));
      play.ariaLabel = v.paused ? 'Play' : 'Pause';
      loud.replaceChildren(sign(silent ? 'mute' : 'sound'));
      loud.ariaLabel = silent ? 'Unmute' : 'Mute';
    }
    const rest = () => all.classList.remove('awake');
    const wake = () => {
      const was = all.classList.contains('awake');
      all.classList.add('awake');
      if (!was) draw();
      clearTimeout(sleep);
      sleep = setTimeout(rest, 2200);
    };
    const leave = e => { if (!e.relatedTarget) rest(); };
    const news = ['timeupdate', 'volumechange', 'durationchange', 'seeked'];
    addEventListener('pointermove', wake, true);
    document.addEventListener('pointerout', leave, true);
    for (const n of news) document.addEventListener(n, draw, true);
    document.addEventListener('volumechange', changed, true);
    draw();
    sound();
    return {
      host, draw, dress,
      raise() { if (host.matches(':popover-open')) host.hidePopover(); host.showPopover(); },
      end() {
        clearTimeout(sleep);
        clearTimeout(wait);
        removeEventListener('pointermove', wake, true);
        document.removeEventListener('pointerout', leave, true);
        for (const n of news) document.removeEventListener(n, draw, true);
        document.removeEventListener('volumechange', changed, true);
        document.adoptedStyleSheets = document.adoptedStyleSheets.filter(s => s !== quiet);
        host.remove();
      },
    };
  }

  /** Mantel looks different now. */
  const dress = look => { colours = look; layer?.dress(look); };

  self.__mantel = { tell: () => { told = null; tell(); }, size: () => { const v = best(); return v ? area(v) + (v.paused ? 0 : 1e9) : 0; }, fill, empty, dress };
  tell();
})();
