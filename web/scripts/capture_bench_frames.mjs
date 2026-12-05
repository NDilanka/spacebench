#!/usr/bin/env node
/**
 * Captures clean WebGL <canvas>-only frames (zero HUD chrome, CORRIDOR/AXES off)
 * from the built SpaceBench web viewer in headless Chromium for V1/V2 realism benchmarking.
 *
 * Usage:
 *   node web/scripts/capture_bench_frames.mjs --out-dir /tmp/bench_baseline --mode baseline
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs/promises';
import http from 'node:http';
import path from 'node:path';

const CHROME = '/opt/devbox-tools/remote-browser/versions/158.0.8127.107-6cd5523dce2a8fe6/chrome-linux64/chrome';

function parseArgs() {
  const args = process.argv.slice(2);
  const out = { outDir: '/tmp/bench_frames', webDir: process.cwd(), port: 4185, cdpPort: 9235, shots: 'standard' };
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--out-dir') out.outDir = args[++i];
    else if (args[i] === '--web-dir') out.webDir = args[++i];
    else if (args[i] === '--port') out.port = Number(args[++i]);
    else if (args[i] === '--cdp-port') out.cdpPort = Number(args[++i]);
    else if (args[i] === '--shots') out.shots = args[++i];
  }
  return out;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function fetchJson(url) {
  return new Promise((resolve, reject) => {
    http.get(url, (res) => {
      let data = '';
      res.on('data', (c) => (data += c));
      res.on('end', () => {
        try { resolve(JSON.parse(data)); } catch (e) { reject(e); }
      });
    }).on('error', reject);
  });
}

async function waitForHttp(url, timeoutMs = 20000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try { return await fetchJson(url); } catch { await sleep(200); }
  }
  throw new Error(`Timeout waiting for ${url}`);
}

class CDPClient {
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.id = 0;
    this.pending = new Map();
  }
  async connect() {
    await new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve, { once: true });
      this.ws.addEventListener('error', reject, { once: true });
    });
    this.ws.addEventListener('message', (ev) => {
      const msg = JSON.parse(ev.data.toString());
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(msg.error.message));
        else resolve(msg.result);
      }
    });
  }
  send(method, params = {}) {
    const id = ++this.id;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  close() { try { this.ws.close(); } catch {} }
}

const cfg = parseArgs();
await fs.mkdir(cfg.outDir, { recursive: true });

const preview = spawn('npx', ['vite', 'preview', '--host', '127.0.0.1', '--port', String(cfg.port), '--strictPort'], {
  cwd: cfg.webDir,
  stdio: ['ignore', 'pipe', 'pipe'],
});

const chrome = spawn(CHROME, [
  '--headless=new',
  '--no-sandbox',
  '--disable-gpu-sandbox',
  '--use-gl=angle',
  '--use-angle=swiftshader',
  '--enable-unsafe-swiftshader',
  '--window-size=1440,900',
  `--remote-debugging-port=${cfg.cdpPort}`,
  'about:blank',
], { stdio: ['ignore', 'pipe', 'pipe'] });

let cdp;
let exitCode = 0;

function cleanup() {
  try { cdp?.close(); } catch {}
  try { chrome.kill('SIGKILL'); } catch {}
  try { preview.kill('SIGKILL'); } catch {}
}

async function evalJs(expression) {
  const res = await cdp.send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  if (res.exceptionDetails) {
    throw new Error(`JS exception: ${JSON.stringify(res.exceptionDetails)}`);
  }
  return res.result?.value;
}

async function saveCanvas(filename) {
  // Wait 3 animation frames so camera/lighting/post-processing settle cleanly
  await evalJs(`new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(r))))`);
  await sleep(180);
  const dataUrl = await evalJs(`(() => {
    const c = document.querySelector('canvas');
    if (!c) throw new Error('No canvas found');
    return c.toDataURL('image/png');
  })()`);
  const base64 = dataUrl.replace(/^data:image\/png;base64,/, '');
  const outPath = path.join(cfg.outDir, filename);
  await fs.writeFile(outPath, Buffer.from(base64, 'base64'));
  return outPath;
}

async function setTimelineFraction(frac) {
  await evalJs(`(() => {
    const inp = document.querySelector('input[type="range"]');
    if (!inp) return;
    const min = Number(inp.min || 0);
    const max = Number(inp.max || 100);
    const val = min + (max - min) * ${frac};
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    setter.call(inp, String(val));
    inp.dispatchEvent(new Event('input', { bubbles: true }));
    inp.dispatchEvent(new Event('change', { bubbles: true }));
  })()`);
  await sleep(220);
}

async function clickButtonByText(text, scopeSelector = '') {
  const ok = await evalJs(`(() => {
    const root = ${JSON.stringify(scopeSelector)} ? document.querySelector(${JSON.stringify(scopeSelector)}) : document;
    if (!root) return false;
    const btns = Array.from(root.querySelectorAll('button'));
    const b = btns.find(el => el.textContent.trim().toLowerCase() === ${JSON.stringify(text.toLowerCase())});
    if (!b) return false;
    b.click();
    return true;
  })()`);
  await sleep(180);
  return ok;
}

async function selectReplayOption(substr) {
  await evalJs(`(() => {
    const sel = document.querySelector('select[aria-label="Select Flight Replay"]');
    if (!sel) return false;
    const opt = Array.from(sel.options).find(o => o.textContent.includes(${JSON.stringify(substr)}));
    if (!opt) return false;
    sel.value = opt.value;
    sel.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  })()`);
  // Wait for Wasm + GLB re-attachment
  for (let i = 0; i < 60; i++) {
    await sleep(200);
    const ok = await evalJs(`(() => {
      const vp = document.querySelector('[data-viewport]');
      const verified = document.body.innerText.includes('WASM 5-HASH VERIFIED');
      return Boolean(vp && vp.getAttribute('data-glb-loaded') === 'true' && vp.getAttribute('data-earth-loaded') === 'true' && verified);
    })()`);
    if (ok) break;
  }
}

async function setOrbitalPhaseIfAvailable(phase) {
  return await evalJs(`(() => {
    const sel = document.querySelector('select[aria-label="Orbital Lighting Phase"]');
    if (!sel) return false;
    const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set;
    setter.call(sel, ${JSON.stringify(phase)});
    sel.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  })()`);
}

async function setCameraModeIfAvailable(mode) {
  return await evalJs(`(() => {
    const sel = document.querySelector('select[aria-label="Camera Optics Mode"]');
    if (!sel) return false;
    const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set;
    setter.call(sel, ${JSON.stringify(mode)});
    sel.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  })()`);
}

try {
  await sleep(1400);
  const targets = await waitForHttp(`http://127.0.0.1:${cfg.cdpPort}/json/list`, 15000);
  const pageTarget = targets.find((t) => t.type === 'page') || targets[0];
  cdp = new CDPClient(pageTarget.webSocketDebuggerUrl);
  await cdp.connect();
  await cdp.send('Page.enable');
  await cdp.send('Runtime.enable');
  await cdp.send('Emulation.setDeviceMetricsOverride', {
    width: 1440,
    height: 900,
    deviceScaleFactor: 1,
    mobile: false,
  });

  await cdp.send('Page.navigate', { url: `http://127.0.0.1:${cfg.port}/` });

  // Wait for initial load
  for (let i = 0; i < 120; i++) {
    await sleep(250);
    const ready = await evalJs(`(() => {
      const vps = Array.from(document.querySelectorAll('[data-viewport]'));
      return vps.length >= 1 && vps.every(v => v.getAttribute('data-glb-loaded') === 'true' && v.getAttribute('data-earth-loaded') === 'true') && document.body.innerText.includes('WASM 5-HASH VERIFIED');
    })()`);
    if (ready) break;
  }

  // Switch to Single mode and turn OFF Corridor overlay (specifically TopBar toggle, never Camera Preset!)
  await clickButtonByText('Single', '[aria-label="View Mode"]');
  await sleep(300);
  await evalJs(`(() => {
    const b = document.querySelector('button[title="Toggle Approach Corridor & Keep-Out Sphere"]');
    if (b) b.click();
  })()`);
  await sleep(250);

  // Select Rule:4 T6 s2004 (clean full 250m -> 0m docking approach)
  await selectReplayOption('T6 s2004 · Rule:4');

  const hasPhases = await evalJs(`Boolean(document.querySelector('select[aria-label="Orbital Lighting Phase"]'))`);
  const hasCamModes = await evalJs(`Boolean(document.querySelector('select[aria-label="Camera Optics Mode"]'))`);

  if (cfg.shots === 'broadcast' && hasCamModes) {
    await setCameraModeIfAvailable('broadcast');
    await sleep(200);
  } else if (cfg.shots === 'clean' && hasCamModes) {
    await setCameraModeIfAvailable('clean');
    await sleep(200);
  }

  // Define 18 diverse matched viewpoints (day / terminator / night when phase selector exists)
  const plan = hasPhases
    ? [
        // 12 Daylight shots across far/mid/close/boresight/corridor
        { name: '01_far_chase_day.png', preset: 'Chase', frac: 0.08, phase: 'day' },
        { name: '02_mid120_chase_day.png', preset: 'Chase', frac: 0.30, phase: 'day' },
        { name: '03_mid60_chase_day.png', preset: 'Chase', frac: 0.50, phase: 'day' },
        { name: '04_mid37_chase_day.png', preset: 'Chase', frac: 0.65, phase: 'day' },
        { name: '05_hold10_chase_day.png', preset: 'Chase', frac: 0.80, phase: 'day' },
        { name: '06_close2m_chase_day.png', preset: 'Chase', frac: 0.92, phase: 'day' },
        { name: '07_dock0m_chase_day.png', preset: 'Chase', frac: 0.98, phase: 'day' },
        { name: '08_boresight10m_day.png', preset: 'Boresight', frac: 0.80, phase: 'day' },
        { name: '09_boresight2m_day.png', preset: 'Boresight', frac: 0.92, phase: 'day' },
        { name: '10_corridor_mid_day.png', preset: 'Corridor', frac: 0.52, phase: 'day' },
        { name: '11_corridor_close_day.png', preset: 'Corridor', frac: 0.88, phase: 'day' },
        { name: '12_orbit_close_day.png', preset: 'Free Orbit', frac: 0.90, phase: 'day' },
        // 3 Terminator / Sunset shots
        { name: '13_mid37_chase_terminator.png', preset: 'Chase', frac: 0.65, phase: 'terminator' },
        { name: '14_close2m_chase_terminator.png', preset: 'Chase', frac: 0.92, phase: 'terminator' },
        { name: '15_corridor_close_terminator.png', preset: 'Corridor', frac: 0.86, phase: 'terminator' },
        // 3 Orbital Night shots
        { name: '16_mid37_chase_night.png', preset: 'Chase', frac: 0.65, phase: 'night' },
        { name: '17_close2m_chase_night.png', preset: 'Chase', frac: 0.92, phase: 'night' },
        { name: '18_boresight2m_night.png', preset: 'Boresight', frac: 0.92, phase: 'night' },
      ]
    : [
        // Baseline 7f8d1a0 (static sun only — same 18 viewpoints!)
        { name: '01_far_chase_day.png', preset: 'Chase', frac: 0.08 },
        { name: '02_mid120_chase_day.png', preset: 'Chase', frac: 0.30 },
        { name: '03_mid60_chase_day.png', preset: 'Chase', frac: 0.50 },
        { name: '04_mid37_chase_day.png', preset: 'Chase', frac: 0.65 },
        { name: '05_hold10_chase_day.png', preset: 'Chase', frac: 0.80 },
        { name: '06_close2m_chase_day.png', preset: 'Chase', frac: 0.92 },
        { name: '07_dock0m_chase_day.png', preset: 'Chase', frac: 0.98 },
        { name: '08_boresight10m_day.png', preset: 'Boresight', frac: 0.80 },
        { name: '09_boresight2m_day.png', preset: 'Boresight', frac: 0.92 },
        { name: '10_corridor_mid_day.png', preset: 'Corridor', frac: 0.52 },
        { name: '11_corridor_close_day.png', preset: 'Corridor', frac: 0.88 },
        { name: '12_orbit_close_day.png', preset: 'Free Orbit', frac: 0.90 },
        { name: '13_mid37_chase_terminator.png', preset: 'Chase', frac: 0.42 },
        { name: '14_close2m_chase_terminator.png', preset: 'Chase', frac: 0.85 },
        { name: '15_corridor_close_terminator.png', preset: 'Corridor', frac: 0.72 },
        { name: '16_mid37_chase_night.png', preset: 'Chase', frac: 0.22 },
        { name: '17_close2m_chase_night.png', preset: 'Chase', frac: 0.95 },
        { name: '18_boresight2m_night.png', preset: 'Boresight', frac: 0.88 },
      ];

  for (const s of plan) {
    if (s.phase) {
      await setOrbitalPhaseIfAvailable(s.phase);
    }
    await clickButtonByText(s.preset, '[aria-label="Camera Presets"]');
    await setTimelineFraction(s.frac);
    await saveCanvas(s.name);
  }

  console.log(`Captured ${plan.length} clean canvas frames to ${cfg.outDir} (hasPhases=${hasPhases}, hasCamModes=${hasCamModes})`);
} catch (err) {
  console.error('CAPTURE FAILED:', err);
  exitCode = 1;
} finally {
  cleanup();
  process.exit(exitCode);
}
