// Ask Jev (TypeSafe, jev-latest) and Laya (local) to review SKWAD Media Organiser work. See CLAUDE.md, "Jev and Laya".
// This project runs its own Laya (scripts/laya-start.ps1) on a free port chosen at start and recorded in
// .data/jev/laya/laya.json, so it can never clash with SKWAD Wall's Laya or any other program.
//   node tools/jev/ask.js <request.json>          both reviewers; Jev decides, Laya is the second opinion
//   node tools/jev/ask.js <request.json> --jev    Jev only        --laya   Laya only
//
// Request: {"state": <facts, measured or read from code, not plans>,
//           "assets": {"SHOT1": {"file": "shot.png"}},      optional; "SHOT1" placed in state stands for the image
//           "questions": {"<name>": {"type": "noul" | "choice" | "score" | "box", "instructions": "...",
//                                    "criteria": ..., "expect": ...}}}
//   noul    yes/no, answered as P(yes); optional criteria {"true": "...", "false": "..."}
//   choice  criteria {"label": "when it applies", ...}
//   score   criteria ["worst level", ..., "best level"] (ordered; the score is the expected level)
//   box     where something is in the screenshot (Jev only)
//   expect  makes it a control with a known answer: "yes"/"no", a choice label, or a score level number.
//           A reviewer that gets a control wrong isn't trusted for the rest of that request.
// Writes <request>.answers.json beside the request. Never prints the Jev key.
// Env: JEV_KEY_FILE (default D:\Project KK\secrets\jev.txt), JEV_MODEL (jev-latest), LAYA_URL (overrides the
//      recorded address, e.g. to use a Laya started by hand), LAYA_MODEL (english).
const fs = require('fs');
const path = require('path');

const args = process.argv.slice(2);
const only = args.includes('--jev') ? 'jev' : args.includes('--laya') ? 'laya' : null;
const file = args.find((a) => !a.startsWith('--'));
if (!file) {
  console.error('Usage: node tools/jev/ask.js <request.json> [--jev | --laya]');
  process.exit(2);
}
const req = JSON.parse(fs.readFileSync(file, 'utf8'));
const questions = req.questions || {};
const names = Object.keys(questions);
if (!names.length) throw new Error('The request has no questions');

const KEY_FILE = process.env.JEV_KEY_FILE || 'D:\\Project KK\\secrets\\jev.txt';
// Where Laya is. There is no default port: laya-start.ps1 picks a free one and records { pid, port }. A record
// whose process has gone is stale (a crash, a reboot) and is ignored rather than trusted, since the port may
// belong to some other program by now.
function layaUrl() {
  if (process.env.LAYA_URL) return process.env.LAYA_URL.replace(/\/$/, '');
  const stateFile = path.join(__dirname, '..', '..', '.data', 'jev', 'laya', 'laya.json');
  try {
    const { pid, port } = JSON.parse(fs.readFileSync(stateFile, 'utf8').replace(/^﻿/, ''));
    process.kill(pid, 0); // signal 0 only checks the process exists; it throws when it doesn't
    return `http://127.0.0.1:${port}`;
  } catch {
    return '';
  }
}
const LAYA = layaUrl();
const TIMEOUT_MS = 180000;
const IMG_MIN = 300; // each side; what Jev accepted when tested on 11 Nov 2026
const IMG_MAX = 1536;

function jevKey() {
  if (!fs.existsSync(KEY_FILE)) return '';
  const raw = fs.readFileSync(KEY_FILE, 'utf8').trim();
  const m = raw.match(/[:=]\s*(\S+)$/);
  return m ? m[1] : raw;
}

function pngSize(buf) {
  return buf.slice(1, 4).toString() === 'PNG' ? { w: buf.readUInt32BE(16), h: buf.readUInt32BE(20) } : null;
}

// Images: read the files, check the size Jev takes.
const assets = {};
const sizes = {};
for (const [ph, a] of Object.entries(req.assets || {})) {
  if (a.data_base64) { assets[ph] = a; continue; }
  const p = path.resolve(path.dirname(file), a.file);
  const buf = fs.readFileSync(p);
  const size = pngSize(buf);
  if (size) {
    sizes[ph] = size;
    if (Math.min(size.w, size.h) < IMG_MIN || Math.max(size.w, size.h) > IMG_MAX) {
      console.error(`${a.file} is ${size.w}x${size.h}: Jev takes ${IMG_MIN}-${IMG_MAX} px a side. Retake it with tools/jev/shot.js (it fits by default).`);
      process.exit(2);
    }
  }
  assets[ph] = { type: 'image', format: path.extname(p).slice(1).toLowerCase().replace('jpg', 'jpeg'), data_base64: buf.toString('base64') };
}
const hasImages = Object.keys(assets).length > 0;

const strip = (q) => Object.fromEntries(Object.entries(q).filter(([k]) => !['expect', 'family', 'note'].includes(k)));

async function post(url, body, headers) {
  const ctl = new AbortController();
  const t = setTimeout(() => ctl.abort(), TIMEOUT_MS);
  try {
    const res = await fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/json', ...headers }, body: JSON.stringify(body), signal: ctl.signal });
    const text = await res.text();
    if (!res.ok) return { error: `HTTP ${res.status} ${text.slice(0, 300)}` };
    return JSON.parse(text);
  } catch (err) {
    return { error: err.name === 'AbortError' ? 'timed out' : err.cause?.code || err.message };
  } finally {
    clearTimeout(t);
  }
}

async function askJev() {
  const key = jevKey();
  if (!key) return { error: `no Jev key at ${KEY_FILE} (set JEV_KEY_FILE)` };
  const qs = Object.fromEntries(names.map((n) => [n, strip(questions[n])]));
  const headers = { Authorization: `Bearer ${key}` };
  if (hasImages || names.some((n) => questions[n].type === 'box')) headers['TypeSafe-Danger-Zone-Images'] = 'true';
  const body = { model: process.env.JEV_MODEL || 'jev-latest', state: req.state, questions: qs };
  if (hasImages) body.assets = assets;
  return post('https://api.typesafe.ai/v1/systemone', body, headers);
}

async function askLaya() {
  if (hasImages) return { skipped: "Laya is text only and can't see the screenshot" };
  const textNames = names.filter((n) => questions[n].type !== 'box');
  if (!textNames.length) return { skipped: 'only box questions' };
  if (!LAYA) return { error: "Laya isn't running (start it: powershell -File scripts/laya-start.ps1)" };
  const qs = Object.fromEntries(textNames.map((n) => [n, strip(questions[n])]));
  const res = await post(`${LAYA}/v1/systemone`, { model: process.env.LAYA_MODEL || 'english', state: req.state, questions: qs }, {});
  if (res.error && /ECONNREFUSED|fetch failed/.test(res.error)) {
    res.error = `Laya isn't running at ${LAYA} (start it: see CLAUDE.md)`;
  }
  return res;
}

// The top answer of one reviewer to one question, in a comparable form.
function top(ans, q) {
  if (!ans) return null;
  if (ans.type === 'noul') return { label: ans.noul >= 0.5 ? 'yes' : 'no', p: ans.noul >= 0.5 ? ans.noul : 1 - ans.noul, text: `${ans.noul >= 0.5 ? 'yes' : 'no'} (P yes ${ans.noul.toFixed(2)})`, unsure: ans.noul > 0.3 && ans.noul < 0.7 };
  if (ans.type === 'choice') {
    const p = ans.probabilities?.[ans.choice] ?? ans.confidence;
    return { label: ans.choice, p, text: `${ans.choice} ${p.toFixed(2)}`, unsure: p < 0.6 };
  }
  if (ans.type === 'score') {
    const probs = ans.probabilities || {};
    const best = Object.keys(probs).sort((a, b) => probs[b] - probs[a])[0];
    const levels = (q.criteria || []).length - 1;
    const lvl = ans.legend?.[best] ?? best;
    return { label: String(best), p: probs[best], text: `${ans.score.toFixed(2)}/${levels} (most likely "${lvl}" ${(probs[best] ?? 0).toFixed(2)})`, unsure: (probs[best] ?? 0) < 0.5 };
  }
  if (ans.type === 'box') {
    const b = ans.box;
    const ph = Object.keys(sizes)[0];
    const px = ph ? ` = x ${Math.round(b.left * sizes[ph].w)}-${Math.round(b.right * sizes[ph].w)}, y ${Math.round(b.top * sizes[ph].h)}-${Math.round(b.bottom * sizes[ph].h)} px` : '';
    return { label: 'box', p: ans.confidence ?? 0, text: `top ${b.top} bottom ${b.bottom} left ${b.left} right ${b.right}${px} (conf ${(ans.confidence ?? 0).toFixed(2)})`, unsure: (ans.confidence ?? 1) < 0.5 };
  }
  return { label: '?', p: 0, text: JSON.stringify(ans).slice(0, 60), unsure: true };
}

function answersOf(res) {
  return res && res.answers ? res.answers : null;
}

function controls(res) {
  const ans = answersOf(res);
  const out = { right: 0, total: 0, missed: [] };
  if (!ans) return out;
  for (const n of names) {
    const q = questions[n];
    if (q.expect === undefined || !ans[n]) continue;
    out.total++;
    const t = top(ans[n], q);
    const ok = String(t.label) === String(q.expect);
    if (ok) out.right++;
    else out.missed.push(`${n} (said ${t.label}, expected ${q.expect})`);
  }
  return out;
}

(async () => {
  const [jev, laya] = await Promise.all([
    only === 'laya' ? { skipped: '--laya' } : askJev(),
    only === 'jev' ? { skipped: '--jev' } : askLaya(),
  ]);
  const cj = controls(jev);
  const cl = controls(laya);
  const trustJev = !!answersOf(jev) && cj.missed.length === 0;
  const trustLaya = !!answersOf(laya) && cl.missed.length === 0;

  const status = (who, res, c) => {
    if (res.skipped) return `${who}: skipped (${res.skipped})`;
    if (res.error) return `${who}: unavailable (${res.error})`;
    const ctl = c.total ? `, controls ${c.right}/${c.total}${c.missed.length ? ` MISSED ${c.missed.join('; ')}: not trusted for this request` : ''}` : ', no control questions';
    return `${who}: ${res.model}${ctl}`;
  };
  console.log(status('Jev', jev, cj));
  console.log(status('Laya', laya, cl));
  if (!names.some((n) => questions[n].expect !== undefined)) {
    console.log('Note: add a control question with a known answer ("expect") so a reviewer answering blindly is caught.');
  }
  console.log('');

  const verdicts = {};
  const rows = [];
  for (const n of names) {
    const q = questions[n];
    const j = answersOf(jev)?.[n] ? top(answersOf(jev)[n], q) : null;
    const l = answersOf(laya)?.[n] ? top(answersOf(laya)[n], q) : null;
    const flags = [];
    let verdict = null;
    let by = null;
    if (q.expect !== undefined) flags.push('control');
    if (trustJev && j) { verdict = j; by = 'jev'; } else if (trustLaya && l) { verdict = l; by = 'laya'; if (!only) flags.push('FALLBACK to Laya'); }
    if (!verdict) flags.push('ASK USER: no trusted answer');
    else if (verdict.unsure) flags.push('UNSURE');
    if (verdict && by === 'jev' && trustLaya && l && l.label !== j.label && l.p >= 0.6 && q.type !== 'score') flags.push(`SPLIT: Laya says ${l.label}`);
    if (verdict && by === 'jev' && trustLaya && l && q.type === 'score' && Math.abs(Number(l.label) - Number(j.label)) >= 1 && l.p >= 0.6) flags.push(`SPLIT: Laya's level ${l.label}`);
    verdicts[n] = { verdict: verdict ? verdict.label : null, by, p: verdict ? verdict.p : null, flags, jev: j?.text ?? null, laya: l?.text ?? null };
    rows.push([n, verdict ? `${verdict.text}` : '-', l ? l.text : '-', flags.join(', ')]);
  }
  for (const [n, v, l, f] of rows) {
    console.log(`${n}\n  verdict: ${v}${f ? `   [${f}]` : ''}\n  laya:    ${l}`);
  }
  const outFile = file.replace(/\.json$/i, '') + '.answers.json';
  fs.writeFileSync(outFile, JSON.stringify({ asked: new Date().toISOString(), verdicts, jev, laya }, null, 1));
  console.log(`\nSaved ${outFile}`);
  if (!answersOf(jev) && !answersOf(laya)) process.exitCode = 1;
})();
