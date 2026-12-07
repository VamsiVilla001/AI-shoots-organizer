// Screenshot a page for a Jev UI review (see CLAUDE.md, "Jev and Laya").
//   node tools/jev/shot.js <url|file://path> <out.png> [--size 1600x900] [--wait 4000] [--scale fit]
//                          [--eval "<js run in the page before the shot>"] [--after 800]
// Starts Chrome with a throwaway profile, opens the page, waits for it to settle, saves a PNG
// and closes. It waits a fixed time instead of for "network idle", since some pages keep a live
// connection open. --eval opens the state to review (e.g. click a tab, or scroll a section into
// view: the shot follows the scroll position) and whatever it returns
// is printed as JSON; --after is the wait after it. The PNG is scaled to fit what Jev takes
// (300-1536 px a side) unless --scale says otherwise. Static pages such as docs/architecture
// work directly from a file:// URL. The Tauri app itself does not render in a plain browser
// (it needs its backend), so it needs a stand-in for `invoke` before it can be shot this way.
const { spawn } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args.splice(i, 2)[1] : fallback;
};
const [width, height] = flag('size', '1600x900').split('x').map(Number);
const waitMs = Number(flag('wait', 4000));
const scaleArg = flag('scale', 'fit');
const scale = scaleArg === 'fit' ? Math.min(1, 1536 / Math.max(width, height)) : Number(scaleArg);
const evalJs = flag('eval', null);
const afterMs = Number(flag('after', 800));
const [url, out] = args;
if (!url || !out || !width || !height) {
  console.error('Usage: node tools/jev/shot.js <url> <out.png> [--size 1600x900] [--wait 4000] [--scale fit] [--eval "<js>"] [--after 800]');
  process.exit(2);
}
if (Math.min(width, height) * scale < 300) {
  console.error(`Note: ${Math.round(width * scale)}x${Math.round(height * scale)} is under the 300 px a side Jev takes.`);
}
const CHROME = process.env.IXG_BROWSER || [
  'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
  'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
  '/usr/bin/google-chrome',
].find((p) => fs.existsSync(p));
if (!CHROME) throw new Error('No Chrome found: set IXG_BROWSER to its path');

const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'skwad-jev-shot-'));
const chrome = spawn(CHROME, [
  `--user-data-dir=${profile}`,
  // Started from an administrator shell, Chrome on Windows relaunches itself without those
  // rights and this one exits at once, taking the DevTools pipe with it.
  '--do-not-de-elevate',
  '--headless=new',
  '--remote-debugging-pipe',
  '--no-first-run',
  '--no-default-browser-check',
  '--hide-scrollbars',
  `--window-size=${width},${height}`,
], { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] });

let nextId = 1;
const pending = new Map();
let buffer = '';
chrome.stdio[4].on('data', (chunk) => {
  buffer += chunk;
  let end;
  while ((end = buffer.indexOf('\0')) >= 0) {
    const msg = JSON.parse(buffer.slice(0, end));
    buffer = buffer.slice(end + 1);
    const wait = msg.id && pending.get(msg.id);
    if (!wait) continue;
    pending.delete(msg.id);
    if (msg.error) wait.reject(new Error(msg.error.message));
    else wait.resolve(msg.result);
  }
});
const send = (method, params = {}, sessionId) => new Promise((resolve, reject) => {
  const id = nextId++;
  pending.set(id, { resolve, reject });
  chrome.stdio[3].write(`${JSON.stringify({ id, method, params, sessionId })}\0`);
});
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function main() {
  const { targetId } = await send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true });
  await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: width < 768 }, sessionId);
  await send('Page.enable', {}, sessionId);
  await send('Page.navigate', { url }, sessionId);
  // A page in the background gets no animation frames, and a script waiting on one would hang.
  await sleep(waitMs);
  if (evalJs) {
    const res = await send('Runtime.evaluate', { expression: evalJs, awaitPromise: true, returnByValue: true }, sessionId);
    if (res.exceptionDetails) throw new Error(`--eval failed: ${res.exceptionDetails.exception?.description || res.exceptionDetails.text}`);
    // What the script returns is printed, for measuring a page (positions, counts, timings).
    if (res.result?.value !== undefined && res.result.value !== true) console.log(JSON.stringify(res.result.value));
    await sleep(afterMs);
  }
  // The clip is in page coordinates, so a page scrolled by --eval needs its scroll offset or the
  // shot would always show the top.
  const pos = await send('Runtime.evaluate', { expression: '({x: window.scrollX, y: window.scrollY})', returnByValue: true }, sessionId);
  const { x: sx = 0, y: sy = 0 } = pos.result?.value || {};
  const shot = await send('Page.captureScreenshot', {
    format: 'png',
    clip: { x: sx, y: sy, width, height, scale },
  }, sessionId);
  fs.mkdirSync(path.dirname(path.resolve(out)), { recursive: true });
  fs.writeFileSync(out, Buffer.from(shot.data, 'base64'));
  console.log(`${out} ${Math.round(width * scale)}x${Math.round(height * scale)}`);
}

const close = async () => {
  const exited = new Promise((r) => chrome.once('exit', r));
  chrome.kill();
  await Promise.race([exited, sleep(3000)]);
  fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
};
const timer = setTimeout(() => { console.error('Timed out'); close().then(() => process.exit(1)); }, waitMs + afterMs + 90000); // room for an --eval that waits on the page (players starting)
main()
  .then(close, async (err) => { console.error(err.message); await close(); process.exitCode = 1; })
  .finally(() => clearTimeout(timer));
