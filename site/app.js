const calm = matchMedia('(prefers-reduced-motion: reduce)');
const $ = (q, el = document) => el.querySelector(q);
const $$ = (q, el = document) => [...el.querySelectorAll(q)];

const EQ_HZ = [60, 230, 910, 3600, 14000];
const PRESETS = {
  Flat: [0, 0, 0, 0, 0],
  'Bass boost': [5, 3, 0, 0.5, 1],
  'Vocal boost': [-1.5, 0.5, 3.5, 2.5, 0.5],
  'Late night': [3, 1.5, 0, -1.5, -2.5],
};
const gains = [...PRESETS['Bass boost']];

const RATE = 48000;

// ── One player for the whole page ──────────────────────────────────────────
const player = { ctx: null, wanted: false, out: new Set(), call: false, host: 'pc' };
const bins = new Uint8Array(1024);
const wave = new Uint8Array(2048);

const redraw = () => dispatchEvent(new Event('resize'));
const audible = () => player.wanted && player.out.size === 0;

async function start() {
  if (player.ctx) return;
  const ctx = (player.ctx = new AudioContext({ sampleRate: RATE }));
  const file = await fetch('tune.ogg'); // made by art/tune.py
  const buffer = await ctx.decodeAudioData(await file.arrayBuffer());
  const source = new AudioBufferSourceNode(ctx, { buffer, loop: true });
  player.eq = EQ_HZ.map((frequency, i) => new BiquadFilterNode(ctx, {
    type: i === 0 ? 'lowshelf' : i === 4 ? 'highshelf' : 'peaking', frequency, Q: 0.9, gain: gains[i],
  }));
  const eqOut = [source, ...player.eq].reduce((a, b) => a.connect(b));

  // Call mode as it usually is: one channel, and nothing above 7 kHz.
  player.wide = new GainNode(ctx, { gain: 1 });
  player.narrow = new GainNode(ctx, { gain: 0 });
  const mono = new GainNode(ctx, { channelCount: 1, channelCountMode: 'explicit' });
  const steep = [0, 1, 2, 3].map(() => new BiquadFilterNode(ctx, { type: 'lowpass', frequency: 6800, Q: 0.7 }));
  const thin = new BiquadFilterNode(ctx, { type: 'highpass', frequency: 160 });
  eqOut.connect(player.wide);
  eqOut.connect(mono);
  [mono, ...steep, thin, player.narrow].reduce((a, b) => a.connect(b));
  player.scope = new AnalyserNode(ctx, { fftSize: 2048, smoothingTimeConstant: 0.78 });
  const master = new GainNode(ctx, { gain: 0.8 });
  const limit = new DynamicsCompressorNode(ctx, { threshold: -8, ratio: 8 });
  player.wide.connect(player.scope);
  player.narrow.connect(player.scope);
  player.scope.connect(limit).connect(master).connect(ctx.destination);
  source.start();
}

async function settle() {
  document.documentElement.classList.toggle('playing', audible());
  redraw();
  for (const b of $$('[data-play]')) {
    b.setAttribute('aria-pressed', player.wanted);
    b.lastElementChild.textContent = player.wanted ? 'Pause' : b.dataset.play;
  }
  for (const b of $$('.key')) b.setAttribute('aria-pressed', player.wanted && player.host === b.dataset.host);
  if (player.ctx) audible() ? await player.ctx.resume() : await player.ctx.suspend();
}

async function play(on) {
  player.wanted = on;
  if (on) street(false);
  settle();
  if (on) {
    await start();
    settle();
  }
}

function setCall(on) {
  player.call = on;
  redraw();
  if (!player.ctx || !player.wide) return;
  const t = player.ctx.currentTime;
  player.wide.gain.setTargetAtTime(on ? 0 : 1, t, 0.015);
  player.narrow.gain.setTargetAtTime(on ? 1 : 0, t, 0.015);
}

for (const b of $$('[data-play]')) b.addEventListener('click', () => play(!player.wanted));
document.addEventListener('visibilitychange', () => {
  if (!document.hidden) return;
  if (player.wanted) play(false);
  street(false);
});

// ── Moving between the computer and the iPhone ─────────────────────────────
{
  const desk = $('.desk');
  for (const b of $$('.key')) b.addEventListener('click', () => {
    const { host } = b.dataset;
    if (player.wanted && player.host === host) return play(false);
    if (player.host !== host) {
      player.host = desk.dataset.host = host;
      desk.classList.remove('hop');
      desk.offsetWidth; // starts the jump again
      desk.classList.add('hop');
    }
    play(true);
  });
}

// ── The street, an ear at a time ───────────────────────────────────────────
const ears = $$('.sides input');
let road = null;
function street(on) {
  const b = $('#street');
  if (on === (b.getAttribute('aria-pressed') === 'true')) return;
  b.setAttribute('aria-pressed', on);
  b.lastElementChild.textContent = on ? 'Pause' : 'Play the street';
  if (!on) return road?.ctx.suspend();
  if (player.wanted) play(false);
  if (road) return road.ctx.resume();
  // Traffic: low noise that swells as each car goes by, different in each ear.
  const ctx = new AudioContext();
  const join = new ChannelMergerNode(ctx, { numberOfInputs: 2 });
  const gain = ears.map((el, ear) => {
    const long = ctx.sampleRate * 11;
    const buffer = new AudioBuffer({ length: long, sampleRate: ctx.sampleRate });
    const data = buffer.getChannelData(0);
    let low = 0;
    let mid = 0;
    for (let i = 0; i < long; i++) {
      const t = i / long;
      const white = Math.random() * 2 - 1;
      low += 0.018 * (white - low);
      mid += 0.16 * (white - mid);
      const car = Math.exp(-(((t - 0.3 - ear * 0.06) / 0.09) ** 2)) + 0.7 * Math.exp(-(((t - 0.72 + ear * 0.06) / 0.07) ** 2));
      data[i] = low * (1.4 + 3.2 * car) + mid * (0.05 + 0.3 * car);
    }
    const g = new GainNode(ctx, { gain: (el.value / 100) ** 2 });
    const source = new AudioBufferSourceNode(ctx, { buffer, loop: true });
    source.connect(g).connect(join, 0, ear);
    source.start();
    return g;
  });
  join.connect(new DynamicsCompressorNode(ctx, { threshold: -10, ratio: 8 })).connect(ctx.destination);
  road = { ctx, gain };
}
$('#street').addEventListener('click', (e) => street(e.currentTarget.getAttribute('aria-pressed') !== 'true'));
for (const el of ears) el.addEventListener('input', () => {
  el.parentElement.style.setProperty('--v', el.value / 100);
  road?.gain[el.dataset.ear].gain.setTargetAtTime((el.value / 100) ** 2, road.ctx.currentTime, 0.03);
});

// ── The heart rate ─────────────────────────────────────────────────────────
{
  const button = $('#measure');
  const say = $('#bpm-say');
  const number = $('#bpm');
  const path = $('#beat');
  const N = 60;
  const sample = Array.from({ length: N }, (_, i) => Math.round(68 + 13 * Math.exp(-(((i - 34) / 11) ** 2)) + 2 * Math.sin(i * 0.9)));
  const line = (upTo) => path.setAttribute('d', sample.slice(0, upTo).map((v, i) => `${i ? 'L' : 'M'}${((i / (N - 1)) * 1000).toFixed(1)} ${(210 - (v - 64) * 10).toFixed(1)}`).join('') || 'M0 0');
  const show = (n) => { line(n); number.textContent = sample[n - 1]; };
  let timer = 0;
  const measure = () => {
    clearTimeout(timer);
    if (calm.matches) return show(N);
    line(0);
    number.textContent = '–';
    say.textContent = 'finding your pulse';
    let n = 0;
    const next = () => {
      if (!n) say.textContent = 'beats per minute';
      show(++n);
      if (n < N) timer = setTimeout(next, 110);
      else button.firstElementChild.textContent = 'Measure again';
    };
    timer = setTimeout(next, 1100);
  };
  button.addEventListener('click', measure);
  new IntersectionObserver(([e], me) => { if (e.isIntersecting) { me.disconnect(); measure(); } }, { threshold: 0.6 }).observe($('.pulse'));
}

// ── The case ───────────────────────────────────────────────────────────────
{
  const canvas = $('#case');
  const button = $('#lid');
  const popup = $('#popup');
  const LAST = 23;
  const pen = canvas.getContext('2d');
  const frames = Array.from({ length: LAST + 1 }, (_, i) => {
    const im = new Image();
    im.src = `case/s${String(i).padStart(2, '0')}.webp`;
    return im;
  });
  let at = 0;
  let run = 0;
  const draw = (i) => {
    const im = frames[i];
    if (!im.complete || !im.naturalWidth) return;
    if (canvas.width !== im.naturalWidth) [canvas.width, canvas.height] = [im.naturalWidth, im.naturalHeight];
    pen.clearRect(0, 0, canvas.width, canvas.height);
    pen.drawImage(im, 0, 0);
    canvas.classList.add('on');
  };
  const move = (to) => {
    cancelAnimationFrame(run);
    if (calm.matches) return draw((at = to));
    const from = at;
    const t0 = performance.now();
    const length = Math.abs(to - from) * 42;
    const step = (now) => {
      const x = Math.min(1, (now - t0) / length || 1);
      at = Math.round(from + (to - from) * x);
      draw(at);
      if (x < 1) run = requestAnimationFrame(step);
    };
    run = requestAnimationFrame(step);
  };
  let open = false;
  let timer = 0;
  const set = (on) => {
    open = on;
    move(on ? LAST : 0);
    button.setAttribute('aria-pressed', on);
    $('span', button).textContent = on ? 'Close the case' : 'Open the case';
    clearTimeout(timer);
    popup.classList.remove('on');
    popup.replaceChildren();
    if (on) timer = setTimeout(() => {
      const f = document.createElement('iframe');
      f.src = `demo/popup.html?theme=dark&lang=en`;
      f.title = 'The battery pop-up of the app, with sample data';
      f.tabIndex = -1;
      popup.append(f);
      popup.classList.add('on');
    }, calm.matches ? 0 : 420);
  };
  button.addEventListener('click', () => set(!open));
  frames[0].decode().then(() => draw(0)).catch(() => {});
  Promise.all(frames.map((f) => f.decode().catch(() => {}))).then(() => setTimeout(() => open || set(true), 350));
}

// ── Taking one out ─────────────────────────────────────────────────────────
{
  const say = $('#ear-state');
  for (const b of $$('.bud')) {
    b.addEventListener('click', async () => {
      const side = b.dataset.side;
      player.out.has(side) ? player.out.delete(side) : player.out.add(side);
      b.setAttribute('aria-pressed', player.out.has(side));
      say.textContent = player.out.size ? 'Paused. Put it back in and it carries on.' : 'Both in. Click one to take it out.';
      settle();
    });
  }
}

// ── The microphone ─────────────────────────────────────────────────────────
for (const r of $$('input[name=way]')) r.addEventListener('change', () => setCall($('#way-call').checked));

// ── The equalizer ──────────────────────────────────────────────────────────
{
  const sliders = $$('.bands input');
  const line = $('#eq-line');
  const area = $('#eq-area');
  const presets = $$('[data-preset]');
  const probe = new OfflineAudioContext(1, 1, RATE);
  const N = 160;
  const X = (hz) => (Math.log(hz / 25) / Math.log(20000 / 25)) * 1000;
  const freqs = Float32Array.from({ length: N }, (_, i) => 25 * (20000 / 25) ** (i / (N - 1)));
  // The shape is what the filters really do, not a line drawn through the handles.
  const draw = () => {
    const total = new Float32Array(N);
    EQ_HZ.forEach((frequency, i) => {
      const mag = new Float32Array(N);
      new BiquadFilterNode(probe, { type: i === 0 ? 'lowshelf' : i === 4 ? 'highshelf' : 'peaking', frequency, Q: 0.9, gain: gains[i] })
        .getFrequencyResponse(freqs, mag, new Float32Array(N));
      mag.forEach((m, k) => (total[k] += 20 * Math.log10(m)));
    });
    const d = [...total].map((db, k) => `${k ? 'L' : 'M'}${X(freqs[k]).toFixed(1)} ${(200 - db * 17).toFixed(1)}`).join('');
    line.setAttribute('d', d);
    area.setAttribute('d', `${d}L1000 400L0 400Z`);
  };
  const apply = () => {
    sliders.forEach((s, i) => {
      s.value = gains[i];
      s.setAttribute('aria-valuetext', `${gains[i]} decibels`);
      s.parentElement.style.setProperty('--v', gains[i]);
      s.nextElementSibling.textContent = `${gains[i] > 0 ? '+' : ''}${gains[i]}`;
      player.eq?.[i].gain.setTargetAtTime(gains[i], player.ctx.currentTime, 0.03);
    });
    for (const p of presets) p.setAttribute('aria-pressed', PRESETS[p.dataset.preset].every((v, i) => v === gains[i]));
    draw();
  };
  sliders.forEach((s, i) => {
    s.parentElement.style.left = `${X(EQ_HZ[i]) / 10}%`;
    s.addEventListener('input', () => { gains[i] = +s.value; apply(); });
  });
  for (const p of presets) p.addEventListener('click', () => { gains.splice(0, 5, ...PRESETS[p.dataset.preset]); apply(); });
  apply();
}

// ── What goes over the air ─────────────────────────────────────────────────
for (const r of $$('input[name=mode]')) r.addEventListener('change', () => {
  const byte = $('#byte');
  byte.textContent = r.value;
  if (!calm.matches) byte.animate([{ transform: 'translateY(-.35em)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 220, easing: 'cubic-bezier(.2,.8,.2,1)' });
});

// ── Drawing the sound ──────────────────────────────────────────────────────
{
  const scenes = $$('canvas[data-draw]').map((el) => ({ el, pen: el.getContext('2d'), seen: false, kind: el.dataset.draw, host: el.dataset.host, still: true }));
  const watch = new IntersectionObserver((all) => all.forEach((e) => {
    const s = scenes.find((x) => x.el === e.target);
    s.seen = e.isIntersecting;
    s.still = true;
  }));
  scenes.forEach((s) => watch.observe(s.el));
  addEventListener('resize', () => scenes.forEach((s) => (s.still = true)));
  const levels = new Float32Array(64).map((_, i) => 0.25 + 0.5 * Math.abs(Math.sin(i * 0.55) * Math.cos(i * 0.21)) * (1 - i / 90));
  const trace = new Float32Array(220);
  let head = 0;

  const size = (s) => {
    const k = Math.min(devicePixelRatio || 1, 2);
    const { clientWidth: w, clientHeight: h } = s.el;
    if (s.el.width !== Math.round(w * k) || s.el.height !== Math.round(h * k)) [s.el.width, s.el.height] = [w * k, h * k];
    s.pen.setTransform(k, 0, 0, k, 0, 0);
    s.pen.clearRect(0, 0, w, h);
    s.pen.fillStyle = getComputedStyle(s.el).color;
    return [w, h];
  };
  const tape = (s) => {
    const [w, h] = size(s);
    const step = w / trace.length;
    for (let i = 0; i < trace.length; i++) {
      const v = Math.max(0.012, trace[(head + i) % trace.length]);
      s.pen.fillRect(i * step, (h * (1 - v)) / 2, Math.max(1, step * 0.55), h * v);
    }
  };
  const bars = (s) => {
    const [w, h] = size(s);
    const some = s.host ? 32 : levels.length; // fewer bars on the small screens
    const step = w / some;
    for (let i = 0; i < some; i++) {
      const at = (i * levels.length) / some;
      const gone = s.host ? s.host !== player.host || !audible() : player.call && 40 * 450 ** (i / 64) > 7000;
      const v = Math.max(s.host ? 4 : 2, gone ? 0 : levels[at] * h);
      s.pen.fillRect(i * step, h - v, step * 0.62, v);
    }
  };
  trace.forEach((_, i) => (trace[i] = 0.12 + 0.5 * Math.abs(Math.sin(i * 0.31) * Math.sin(i * 0.047 + 1))));

  let last = 0;
  const tick = (now) => {
    requestAnimationFrame(tick);
    const live = audible() && player.scope && player.ctx.state === 'running';
    if (!live && !scenes.some((s) => s.seen && s.still)) return;
    if (live && now - last > 26) {
      last = now;
      player.scope.getByteTimeDomainData(wave);
      let peak = 0;
      for (const v of wave) peak = Math.max(peak, Math.abs(v - 128) / 128);
      trace[head] = Math.min(1, peak * 1.2);
      head = (head + 1) % trace.length;
      player.scope.getByteFrequencyData(bins);
      for (let i = 0; i < levels.length; i++) {
        const a = Math.floor((40 * (18000 / 40) ** (i / 64)) / (RATE / 2048));
        const b = Math.max(a + 1, Math.floor((40 * (18000 / 40) ** ((i + 1) / 64)) / (RATE / 2048)));
        let m = 0;
        for (let k = a; k < b; k++) m = Math.max(m, bins[k]);
        // Highs always carry less energy: lift them so that they can be seen.
        levels[i] = m ? Math.min(1, Math.max(0, (m + i * 1.5 - 78) / 190)) ** 1.25 : 0;
      }
    }
    for (const s of scenes) if (s.seen) { s.kind === 'tape' ? tape(s) : bars(s); s.still = false; }
  };
  requestAnimationFrame(tick);
}

// ── Copy buttons ───────────────────────────────────────────────────────────
for (const box of $$('[data-copy]')) {
  const code = $('code', box);
  const button = document.createElement('button');
  button.type = 'button';
  button.textContent = 'Copy';
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = 'Copied';
    } catch {
      getSelection().selectAllChildren(code);
      button.textContent = 'Selected';
    }
    setTimeout(() => (button.textContent = 'Copy'), 1800);
  });
  box.append(button);
}

// The app itself is only loaded when somebody gets near it.
{
  const f = $('#app');
  new IntersectionObserver(([e], me) => {
    if (!e.isIntersecting) return;
    me.disconnect();
    f.src = f.dataset.src;
  }, { rootMargin: '600px' }).observe(f);
}
