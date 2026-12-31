const calm = matchMedia('(prefers-reduced-motion: reduce)');
const $ = (q, el = document) => el.querySelector(q);
const $$ = (q, el = document) => [...el.querySelectorAll(q)];
const clamp = (x, a = 0, b = 1) => Math.max(a, Math.min(b, x));
const RATE = 48000;

// ── One player for the whole page ──────────────────────────────────────────
const stage = $('.stage');
const player = { ctx: null, wanted: false, out: new Set(), call: false, host: 'pc', began: 0 };
const audible = () => player.wanted && player.out.size === 0;
const sounding = () => audible() && player.ctx?.state === 'running' && player.scope;

// How loud each of the song's four tracks is, 60 times a second. Written by art/tune.py.
const SOFT = Array.from({ length: 15 }, (_, i) => Math.exp(-(((i - 7) / 3.4) ** 2)));
const total = SOFT.reduce((a, b) => a + b);
SOFT.forEach((v, i) => { SOFT[i] = v / total; });
let tape = null;
fetch('tracks.json').then((r) => r.json()).then((t) => {
  // Rounded off a little, so a drum hit is a wave on the tape and not a tear.
  const soften = (s) => Float32Array.from(s, (_, i) => {
    let sum = 0;
    for (let k = -7; k <= 7; k++) sum += s[(i + k + s.length) % s.length] * SOFT[k + 7];
    return sum / 255;
  });
  tape = { ...t, tracks: t.tracks.map((s) => soften(Uint8Array.from(atob(s), (c) => c.charCodeAt(0)))) };
});
const songTime = () => player.ctx.currentTime - player.began;
const loudness = (track, seconds) => {
  if (!tape || seconds < 0) return 0;
  const t = tape.tracks[track];
  const at = seconds * tape.fps;
  const i = Math.floor(at);
  const a = t[i % t.length];
  return a + (t[(i + 1) % t.length] - a) * (at - i);
};

async function start() {
  if (player.ctx) return;
  const ctx = (player.ctx = new AudioContext({ sampleRate: RATE }));
  const file = await fetch('tune.ogg'); // made by art/tune.py
  const buffer = await ctx.decodeAudioData(await file.arrayBuffer());
  const source = new AudioBufferSourceNode(ctx, { buffer, loop: true });

  // Call mode as it usually is: one channel, and nothing above 7 kHz.
  player.wide = new GainNode(ctx, { gain: 1 });
  player.narrow = new GainNode(ctx, { gain: 0 });
  const mono = new GainNode(ctx, { channelCount: 1, channelCountMode: 'explicit' });
  const steep = [0, 1, 2, 3].map(() => new BiquadFilterNode(ctx, { type: 'lowpass', frequency: 6800, Q: 0.7 }));
  const thin = new BiquadFilterNode(ctx, { type: 'highpass', frequency: 160 });
  source.connect(player.wide);
  source.connect(mono);
  [mono, ...steep, thin, player.narrow].reduce((a, b) => a.connect(b));
  player.scope = new AnalyserNode(ctx, { fftSize: 2048, smoothingTimeConstant: 0.78 });
  player.gap = new GainNode(ctx, { gain: 1 });
  player.wide.connect(player.scope);
  player.narrow.connect(player.scope);
  player.scope.connect(player.gap).connect(new DynamicsCompressorNode(ctx, { threshold: -8, ratio: 8 }))
    .connect(new GainNode(ctx, { gain: 0.8 })).connect(ctx.destination);
  // Two speakers at 30 degrees, each in front of its side.
  const sides = new ChannelSplitterNode(ctx, { numberOfOutputs: 2 });
  player.space = new GainNode(ctx, { gain: 0 });
  player.speakers = [0, 1].map((side) => {
    const speaker = new PannerNode(ctx, { panningModel: 'HRTF' });
    sides.connect(speaker, side).connect(player.space);
    return speaker;
  });
  source.connect(sides);
  // As loud and as bright as without it, for a fair comparison.
  player.space.connect(new BiquadFilterNode(ctx, { type: 'highshelf', frequency: 1800, gain: 5 })).connect(player.scope);
  aim(Number($('#turn').value));
  route(0);
  player.began = ctx.currentTime;
  source.start();
}

/** Which way the music goes to your ears: as it is, as a call, or from two speakers. */
function route(slow = 0.015) {
  if (!player.space) return;
  const space = $('#t4').classList.contains('open') && $('#space-on').checked;
  const set = (node, value) => (slow ? node.gain.setTargetAtTime(value, player.ctx.currentTime, slow) : (node.gain.value = value));
  set(player.space, space ? 0.5 : 0);
  set(player.narrow, !space && player.call ? 1 : 0);
  set(player.wide, !space && !player.call ? 1 : 0);
}

/** Turns the head: each speaker goes the other way around it. */
function aim(turn) {
  player.speakers?.forEach((speaker, i) => {
    const a = ((i ? 30 : -30) - turn) * (Math.PI / 180);
    speaker.positionX.setTargetAtTime(Math.sin(a), player.ctx.currentTime, 0.02);
    speaker.positionZ.setTargetAtTime(-Math.cos(a), player.ctx.currentTime, 0.02);
  });
}

const hint = $('.hint');
async function settle() {
  const { wanted, host, out } = player;
  const on = audible();
  stage.dataset.host = host;
  stage.classList.toggle('on', on);
  for (const b of $$('[data-play]')) {
    b.setAttribute('aria-pressed', on);
    b.lastElementChild.textContent = on ? 'Pause' : b.dataset.play;
  }
  for (const b of $$('button[data-host]')) b.setAttribute('aria-pressed', on && host === b.dataset.host);
  $('.here span').textContent = on && host === 'pc' ? 'Playing here' : 'Play on this computer';
  hint.textContent = !wanted ? 'Press play here, then on the iPhone.'
    : out.size ? 'Paused. Put it back in and it carries on.'
      : host === 'pc' ? 'Each stripe is a track of the song. Now play it on the iPhone.' : 'They followed. Take an earbud out.';
  if (player.ctx) on ? await player.ctx.resume() : await player.ctx.suspend();
}

function wear(b, worn) {
  const { side } = b.dataset;
  worn ? player.out.delete(side) : player.out.add(side);
  b.setAttribute('aria-pressed', !worn);
  b.setAttribute('aria-label', `${worn ? 'Take' : 'Put'} the ${side} earbud ${worn ? 'out' : 'back in'}`);
}

async function play(on) {
  player.wanted = on;
  if (on) for (const b of $$('.bud')) wear(b, true);
  if (on) $('#film')?.pause();
  settle();
  if (on) { await start(); settle(); }
}

for (const b of $$('[data-play]')) b.addEventListener('click', () => play(!audible()));
for (const b of $$('button[data-host]')) b.addEventListener('click', () => {
  const { host } = b.dataset;
  if (audible() && player.host === host) return play(false);
  if (player.host !== host) {
    player.host = host;
    if (player.gap) { // the short silence of a real hand-over
      const t = player.ctx.currentTime;
      player.gap.gain.cancelScheduledValues(t);
      player.gap.gain.setTargetAtTime(0, t, 0.01);
      player.gap.gain.setTargetAtTime(1, t + 0.42, 0.02);
    }
  }
  wire(host);
  play(true);
});
for (const b of $$('.bud')) b.addEventListener('click', () => {
  wear(b, player.out.has(b.dataset.side));
  settle();
});
document.addEventListener('visibilitychange', () => {
  if (document.hidden && player.wanted) play(false);
});

// ── The stripes: four tracks of tape, from the computer to the iPhone ──────
{
  const canvas = $('#tape');
  const pen = canvas.getContext('2d');
  const pair = $('.pair');
  const phone = $('.phone');
  const names = $('.names');
  const labels = $$('li', names);
  const COLORS = ['#d4301f', '#ffb300', '#08796a', '#16204a'];
  const SPEED = 900; // pixels a sound travels along the tape in a second
  const STEP = 7;
  let W = 0, H = 0, sw = 0, path = [], bend = 0, spare = 0, half = 0, budW = 0, budY = 0, spots = { pc: 0, phone: 0 }, text = 0;
  let x = null, speed = 0, born = 0, last = 0, seen = true, awake = 0;

  const measure = () => {
    const c = canvas.getBoundingClientRect();
    const n = names.getBoundingClientRect();
    const f = phone.getBoundingClientRect();
    const s = stage.getBoundingClientRect();
    const k = Math.min(devicePixelRatio || 1, 2);
    [W, H] = [c.width, c.height];
    [canvas.width, canvas.height] = [W * k, H * k];
    pen.setTransform(k, 0, 0, k, 0, 0);
    sw = n.height / 4;
    text = innerWidth <= 900 ? 0 : n.width;
    const small = innerWidth <= 900;
    const from = n.top + n.height / 2 - c.top;
    const to = f.top + f.height * (small ? 0.56 : 0.52) - c.top;
    budW = pair.offsetWidth;
    const right = f.left - c.left;
    // Flat under the names, then one bend, then flat to the phone and off the page.
    const a = small ? W * 0.3 : Math.min(n.width + 10, W * 0.42);
    const b = small ? W * 0.95 : a + Math.max(Math.abs(to - from) * 2.3, sw * 5.2);
    bend = b;
    half = f.width / 2;
    // How far the tape may swell before touching the play button or what comes below.
    spare = Math.max(4, Math.min(n.top - $('.here').getBoundingClientRect().bottom, c.bottom - n.bottom) - 6);
    path = [];
    let along = 0;
    for (let px = -20; px <= W + 20; px += STEP) {
      const u = clamp((px - a) / (b - a));
      const y = from + (to - from) * u * u * u * (u * (u * 6 - 15) + 10);
      const p = path.at(-1);
      if (p) along += Math.hypot(px - p.x, y - p.y);
      path.push({ x: px, y, s: along });
    }
    path.forEach((p, i) => {
      const q = path[Math.min(i + 1, path.length - 1)];
      const o = path[Math.max(i - 1, 0)];
      const d = Math.hypot(q.x - o.x, q.y - o.y);
      [p.nx, p.ny] = [-(q.y - o.y) / d, (q.x - o.x) / d];
    });
    spots = small
      ? { pc: 12, phone: right - budW * 0.93 }
      : { pc: Math.min(b - budW * 0.12, right - budW * 1.36), phone: right - budW * 0.94 };
    budY = to + c.top - s.top - pair.offsetHeight * (small ? 0.42 : 0.5);
    if (x === null) x = spots[player.host];
    awake = 90;
  };

  const at = (px) => path[clamp(Math.round((px + 20) / STEP), 0, path.length - 1)];
  const draw = (now, live) => {
    pen.clearRect(0, 0, W, H);
    const shown = calm.matches ? 1 : 1 - (1 - clamp((now - born) / 1300)) ** 4;
    const end = path.at(-1).s;
    const mid = at(x + budW / 2).s;
    const t = live ? songTime() : 0;
    const fromPhone = player.host === 'phone';
    const source = fromPhone ? at(phone.offsetLeft + half).s : 0;
    const ease = (n) => n * n * (3 - 2 * n);
    const edge = [[], [], [], [], []];
    const sway = [0, 0, 0, 0];
    let under = 0;
    for (const p of path) {
      if (p.s > end * shown) break;
      const inside = fromPhone ? p.s > mid : p.s < mid;
      const away = Math.max(0, Math.abs(p.s - source) - (fromPhone ? half : 0));
      const near = ease(clamp(Math.abs(p.s - mid) / 150)); // it ends in the ears
      const free = ease(clamp((p.x - bend + 60) / 260));
      const room = 0.55 + 0.25 * free;
      const wide = [0, 1, 2, 3].map((k) => {
        const loud = live && inside && !calm.matches ? loudness(k, t - away / SPEED) * near : 0;
        return sw * (1 + loud * room);
      });
      const extra = wide[0] + wide[1] + wide[2] + wide[3] - 4 * sw;
      if (extra > 0) {
        // It leans on its limit instead of hitting it.
        const most = 2 * spare + free * sw * 2;
        const fit = (most * Math.tanh(extra / most)) / extra;
        for (let k = 0; k < 4; k++) wide[k] = sw + (wide[k] - sw) * fit;
      }
      let o = -(wide[0] + wide[1] + wide[2] + wide[3]) / 2;
      if (p.x > 60 && p.x < text) {
        under++;
        let c = o;
        for (let k = 0; k < 4; k++) { sway[k] += c + wide[k] / 2 - (k - 1.5) * sw; c += wide[k]; }
      }
      for (let k = 0; k < 5; k++) {
        edge[k].push(p.x + p.nx * o, p.y + p.ny * o);
        o += wide[k] || 0;
      }
    }
    if (under) labels.forEach((el, k) => { el.style.transform = `translateY(${(sway[k] / under).toFixed(1)}px)`; }); // each name rides its stripe
    for (let k = 0; k < 4; k++) {
      const [a, b] = [edge[k], edge[k + 1]];
      if (a.length < 4) continue;
      pen.beginPath();
      pen.moveTo(a[0], a[1]);
      for (let i = 2; i < a.length; i += 2) pen.lineTo(a[i], a[i + 1]);
      for (let i = b.length - 2; i >= 0; i -= 2) pen.lineTo(b[i], b[i + 1]);
      pen.fillStyle = pen.strokeStyle = COLORS[k];
      pen.lineWidth = 0.8;
      pen.fill();
      pen.stroke();
    }
  };

  const tick = (now) => {
    requestAnimationFrame(tick);
    const dt = Math.min(0.033, (now - last) / 1000 || 0.016);
    last = now;
    if (!seen || !path.length) return;
    const goal = spots[player.host];
    if (calm.matches) [x, speed] = [goal, 0];
    else { // a spring, so they lean into it and settle
      speed += ((goal - x) * 95 - speed * 13.5) * dt;
      x += speed * dt;
    }
    const moving = Math.abs(speed) > 1 || Math.abs(goal - x) > 0.5;
    const live = Boolean(sounding());
    if (live || moving || now - born < 1400) awake = 40;
    if (awake-- <= 0) return;
    const beat = live && !calm.matches ? loudness(0, songTime()) * 5 : 0;
    const drop = calm.matches ? 0 : (1 - clamp((now - born - 350) / 800)) ** 4;
    pair.style.transform = `translate(${x}px,${budY - Math.min(60, Math.abs(speed) * 0.045) - beat - drop * 260}px) rotate(${clamp(speed / 160, -12, 12)}deg)`;
    pair.style.opacity = drop > 0.98 ? 0 : 1;
    draw(now, live);
  };
  new IntersectionObserver(([e]) => { seen = e.isIntersecting; awake = 40; }).observe(stage);
  new ResizeObserver(() => { x = null; measure(); }).observe(stage);
  const font = document.fonts.load('760 20px Anybody').catch(() => {});
  Promise.race([font, new Promise((r) => { setTimeout(r, 900); })]).then(() => { x = null; measure(); born = performance.now(); stage.classList.add('ready'); requestAnimationFrame(tick); });
}

// ── The four tracks open in place, one at a time ───────────────────────────
const tracks = $$('.track');
function openTrack(el, toggle) {
  const on = !(toggle && el.classList.contains('open'));
  for (const t of tracks) {
    const open = t === el && on;
    t.classList.toggle('open', open);
    $('.panel', t).inert = !open;
    $('h3 button', t).setAttribute('aria-expanded', open);
  }
  route();
  if (!on) return;
  if (el.id === 't1') wire(player.host);
  if (el.id === 't2') measureHeart();
}
for (const t of tracks) $('h3 button', t).addEventListener('click', () => openTrack(t, true));
for (const a of $$('a[href^="#t"]')) if (/^#t\d$/.test(a.hash)) a.addEventListener('click', () => openTrack($(a.hash)));
if (/^#t\d$/.test(location.hash)) queueMicrotask(() => openTrack($(location.hash)));

let wireTimers = [];
function wire(host) {
  const rows = $$('.wire li');
  $('span', rows[0]).textContent = host === 'pc' ? 'on the computer' : 'on the iPhone';
  $('b', rows[1]).textContent = host === 'pc' ? 'PodStudio asks for the headphones' : 'PodStudio lets go of them';
  $('mark', rows[1]).textContent = host === 'pc' ? '06 01' : '06 00';
  $('b', rows[2]).textContent = host === 'pc' ? 'The sound is here' : 'The sound is on the iPhone';
  wireTimers.forEach(clearTimeout);
  if (calm.matches) return rows.forEach((r) => r.classList.add('hit'));
  rows.forEach((r) => r.classList.remove('hit'));
  wireTimers = rows.map((r, i) => setTimeout(() => r.classList.add('hit'), [120, 420, 900][i]));
}

// ── Heart rate ─────────────────────────────────────────────────────────────
let heartTimer = 0;
const N = 60;
const sample = Array.from({ length: N }, (_, i) => Math.round(68 + 13 * Math.exp(-(((i - 34) / 11) ** 2)) + 2 * Math.sin(i * 0.9)));
const heartLine = (upTo) => $('#beat').setAttribute('d', sample.slice(0, upTo).map((v, i) => `${i ? 'L' : 'M'}${((i / (N - 1)) * 600).toFixed(1)} ${(164 - (v - 64) * 8).toFixed(1)}`).join('') || 'M0 0');
function measureHeart() {
  clearTimeout(heartTimer);
  const [number, say] = [$('#bpm'), $('#bpm-say')];
  const show = (n) => { heartLine(n); number.textContent = sample[n - 1]; };
  if (calm.matches) return show(N);
  heartLine(0);
  number.textContent = '–';
  say.textContent = 'finding your pulse';
  let n = 0;
  const next = () => {
    if (!n) say.textContent = 'beats per minute';
    show(++n);
    if (n < N) heartTimer = setTimeout(next, 100);
  };
  heartTimer = setTimeout(next, 1000);
}
$('#measure').addEventListener('click', measureHeart);
heartLine(N);

// ── The microphone ─────────────────────────────────────────────────────────
for (const r of $$('input[name=way]')) r.addEventListener('change', () => {
  player.call = $('#way-call').checked;
  $('#way-say').textContent = player.call ? 'One channel, nothing above 7 kHz' : 'Two channels, everything still there';
  drawBars(true);
  route();
});
const COUNT = 56;
const levels = new Float32Array(COUNT).map((_, i) => 0.25 + 0.5 * Math.abs(Math.sin(i * 0.55) * Math.cos(i * 0.21)) * (1 - i / 90));
const bins = new Uint8Array(1024);
function drawBars(force) {
  const el = $('#bars');
  const { clientWidth: w, clientHeight: h } = el;
  if (!w || (!force && !sounding())) return;
  const k = Math.min(devicePixelRatio || 1, 2);
  if (el.width !== Math.round(w * k)) [el.width, el.height] = [Math.round(w * k), Math.round(h * k)];
  const pen = el.getContext('2d');
  pen.setTransform(k, 0, 0, k, 0, 0);
  pen.clearRect(0, 0, w, h);
  pen.fillStyle = '#fff';
  if (sounding()) {
    player.scope.getByteFrequencyData(bins);
    for (let i = 0; i < COUNT; i++) {
      const hz = (n) => (40 * (18000 / 40) ** (n / COUNT)) / (RATE / 2048);
      let m = 0;
      for (let b = Math.floor(hz(i)); b < Math.max(Math.floor(hz(i)) + 1, hz(i + 1)); b++) m = Math.max(m, bins[b]);
      levels[i] = m ? clamp((m + i * 1.7 - 78) / 190) ** 1.25 : 0; // highs carry less energy
    }
  }
  const step = w / COUNT;
  for (let i = 0; i < COUNT; i++) {
    const gone = player.call && 40 * 450 ** (i / COUNT) > 7000;
    const v = Math.max(3, gone ? 0 : levels[i] * h);
    pen.fillRect(i * step, h - v, step * 0.64, v);
  }
}
(function loop() { requestAnimationFrame(loop); if ($('#t3').classList.contains('open')) drawBars(false); })();
new ResizeObserver(() => drawBars(true)).observe($('#bars'));

// ── Spatial Audio: the speakers stay, the head turns ───────────────────────
{
  const slider = $('#turn');
  const beams = $$('.beam');
  let turn = 0, mine = false, from = null;
  const show = (angle) => {
    turn = clamp(angle, -80, 80);
    slider.value = turn;
    slider.style.setProperty('--v', (turn + 80) / 160);
    $('#head').setAttribute('transform', `rotate(${turn} 300 236)`);
    // Without it, the speakers are inside the headphones and go wherever you look.
    $('#speakers').setAttribute('transform', `rotate(${$('#space-on').checked ? 0 : turn} 300 236)`);
    aim(turn);
  };
  const take = (angle) => { mine = true; show(angle); };
  slider.addEventListener('input', () => take(Number(slider.value)));
  const scene = $('#scene');
  scene.addEventListener('pointerdown', (e) => { from = { x: e.clientX, turn }; scene.setPointerCapture(e.pointerId); });
  scene.addEventListener('pointermove', (e) => { if (from) take(from.turn + ((e.clientX - from.x) / scene.clientWidth) * 200); });
  for (const end of ['pointerup', 'pointercancel']) scene.addEventListener(end, () => { from = null; });
  for (const r of $$('input[name=space]')) r.addEventListener('change', () => {
    $('#space-say').textContent = $('#space-on').checked ? 'The speakers stay where they are' : 'The speakers turn with you';
    show(turn);
    route();
  });
  // Until somebody takes hold of it, it looks around on its own while the music plays.
  let looked = 0, last = 0;
  (function loop(now = 0) {
    requestAnimationFrame(loop);
    const dt = Math.min(0.05, (now - last) / 1000);
    last = now;
    if (!$('#t4').classList.contains('open')) return;
    const live = Boolean(sounding());
    if (live && !mine && !calm.matches) show(48 * Math.sin((looked += dt) * 0.9));
    beams.forEach((b, i) => { b.style.strokeWidth = 14 + (live && !calm.matches ? 34 * loudness(i ? 2 : 0, songTime()) : 0); });
  })();
  show(0);
}

// ── The film plays silently when you reach it; with sound, it's the only one ─
{
  const film = $('#film');
  const pause = $('.film .key');
  const state = () => {
    pause.setAttribute('aria-pressed', !film.paused);
    pause.setAttribute('aria-label', film.paused ? 'Play the video' : 'Pause the video');
  };
  let mine = false;
  film.controls = false; // until somebody asks for the sound
  pause.hidden = false;
  film.addEventListener('play', state);
  film.addEventListener('pause', state);
  pause.addEventListener('click', () => { mine = false; stopped = !film.paused; film.paused ? film.play() : film.pause(); });
  let stopped = false;
  $('#watch').addEventListener('click', () => {
    film.controls = true;
    pause.hidden = true;
    film.muted = false;
    film.currentTime = 0;
    film.play();
    film.focus({ preventScroll: true });
    film.scrollIntoView({ block: 'center' });
    if (player.wanted) play(false);
  });
  new IntersectionObserver(([e]) => {
    if (calm.matches) return;
    if (e.isIntersecting && film.muted && !stopped) { mine = true; film.play().catch(() => {}); }
    else if (!e.isIntersecting && mine) film.pause();
  }, { threshold: 0.55 }).observe(film);
  film.addEventListener('volumechange', () => {
    if (!film.muted && !film.paused && player.wanted) play(false);
  });
}

// ── Copy buttons ───────────────────────────────────────────────────────────
for (const box of $$('[data-copy]')) {
  const code = $('code', box);
  const button = document.createElement('button');
  button.type = 'button';
  button.textContent = 'Copy';
  button.setAttribute('aria-live', 'polite');
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = 'Copied';
      button.classList.add('done');
    } catch {
      getSelection().selectAllChildren(code);
      button.textContent = 'Selected';
    }
    setTimeout(() => { button.textContent = 'Copy'; button.classList.remove('done'); }, 1800);
  });
  box.append(button);
}

// The app itself is only loaded when somebody gets near it.
{
  const f = $('#app-frame');
  new IntersectionObserver(([e], me) => {
    if (!e.isIntersecting) return;
    me.disconnect();
    f.src = f.dataset.src;
  }, { rootMargin: '600px' }).observe(f);
}
wire('pc');
