// What the browser is downloading, for the bar of Mantel. Only once the person has allowed it, see allow.html.
// To Mantel goes where a file is saved and how far it is. No address, and nothing of a private window.
(() => {
  const HOST = 'mantel.downloads';
  const MOST = 40;
  let port = null;
  /** Somebody looks at it. How far it is then has to be asked for, because the browser announces everything but that. */
  let may = false, look = false, clock = 0, soon = 0, hooked = false;
  /** The window that asks. */
  let asking;
  /** The last list, so that nothing is said twice. */
  let said = '';

  const say = m => { try { port?.postMessage(m); } catch { /* it is just closing */ } };
  const api = () => chrome.downloads;
  /** Nothing is wrong with it, or somebody has said that it may stay. */
  const fine = d => ['safe', 'accepted', 'allowlistedByPolicy', 'deepScannedSafe'].includes(d.danger);
  /** One without a name is still being asked about by the browser. */
  const ours = d => !d.incognito && d.filename;
  const short = d => ({
    id: d.id, path: d.filename.length < 1000 ? d.filename : d.filename.slice(-1000), got: d.bytesReceived, all: Math.max(d.totalBytes, d.fileSize ?? -1),
    paused: d.paused, asks: !fine(d), more: d.canResume,
  });

  async function tell() {
    clearTimeout(clock);
    clearTimeout(soon);
    clock = soon = 0;
    if (!port || !may) return;
    const list = (await api().search({ state: 'in_progress' }).catch(() => [])).filter(ours).slice(0, MOST);
    const text = JSON.stringify(list.map(short));
    const runs = look && list.some(d => !d.paused);
    // One that stands still is said again: only so it is known that nothing arrives.
    if (runs || text !== said) say({ list: JSON.parse(said = text) });
    if (runs && !clock) clock = setTimeout(tell, 1000);
  }
  /** Several things happen to a download at once. */
  const later = () => { soon ||= setTimeout(tell, 80); };

  /** The browser has these events only once it is allowed. */
  function hook() {
    if (hooked || !api()) return;
    hooked = true;
    api().onCreated.addListener(later);
    api().onErased.addListener(later);
    api().onChanged.addListener(async change => {
      const state = change.state?.current;
      if (state === 'complete' || state === 'interrupted') {
        const [d] = await api().search({ id: change.id });
        const stopped = change.error?.current?.startsWith('USER_');
        if (d && ours(d) && !stopped) say({ end: { ...short(d), ok: state === 'complete' } });
      }
      later();
    });
  }
  async function allowed() {
    may = await chrome.permissions.contains({ permissions: ['downloads'] });
    hook();
    said = '';
    say({ allowed: may });
    tell();
  }

  /** Asked twice, it is still one window. */
  async function ask() {
    if (asking && await chrome.windows.update(await asking, { focused: true }).catch(() => null)) return;
    asking = chrome.windows.create({ url: 'allow.html', type: 'popup', focused: true, width: 380, height: 220 }).then(w => w.id, () => 0);
  }
  async function heard(m) {
    if (m.do === 'hello') { chrome.alarms.clear('downloads'); allowed(); inTurn(renew); }
    if (m.do === 'look') { look = m.on; tell(); }
    if (m.do === 'ask') ask();
    if (['pause', 'resume', 'cancel'].includes(m.do) && may) {
      // It may be over meanwhile. Then the list says so.
      await api()[m.do](m.id).catch(() => {});
      later();
    }
  }
  function connect() {
    if (port) return;
    port = chrome.runtime.connectNative(HOST);
    port.onMessage.addListener(heard);
    port.onDisconnect.addListener(() => {
      // Mantel is off, or has no such module. Reading the error keeps it out of the list of the browser.
      void chrome.runtime.lastError;
      [port, look] = [null, false];
      chrome.alarms.create('downloads', { periodInMinutes: 0.5 });
    });
  }
  chrome.permissions.onAdded.addListener(allowed);
  chrome.permissions.onRemoved.addListener(allowed);
  chrome.alarms.onAlarm.addListener(connect);
  chrome.runtime.onStartup.addListener(connect);
  chrome.runtime.onInstalled.addListener(connect);
  hook();
  connect();
  // For tests: what the alarm does after half a minute.
  self.downloads = { connect };
})();
