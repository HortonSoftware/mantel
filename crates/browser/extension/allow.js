// The two things that the person may allow or take back. The browser asks once more before it allows one.
const WANTS = { downloads: { permissions: ['downloads'] }, sites: { origins: ['<all_urls>'] } };
const show = async () => { for (const id in WANTS) document.getElementById(id).checked = await chrome.permissions.contains(WANTS[id]); };
for (const id in WANTS) document.getElementById(id).addEventListener('change', async e => {
  // At once: the browser only listens to this while it is a press.
  await (e.target.checked ? chrome.permissions.request(WANTS[id]) : chrome.permissions.remove(WANTS[id])).catch(() => {});
  await show();
});
chrome.permissions.onAdded.addListener(show);
chrome.permissions.onRemoved.addListener(show);
show();
