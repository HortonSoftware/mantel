// The mini player. The downloads have a file and a connection of their own.
importScripts('downloads.js');
// Finds the tab whose video plays, moves it into a small window of its own when Mantel says so, and puts it back where it was.
// Mantel dresses that window from outside. Whatever ends, the tab goes home: see `lost` and `recover`.
// To Mantel goes: whether there is a video, its shape, and what the person does with the small window. No address, no title.
const HOST = 'mantel.miniplayer';
let port = null;
/** Frames with a playing video, by tab, and since when. */
const playing = new Map();
/** The last answer, so that nothing is said twice. */
let said = null;
/** One thing after the other: two moves of the same tab at once would lose its place. */
let turn = Promise.resolve();
const inTurn = f => (turn = turn.then(f, f));

const say = m => { try { port?.postMessage(m); } catch { /* it is just closing */ } };
const saved = async () => (await chrome.storage.local.get('home')).home;
const keep = home => chrome.storage.local.set({ home });
/** Addresses are only kept as this. */
const hash = async text => btoa(String.fromCharCode(...new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text || '')))));
/** Our script in every frame of the tab that we may see. */
const inject = tabId => chrome.scripting.executeScript({ target: { tabId, allFrames: true }, files: ['page.js'] }).catch(() => {});
const run = (tabId, func, args = []) => chrome.scripting.executeScript({ target: { tabId, allFrames: true }, func, args }).catch(() => []);
/** Only a tab that makes a sound is looked into. */
const heard = tab => tab.audible;

// --- what can be taken ---

function tell() {
  const can = playing.size > 0;
  if (can !== said) say({ can: said = can });
}
function plays(tabId, frameId, on) {
  const frames = playing.get(tabId)?.frames ?? new Set();
  on ? frames.add(frameId) : frames.delete(frameId);
  if (!frames.size) playing.delete(tabId);
  else playing.set(tabId, { frames, since: playing.get(tabId)?.since ?? Date.now() });
  tell();
}
async function look() {
  for (const tab of await chrome.tabs.query({})) if (heard(tab)) await inject(tab.id);
}
/** The one in front, else the one that began last. */
async function pick() {
  const front = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
  if (front.length && playing.has(front[0].id)) return front[0].id;
  return [...playing].sort((a, b) => b[1].since - a[1].since)[0]?.[0];
}

// --- out ---

async function take(m) {
  if (await saved()) return;
  const id = await pick();
  if (id === undefined) return say({ no: 'No video is playing.' });
  const tab = await chrome.tabs.get(id);
  const all = await chrome.tabs.query({ windowId: tab.windowId });
  const at = all.findIndex(t => t.id === id);
  const from = await chrome.windows.get(tab.windowId);
  const group = tab.groupId === -1 ? null : await chrome.tabGroups.get(tab.groupId);
  const home = {
    tab: id, window: tab.windowId, index: tab.index, pinned: tab.pinned, active: tab.active,
    prev: all[at - 1]?.id, next: all[at + 1]?.id,
    group: group && { id: group.id, title: group.title, color: group.color, collapsed: group.collapsed },
    rect: { left: from.left, top: from.top, width: from.width, height: from.height }, state: from.state,
    page: await hash(tab.url), look: m.look,
  };
  // Before the move: if anything fails from here on, it is known where the tab belongs.
  await keep(home);
  await chrome.storage.session.set({ live: true });
  try {
    await inject(id);
    const small = await chrome.windows.create({ tabId: id, type: 'popup', focused: false, left: m.x, top: m.y, width: m.w, height: m.h });
    home.small = small.id;
    // Which tab Chrome shows there now. If it still is that one later, nobody has chosen another.
    home.stood = (await chrome.tabs.query({ windowId: home.window, active: true }).catch(() => []))[0]?.id;
    await keep(home);
    const ratio = await fill(id, m.look);
    if (!ratio) throw Error('The video is not there any more.');
    say({ out: true, ratio });
  } catch (e) {
    await back();
    say({ no: String(e.message ?? e) });
  }
}
/** The best video of all frames fills the window; the frames around it do the same to their part. */
async function fill(tabId, look) {
  const found = await run(tabId, () => self.__mantel?.size() ?? 0);
  const best = found.filter(f => f.result).sort((a, b) => b.result - a.result)[0];
  if (!best) return null;
  const r = await chrome.scripting.executeScript({ target: { tabId, frameIds: [best.frameId] }, func: look => self.__mantel.fill(look), args: [look ?? null] });
  return r[0]?.result;
}

/** Mantel looks different now. It is kept as well, for when the page loads again. */
async function dress(look) {
  const home = await saved();
  if (!home) return;
  await keep({ ...home, look });
  await run(home.tab, look => self.__mantel?.dress?.(look), [look ?? null]);
}

// --- home ---

/** After a restart of Chrome all numbers are new. The tab is known by its page then, among the small windows. */
async function found(home) {
  const live = (await chrome.storage.session.get('live')).live;
  const same = await chrome.tabs.get(home.tab).catch(() => null);
  // Only the extension may have started again: then the numbers are still good.
  if (live || (same && await hash(same.url) === home.page)) return same;
  for (const w of await chrome.windows.getAll({ populate: true, windowTypes: ['popup'] })) {
    for (const t of w.tabs) {
      if (await hash(t.url || t.pendingUrl) !== home.page) continue;
      const [first] = await chrome.windows.getAll({ windowTypes: ['normal'] });
      const group = home.group && (await chrome.tabGroups.query({ title: home.group.title ?? '', color: home.group.color }))[0];
      Object.assign(home, { tab: t.id, window: first?.id ?? -1, prev: undefined, next: undefined, stood: undefined });
      if (group) home.group.id = group.id;
      return t;
    }
  }
  return null;
}
async function back({ show = false, pause = false } = {}) {
  const home = await saved();
  if (!home) return;
  const tab = await found(home);
  if (!tab) {
    await chrome.storage.local.remove('home');
    return say({ home: true });
  }
  const id = home.tab;
  await run(id, pause => self.__mantel?.empty(pause), [pause]);
  let window = await chrome.windows.get(home.window).catch(() => null);
  if (window?.type === 'normal') {
    const all = await chrome.tabs.query({ windowId: window.id });
    const now = t => all.find(a => a.id === t)?.index;
    const beside = now(home.next) ?? (now(home.prev) === undefined ? Math.min(home.index, all.length) : now(home.prev) + 1);
    const active = all.find(a => a.active)?.id;
    // Chrome lets no tab between two of a group that it does not belong to. So it goes to the end, joins, and then takes its place.
    const joins = home.group || home.pinned;
    await chrome.tabs.move(id, { windowId: window.id, index: joins ? -1 : beside }).catch(() => chrome.tabs.move(id, { windowId: window.id, index: -1 }));
    if (home.pinned) await chrome.tabs.update(id, { pinned: true });
    if (home.group) await join(id, home, window.id);
    if (joins) await chrome.tabs.move(id, { index: beside }).catch(() => {});
    // Somebody who has gone on to another tab meanwhile stays there.
    if (show || (home.active && (home.stood === undefined || active === home.stood))) await chrome.tabs.update(id, { active: true });
  } else {
    window = await chrome.windows.create({ tabId: id, type: 'normal', focused: false, ...home.rect });
    if (home.state === 'maximized') await chrome.windows.update(window.id, { state: 'maximized' });
    if (home.pinned) await chrome.tabs.update(id, { pinned: true });
    if (home.group) await join(id, home, window.id);
  }
  await chrome.storage.local.remove('home');
  if (show) await chrome.windows.update(window.id, { focused: true });
  say({ home: true });
}
/** A group that had only this tab is gone, so it is made again. */
async function join(id, home, windowId) {
  const there = await chrome.tabGroups.get(home.group.id).catch(() => null);
  const group = await chrome.tabs.group({ tabIds: [id], ...(there ? { groupId: there.id } : { createProperties: { windowId } }) });
  if (!there) await chrome.tabGroups.update(group, { title: home.group.title ?? '', color: home.group.color, collapsed: home.group.collapsed });
}

// --- Mantel ---

/** Mantel was updated while the browser was open: what lies in the folder is newer than what runs. */
async function renew() {
  const there = await fetch(chrome.runtime.getURL('manifest.json')).then(r => r.json()).catch(() => null);
  if (there && there.version !== chrome.runtime.getManifest().version && !await saved()) chrome.runtime.reload();
}
function connect() {
  if (port) return;
  const p = port = chrome.runtime.connectNative(HOST);
  said = null;
  p.onMessage.addListener(m => {
    if (m.do === 'hello') { chrome.alarms.clear('dial'); tell(); inTurn(renew); }
    if (m.do === 'take') inTurn(() => take(m));
    if (m.do === 'look') inTurn(() => dress(m.look));
    if (m.do === 'back') inTurn(() => back());
  });
  p.onDisconnect.addListener(() => {
    // Mantel is off or has died. Reading the error keeps it out of the list of Chrome.
    void chrome.runtime.lastError;
    port = null;
    chrome.alarms.create('dial', { periodInMinutes: 0.5 });
    inTurn(() => back());
  });
}
/** Out from an earlier life of this worker: Chrome or the extension has been started again meanwhile. */
const recover = () => inTurn(() => back());

/**
 * Runs in the page itself, since only the player of YouTube knows how far back a live stream goes and whether it may be moved in: its
 * video says it ends an hour from now. `wish`: `at` a time, `by` some seconds from
 * where it is now, or to the newest part (`head`). Null only asks.
 */
const stream = wish => {
  try {
    const p = document.querySelector('#movie_player');
    if (wish) {
      const s = p.getProgressState();
      if (wish.head) p.seekTo(s.seekableEnd, true);
      else p.seekTo(Math.min(Math.max(s.seekableStart, wish.at ?? s.current + wish.by), s.seekableEnd), true);
    }
    const s = p.getProgressState();
    return { from: s.seekableStart, to: s.seekableEnd, at: s.current, can: s.allowSeeking === true, head: s.isAtLiveHead === true };
  } catch { return null; }
};
/**
 * Runs in the page itself too: the player of YouTube keeps how loud it is, and writes that into its video again whenever it loads
 * something. `id`: of that player. `wish`: `volume` from 0 to 1, `muted`, or both. Null only asks.
 */
const sound = (wish, id) => {
  try {
    const p = document.getElementById(id);
    if (wish && 'volume' in wish) p.setVolume(Math.round(wish.volume * 100));
    if (wish && 'muted' in wish) wish.muted ? p.mute() : p.unMute();
    return { volume: p.getVolume() / 100, muted: p.isMuted() };
  } catch { return null; }
};
chrome.runtime.onMessage.addListener((m, from, answer) => {
  if (from.id !== chrome.runtime.id || !from.tab) return;
  const ask = (func, ...args) => {
    chrome.scripting.executeScript({ target: { tabId: from.tab.id, frameIds: [from.frameId] }, world: 'MAIN', func, args })
      .then(r => answer(r[0]?.result ?? null), () => answer(null));
    // The answer comes later.
    return true;
  };
  if ('live' in m) {
    const w = m.live, wish = w?.head ? { head: true } : Number.isFinite(w?.at) ? { at: w.at } : Number.isFinite(w?.by) ? { by: w.by } : null;
    return ask(stream, wish);
  }
  if ('sound' in m) {
    const w = m.sound, wish = {};
    if (Number.isFinite(w?.volume)) wish.volume = Math.min(1, Math.max(0, w.volume));
    if (typeof w?.muted === 'boolean') wish.muted = w.muted;
    return ask(sound, Object.keys(wish).length ? wish : null, String(m.of));
  }
  if ('playing' in m) return plays(from.tab.id, from.frameId, m.playing);
  inTurn(async () => {
    if ((await saved())?.tab !== from.tab.id) return;
    if (m.back) await back({ show: true });
    if (m.close) await back({ pause: true });
    if (m.drag) say({ drag: m.drag });
    if (m.ratio) say({ ratio: m.ratio });
  });
});
// A page holds this open to notice when the extension is gone.
chrome.runtime.onConnect.addListener(() => {});
chrome.tabs.onUpdated.addListener((id, change, tab) => {
  // Not when it says "loading": YouTube does that while it plays. A page that leaves says so itself.
  if ((change.audible || change.status === 'complete') && heard(tab)) inject(id);
  if (change.audible) connect();
  if (change.url || change.status === 'complete') inTurn(async () => {
    const home = await saved();
    if (home?.tab !== id) return;
    if (change.url) await keep({ ...home, page: await hash(change.url) });
    if (change.status === 'complete') { await inject(id); await fill(id, home.look); }
  });
});
chrome.tabs.onRemoved.addListener(id => {
  if (playing.delete(id)) tell();
  inTurn(async () => {
    if ((await saved())?.tab !== id) return;
    await chrome.storage.local.remove('home');
    say({ home: true });
  });
});
// A small window that Chrome brings back only after this worker has looked.
chrome.windows.onCreated.addListener(w => { if (w.type === 'popup') setTimeout(() => inTurn(async () => { if (await saved() && !(await chrome.storage.session.get('live')).live) await back(); }), 1500); });
chrome.alarms.onAlarm.addListener(connect);
chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(connect);
recover();
connect();
look();
