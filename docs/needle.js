"use strict";
(() => {
  const $ = (id) => document.getElementById(id);
  const tracks = window.tracks;
  const box = document.querySelector(".console"), hero = document.querySelector(".hero");
  const rows = [...document.querySelectorAll(".row")];
  const still = matchMedia("(prefers-reduced-motion: reduce)");
  const TAU = 2 * Math.PI;
  const clamp = (x, a = 0, b = 1) => Math.min(Math.max(x, a), b);

  // Light the button for the visitor's system.
  const agent = navigator.userAgent;
  const os = /Android|iPhone|iPad/.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1) ? null
    : /Windows/.test(agent) ? "windows" : /Mac/.test(agent) ? "mac" : /Linux|X11/.test(agent) ? "linux" : null;
  const mine = os && document.querySelector(`[data-os=${os}] .button`);
  if (mine) {
    mine.classList.add("lit");
    $("get").href = mine.href;
    $("get").textContent = mine.textContent;
  }

  // The app's springs and feels (crates/app/src/motion.rs): angular frequency, damping.
  const SMOOTH = [22, 0.95], FLYING = [15, 0.78], NEEDLE = [15.5, 0.82];
  const springs = {};
  let dt = 0, moving = false;
  function to(name, target, [w, z], start = target) {
    const s = springs[name] ??= { x: start, v: 0 };
    if (still.matches) { s.x = target; s.v = 0; return target; }
    const steps = Math.max(Math.ceil(dt / 0.004), 1), h = dt / steps;
    for (let i = 0; i < steps; i++) {
      s.v += (w * w * (target - s.x) - 2 * z * w * s.v) * h;
      s.x += s.v * h;
    }
    const scale = Math.max(Math.abs(target), 1);
    if (Math.abs(s.x - target) < 0.0008 * scale && Math.abs(s.v) < 0.01 * scale) { s.x = target; s.v = 0; }
    else moving = true;
    return s.x;
  }
  const forget = (name) => { delete springs[name]; };

  // The app's own colour for each hour of the key wheel: a circle in OKLab.
  const mix = (a, b, t) => a.map((x, i) => x + (b[i] - x) * t);
  const rgb = (c, a = 1) => `rgb(${c.map(Math.round).join(" ")} / ${a})`;
  const CAP = [98, 102, 102], LAMP = [243, 190, 87], PAPER = [242, 223, 174], INK = [39, 35, 29], WHITE = [255, 255, 255];
  const SHEET = mix(PAPER, WHITE, 0.28);
  function hourColor(cam) {
    const h = (parseInt(cam) - 1) / 12 * TAU + 2.6;
    const [L, c] = cam.endsWith("A") ? [0.60, 0.105] : [0.71, 0.10], a = c * Math.cos(h), b = c * Math.sin(h);
    const l = (L + 0.39633778 * a + 0.21580376 * b) ** 3, m = (L - 0.105561346 * a - 0.06385417 * b) ** 3, s = (L - 0.08948418 * a - 1.2914855 * b) ** 3;
    return [4.0767417 * l - 3.3077116 * m + 0.23096994 * s, -1.268438 * l + 2.6097574 * m - 0.3413194 * s, -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s]
      .map((v) => 255 * (v <= 0.0031308 ? 12.92 * clamp(v) : 1.055 * clamp(v) ** (1 / 2.4) - 0.055));
  }
  const hour = (cam) => parseInt(cam) % 12;
  window.hourColor = (cam) => rgb(hourColor(cam)); // for check.js
  for (const cap of document.querySelectorAll(".cap")) {
    cap.style.background = rgb(hourColor(cap.dataset.cam));
    cap.style.setProperty("--turn", hour(cap.dataset.cam) * 30 + "deg");
  }

  // Tempo counter: three digits and a red tenth, each wheel a little slower than the last.
  const wheels = [0, 1, 2, 3].map(() => {
    const digit = document.createElement("span"), strip = document.createElement("span");
    digit.className = "digit";
    strip.textContent = "\u00a0\n0\n1\n2\n3\n4\n5\n6\n7\n8\n9";
    digit.append(strip);
    $("counter").append(digit);
    return strip;
  });

  const bars = tracks[0].peaks.map(() => $("wave").appendChild(document.createElement("i")));
  const head = $("wave").appendChild(document.createElement("b"));
  const ticks = [...document.querySelectorAll(".ticks path")];

  // Nothing here makes a sound: time moves on, and the needle jumps to made-up levels
  // on the beat.
  let at = 0, time = 0, playing = !still.matches, running = false, last = 0, seen = false, turn = 0, color = CAP;
  let beatSeen = -1, accent = 1;
  function level() {
    const beat = time * tracks[at].bpm / 60, n = Math.floor(beat);
    if (n !== beatSeen) {
      beatSeen = n;
      accent = (n % 4 === 0 ? 1 : 0.55) + Math.random() * 0.45;
    }
    return -9 + 9 * accent * Math.exp(-3.2 * (beat - n)) + Math.random() * 1.5;
  }

  function show(i) {
    const t = tracks[i];
    at = i;
    time = 0;
    beatSeen = -1;
    rows.forEach((r, n) => r.setAttribute("aria-pressed", n === i));
    $("key").textContent = t.key || "–";
    $("cam").textContent = t.cam || "no clear key";
    $("kind").textContent = t.kind;
    $("bpm").textContent = t.bpm + " BPM";
    // The short way round.
    turn = (t.cam ? hour(t.cam) : 0) + 12 * Math.round((turn - (t.cam ? hour(t.cam) : 0)) / 12);
    if (t.cam) color = hourColor(t.cam);
    forget("wave");
    toss();
    printCard(t.card);
    wake();
  }

  // Seven clicks in three and a half seconds, anywhere on it, is more than the machine can take.
  const JAM = ["PAPER JAM", "you", "slow down!!", "Percussive maintenance"];
  let jam = 0, spew = 0, rattle = 0, clicks = [], spun = [0, 0, 0, 0];
  function strain() {
    const now = performance.now();
    clicks = [...clicks.filter((t) => now - t < 3500), now];
    if (clicks.length < 7 || still.matches) return;
    clicks = [];
    play(true);
    jam = 3.4;
    spew = 0;
    toss();
    printCard(JAM);
    $("key").textContent = "JAM";
    $("cam").textContent = "paper";
    $("kind").textContent = "Help";
    burst();
  }
  function jammed() {
    jam -= dt;
    // It coughs the paper back out.
    for (spew += dt * (jam > 0.7 ? 13 : 0); spew >= 1; spew--) cough();
    if ((rattle -= dt) <= 0) {
      rattle = 0.09;
      spun = spun.map(() => Math.floor(Math.random() * 10));
    }
    const shake = 3 * clamp(jam / 0.6);
    box.style.transform = `translate(${(Math.random() - 0.5) * shake}px, ${(Math.random() - 0.5) * shake}px)`;
    if (jam > 0) return;
    jam = 0;
    box.style.transform = "";
    show(at);
  }
  function cough() {
    const sheet = printed;
    toss();
    printed = sheet;
    const b = balls.at(-1), a = -Math.PI / 2 + (Math.random() - 0.65) * 1.5, force = 1100 + 900 * Math.random();
    b.time = 1;
    b.x = b.left + b.w * (0.15 + 0.7 * Math.random());
    b.y = b.from;
    b.turn = Math.random() * TAU;
    letGo(b, Math.cos(a) * force, Math.sin(a) * force);
  }

  // Most of these stay the same from one frame to the next.
  const worn = new Map();
  function dress(element, property, value) {
    if (worn.get(element) === value) return;
    worn.set(element, value);
    element.style[property] = value;
  }

  function draw() {
    const t = tracks[at], live = (playing || jam > 0) && seen;
    const part = time / t.length, percent = Math.round(part * 100);
    if (+$("wave").getAttribute("aria-valuenow") !== percent) $("wave").setAttribute("aria-valuenow", percent);

    const vu = level();
    const x = to("needle", !live ? -0.045 : jam ? 1.03 : still.matches ? 0.6 : Math.min(10 ** ((vu - 3) / 20), 1.03), NEEDLE, -0.045);
    // Jammed, it beats against the end stop.
    $("hand").setAttribute("transform", `rotate(${(clamp(jam ? x + Math.random() * 0.03 : x, -0.06, 1.06) - 0.5) * 89.4} 152 156.5)`);
    const bulb = clamp(to("bulb", live ? (jam ? 0.75 + 0.25 * Math.sin(jam * 12) : 1) : 0, [9, 1], 0));
    dress($("paper"), "fill", rgb(mix(PAPER.map((c) => c / 2), PAPER, 0.25 + 0.75 * bulb)));
    $("glow").style.opacity = bulb;

    const row = rows[at].parentElement;
    $("pick").style.transform = `translateY(${to("pick", row.offsetTop, SMOOTH)}px)`;
    $("pick").style.height = row.offsetHeight + "px";

    const grown = to("wave", 1, [14, 0.78], 0);
    bars.forEach((bar, i) => {
      const up = clamp(grown * 1.7 - i / bars.length * 0.7, 0, 1.08);
      const shiver = jam ? 0.6 + 0.4 * Math.sin(i * 0.9 + jam * 34) : 1;
      dress(bar, "transform", `scaleY(${(shiver * Math.max(Math.sqrt(t.peaks[i] / 100), 0.03) * up).toFixed(3)})`);
      const done = i / bars.length < part;
      if (bar.classList.contains("done") !== done) bar.classList.toggle("done", done);
    });
    head.style.left = `calc(10px + (100% - 20px) * ${part})`;

    const angle = to("knob", turn + (jam ? 1.2 * Math.sin(jam * 21) : 0), FLYING), lit = clamp(to("colour", t.cam ? 1 : 0, SMOOTH));
    dress($("cap"), "fill", rgb(mix(CAP, color, lit)));
    $("knob").setAttribute("transform", `rotate(${angle * 30} 50 50)`);
    ticks.forEach((tick, h) => {
      const off = Math.abs((((angle - h + 6) % 12) + 12) % 12 - 6);
      dress(tick, "stroke", rgb(mix([150, 152, 150], LAMP, (1 - Math.min(off, 1)) * lit)));
    });

    const digits = jam ? spun.join("") : String(t.bpm).padStart(3, " ") + "0";
    wheels.forEach((w, i) => { dress(w, "transform", `translateY(${-38 * (to("digit" + i, digits[i] === " " ? -1 : +digits[i], [15 - i, 0.74], -1) + 1)}px)`); });

    drawRecord(live && !still.matches, live || time > 0.001 ? part : null);
    const out = to("card", 1, SMOOTH, 0);
    $("tag").style.transform = `translateY(${(out - 1) * 108}%)`;
  }

  // A canvas as sharp as the screen.
  function sharp(canvas, w, h) {
    const scale = Math.min(devicePixelRatio || 1, 2), W = Math.round(w * scale), H = Math.round(h * scale);
    if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
    const c = canvas.getContext("2d");
    c.setTransform(scale, 0, 0, scale, 0, 0);
    return c;
  }

  // The turntable (crates/app/src/deck.rs).
  let platter = 0;
  function drawRecord(spinning, part) {
    // The canvas is larger than its place on the page, so that the shadow fits.
    const c = sharp($("record"), 92, 80), r = 25, m = [37, 40];
    platter = (platter + to("platter", spinning ? (jam ? -26 : 3.49) : 0, [7, 1], 0) * dt) % TAU;
    const dot = (x, y, r, fill) => { c.beginPath(); c.arc(x, y, r, 0, TAU); c.fillStyle = fill; c.fill(); };
    const line = (a, b, width, stroke) => { c.beginPath(); c.moveTo(...a); c.lineTo(...b); c.lineWidth = width; c.strokeStyle = stroke; c.stroke(); };
    c.clearRect(0, 0, 92, 80);
    c.shadowColor = "rgb(0 0 0 / .5)"; c.shadowBlur = 9; c.shadowOffsetY = 3;
    dot(...m, r + 2, "#838786");
    c.shadowColor = "transparent";
    dot(...m, r, "#121314");
    for (let i = 0; i < 6; i++) {
      c.beginPath(); c.arc(...m, r * (0.42 + 0.09 * i), 0, TAU);
      c.lineWidth = 0.6; c.strokeStyle = `rgb(255 255 255 / ${i % 3 ? 0.06 : 0.12})`; c.stroke();
    }
    // Light glances off the grooves in two wedges that stay put while it turns.
    for (const [middle, strength] of [[-0.9, 0.31], [Math.PI - 0.9, 0.18]]) {
      for (let i = -6; i < 6; i++) {
        c.beginPath(); c.moveTo(...m); c.arc(...m, r * 0.97, middle + i * 0.07, middle + (i + 1.15) * 0.07);
        c.fillStyle = `rgb(255 255 255 / ${strength * 0.6 * (1 - ((i + 0.5) / 6) ** 2)})`; c.fill();
      }
    }
    const on = (a, d) => [m[0] + Math.cos(platter + a) * d * r, m[1] + Math.sin(platter + a) * d * r];
    line(on(0, 0.62), on(0.05, 0.86), 1, "rgb(255 255 255 / .2)");
    const face = mix(CAP, color, clamp(springs.colour?.x ?? 0));
    dot(...m, r * 0.37, rgb(face));
    line(on(2.2, 0.27), on(3.4, 0.27), 1.3, rgb(INK, 0.75));
    dot(...on(-0.6, 0.22), 1.3, rgb(INK, 0.75));
    dot(...m, 1.6, "#d9dad6");

    const groove = to("arm", part === null ? 1.24 : 0.93 - 0.47 * clamp(part), [13, 0.9], 1.24) * r;
    const pivot = [m[0] + 1.05 * r, m[1] - 0.85 * r], back = [m[0] - pivot[0], m[1] - pivot[1]];
    const far = Math.hypot(...back), reach = 1.25 * r;
    const a = Math.atan2(back[1], back[0]) - Math.acos(clamp((far * far + reach * reach - groove * groove) / (2 * far * reach), -1, 1));
    const along = (d) => [pivot[0] + Math.cos(a) * d, pivot[1] + Math.sin(a) * d];
    c.save(); c.translate(1, 2.5); line(pivot, along(reach), 2, "rgb(0 0 0 / .35)"); c.restore();
    line(along(-0.2 * r), along(reach - 0.2 * r), 1.6, "#c9cbc7");
    line(along(reach - 0.2 * r), along(reach), 3.6, "#27231d");
    dot(...pivot, r * 0.14, "#9a9d9b");
    dot(...pivot, r * 0.07, "#3a3d3e");
  }

  // The index card (crates/app/src/card.rs), printed once per sound.
  let printed = null;
  function printCard(card) {
    const w = $("tag").clientWidth, h = $("tag").clientHeight, sheet = document.createElement("canvas");
    const c = sharp(sheet, w, h);
    c.fillStyle = rgb(SHEET); c.fillRect(0, 0, w, h);
    const shade = c.createLinearGradient(0, 0, 0, 9);
    shade.addColorStop(0, "rgb(0 0 0 / .27)"); shade.addColorStop(1, "rgb(0 0 0 / 0)");
    c.fillStyle = shade; c.fillRect(0, 0, w, 9);
    c.textBaseline = "middle";
    const write = (text, x, y, font, ink) => { c.font = font; c.fillStyle = ink; c.fillText(text, x, y, w - x - 11); };
    write(card[0], 11, 20, '15px "Fira Sans", sans-serif', rgb(INK));
    c.fillStyle = "rgb(196 67 51 / .7)"; c.fillRect(0, 31, w, 1);
    ["Artist", "Album", "Genre"].forEach((name, i) => {
      const y = 42 + i * 21;
      c.fillStyle = "rgb(76 132 184 / .28)"; c.fillRect(0, y + 10.5, w, 1);
      write(name, 11, y + 1, '500 12px "Roboto Condensed", sans-serif', rgb(INK, 0.62));
      write(card[i + 1], 63, y + 1, '13.5px "Fira Sans", sans-serif', rgb(INK));
    });
    printed = sheet;
    sharp($("tag"), w, h).drawImage(sheet, 0, 0, w, h);
    forget("card");
  }

  // The old card is torn off, crumpled and thrown (crates/app/src/litter.rs), here into
  // a bin that pops up for it.
  const TEAR = 0.20, FROM = 0.15, FOR = 0.30, THROWN = 0.27, GRAVITY = 2500;
  // Phones fold the card into fewer, larger pieces, and spin a picture of the finished ball.
  const small = matchMedia("(pointer: coarse)"), patch = () => small.matches ? 30 : 20;
  const ease = (t) => { t = clamp(t); return t * t * (3 - 2 * t); };
  const fold = (x) => 4 * Math.abs(x - Math.floor(x + 0.5)) - 1;
  const balls = [];
  const BIN = { top: 52, bottom: 39, height: 100 };
  // Where paper comes to rest, from the middle of the bottom.
  const HEAP = [[-13, -28], [14, -29], [-3, -58], [18, -76], [-17, -84]];
  // Enough for anyone's clicking; past it the oldest ball in the air makes way.
  const MOST = 60;
  let binUp = false;

  function place() {
    const h = hero.getBoundingClientRect(), pitch = document.querySelector(".pitch").getBoundingClientRect(), side = box.getBoundingClientRect();
    const beside = pitch.right < side.left && side.bottom - pitch.bottom > BIN.height + 50;
    return { x: pitch.left - h.left + BIN.top + (beside ? 6 : 20), y: beside ? side.bottom - h.top - 4 : h.height - 18 };
  }

  function toss() {
    if (!printed || still.matches) return;
    const h = hero.getBoundingClientRect(), r = $("tag").getBoundingClientRect();
    const w = r.width, tall = r.height, x = r.left - h.left, y = r.top - h.top;
    const slot = box.querySelector(".slip").getBoundingClientRect().top - h.top + 3;
    const nx = Math.max(Math.ceil(w / patch()), 2), ny = Math.max(Math.ceil(tall / patch()), 2);
    const radius = Math.sqrt(w * tall) * 0.14, chance = [], folded = [];
    for (let i = 0; i < (nx + 1) * (ny + 1); i++) {
      const u = i % (nx + 1) / nx, v = Math.floor(i / (nx + 1)) / ny, any = () => Math.random() - 0.5;
      // Folded along slanted creases, with every corner knocked about.
      const d = [fold(u * 1.7 + v * 0.45) + any(), fold(v * 1.4 - u * 0.5 + 0.2) + any(), fold(u * 1.1 + v * 1.3 + 0.6) + any()];
      const length = Math.max(Math.hypot(...d), 0.05);
      chance.push(Math.random());
      const reach = radius * (0.62 + 0.38 * chance[i]) * Math.sqrt(Math.min(length, 1)) / length;
      folded.push(d.map((k) => k * reach));
    }
    if (balls.length >= MOST) balls.splice(Math.max(balls.findIndex((b) => !b.slot), 0), 1);
    balls.push({ sheet: printed, from: slot, w, tall, left: x, top: y, nx, ny, radius, chance, folded, time: 0, x: x + w / 2 - 6, // One that had barely come out is pulled from the slot as it crumples.
      y: Math.max(y + tall / 2 + 26, slot + radius + 6), vx: 0, vy: 0, turn: 0, spin: -7 - 5 * Math.random(), thrown: false, slot: null, still: null, loose: false, bounced: false });
    printed = null;
  }

  function fall(b, bin) {
    b.time += dt;
    if (b.time < THROWN) return;
    const mouth = bin.y - BIN.height;
    if (!b.thrown) {
      // Just hard enough to come down in the bin.
      b.thrown = true;
      binUp = true;
      const peak = Math.max(Math.min(b.y, mouth) - 300, b.radius + 6);
      b.vy = -Math.sqrt(2 * GRAVITY * Math.max(b.y - peak, 1));
      const flight = -b.vy / GRAVITY + Math.sqrt(2 * Math.max(mouth - peak, 1) / GRAVITY);
      b.vx = (bin.x - b.x) / flight;
    }
    b.vy += GRAVITY * dt;
    b.x += b.vx * dt;
    b.y += b.vy * dt;
    b.turn += b.spin * dt;
    const full = balls.filter((o) => o.slot).length >= HEAP.length;
    if (!b.slot && b.vy > 0 && b.y > mouth - b.radius * (full ? 0.9 : 0.4)) {
      // The bin takes the knock.
      knock(b.vx * 0.0045, 2.2);
      if (full) {
        // No room: off the heap, and out.
        const way = Math.random() < 0.35 ? -1 : 1;
        letGo(b, way * (140 + 320 * Math.random()), -480 - 380 * Math.random());
        return;
      }
      b.slot = HEAP.find((place) => !balls.some((o) => o.slot === place));
      b.vx *= 0.12;
      b.spin *= 0.35;
    }
    if (b.slot) {
      b.x += (bin.x + b.slot[0] - b.x) * Math.min(dt * 14, 1);
      const floor = bin.y + b.slot[1];
      if (b.y > floor) {
        b.y = floor;
        b.vy *= -0.22;
        b.spin *= 0.4;
        if (Math.abs(b.vy) < 60 && Math.abs(bin.x + b.slot[0] - b.x) < 1) settle(b);
      }
    }
  }

  function knock(lean, squash) {
    springs.lean = { x: springs.lean?.x ?? 0, v: lean };
    springs.squash = { x: springs.squash?.x ?? 0, v: squash };
  }

  // Once crumpled, a picture of the ball can stand in for it, and costs next to nothing.
  function freeze(b) {
    if (b.still) return;
    const size = b.radius * 2.6, picture = document.createElement("canvas");
    const c = sharp(picture, size, size);
    c.translate(size / 2 - b.x, size / 2 - b.y);
    crumple(c, b);
    b.still = { picture, size, turn: b.turn };
    b.sheet = b.pattern = null;
  }
  function settle(b) {
    freeze(b);
    b.rest = true;
    b.x = b.slot[0];
    b.y = b.slot[1];
  }
  function stamp(c, b) {
    const { picture, size, turn } = b.still;
    c.save();
    c.translate(b.x, b.y); c.rotate(b.turn - turn);
    c.drawImage(picture, -size / 2, -size / 2, size, size);
    c.restore();
  }
  function shadow(c, b, strength) {
    const g = c.createRadialGradient(b.x + 4, b.y + 9, 0, b.x + 4, b.y + 9, b.radius * 1.25);
    g.addColorStop(0, `rgb(0 0 0 / ${0.47 * strength})`); g.addColorStop(1, "rgb(0 0 0 / 0)");
    c.fillStyle = g; c.fillRect(b.x - 2 * b.radius, b.y - 2 * b.radius, 5 * b.radius, 5 * b.radius);
  }

  // From here on it belongs to the window rather than the page: it bounces off one edge,
  // and falls out past the next.
  function letGo(b, vx, vy) {
    freeze(b);
    const h = hero.getBoundingClientRect();
    if (b.rest) { const bin = place(); b.x += bin.x; b.y += bin.y; }
    b.x += h.left; b.y += h.top;
    Object.assign(b, { slot: null, rest: false, loose: true, bounced: false, vx, vy, spin: (vx < 0 ? -1 : 1) * (5 + 9 * Math.random()) });
  }
  function fly(b, W, H) {
    const before = [b.x, b.y], r = b.radius * 0.8;
    b.vy += GRAVITY * dt;
    b.x += b.vx * dt;
    b.y += b.vy * dt;
    b.turn += b.spin * dt;
    if (b.bounced) return;
    const hit = () => { b.bounced = true; b.spin *= -0.7; };
    if ((b.x < r && b.vx < 0 && before[0] >= r) || (b.x > W - r && b.vx > 0 && before[0] <= W - r)) { b.x = before[0]; b.vx *= -0.6; hit(); }
    else if (b.y < r && b.vy < 0 && before[1] >= r) { b.y = before[1]; b.vy *= -0.45; hit(); }
    else if (b.y > H - r && b.vy > 0 && before[1] <= H - r) { b.y = before[1]; b.vy *= -0.5; hit(); }
  }

  function burst() {
    const out = balls.filter((b) => b.slot);
    for (const b of out) {
      const a = -Math.PI / 2 + (Math.random() - 0.4) * 1.9, force = 1100 + 900 * Math.random();
      letGo(b, Math.cos(a) * force, Math.sin(a) * force);
    }
    knock((Math.random() - 0.5) * (out.length ? 9 : 5), out.length ? -5 : 2);
    if (out.length) springs.hop = { x: 0, v: -520 };
    wake();
  }

  // Where a corner of the grid is now.
  function corner(b, i) {
    const u = i % (b.nx + 1) / b.nx, v = Math.floor(i / (b.nx + 1)) / b.ny, odd = b.chance[i];
    let x = b.left + u * b.w, y = b.top + v * b.tall;
    // The tear runs from right to left. What is loose hangs from what still holds.
    const torn = 1 - Math.min(b.time / TEAR, 1), loose = Math.max(u - torn, 0), tilt = loose * 0.34;
    if (i <= b.nx && u > torn) y += 1 + 6 * odd;
    if (loose > 0) {
      const hx = b.left + torn * b.w, dx = x - hx, dy = y - b.top, e = ease(b.time / THROWN);
      x = hx - Math.sin(tilt) * dy + Math.cos(tilt) * dx - 6 * e;
      y = b.top + Math.cos(tilt) * dy + Math.sin(tilt) * dx + 26 * e;
    }
    const lift = 14 * loose * Math.sin(v * 5 + b.time * 22), into = ease((b.time - FROM - 0.09 * odd) / (FOR - 0.09));
    if (!into) return [x, y, lift];
    let [fx, fy, fz] = b.folded[i];
    // It turns end over end while spinning, so every side comes by.
    let s = Math.sin(b.turn * 0.7), c = Math.cos(b.turn * 0.7);
    [fy, fz] = [fy * c - fz * s, fy * s + fz * c];
    s = Math.sin(b.turn); c = Math.cos(b.turn);
    [fx, fy] = [fx * c - fy * s, fx * s + fy * c];
    return [x + (b.x + fx - x) * into, y + (b.y + fy - y) * into, lift + (fz - lift) * into];
  }

  function crumple(c, b) {
    const corners = b.folded.map((_, i) => corner(b, i)), crumpled = ease((b.time - FROM) / FOR);
    const w = b.w / b.nx, h = b.tall / b.ny, scale = b.sheet.width / b.w, order = [];
    b.pattern ??= c.createPattern(b.sheet, "repeat");
    for (let i = 0; i < b.nx * b.ny; i++) {
      const k = Math.floor(i / b.nx) * (b.nx + 1) + i % b.nx, q = [corners[k], corners[k + 1], corners[k + b.nx + 1], corners[k + b.nx + 2]];
      order.push([q[0][2] + q[1][2] + q[2][2] + q[3][2], i, q]);
    }
    order.sort((a, z) => a[0] - z[0]);
    for (const [, i, [p, q, r, s]] of order) {
      // Light from the upper left, by which way the patch faces.
      const a = [0, 1, 2].map((k) => s[k] - p[k]), z = [0, 1, 2].map((k) => r[k] - q[k]);
      const n = [a[1] * z[2] - a[2] * z[1], a[2] * z[0] - a[0] * z[2], a[0] * z[1] - a[1] * z[0]];
      const front = n[2] >= 0, way = (front ? 1 : -1) / Math.max(Math.hypot(...n), 0.001);
      const lit = clamp((-0.42 * n[0] - 0.62 * n[1] + 0.66 * n[2]) * way, -0.3, 1);
      const bright = 1 + (0.60 + 0.42 * Math.max(lit, 0) + 0.1 * Math.min(lit, 0) - 1) * Math.max(crumpled, 0.25);
      const quad = () => { c.beginPath(); c.moveTo(p[0], p[1]); c.lineTo(q[0], q[1]); c.lineTo(s[0], s[1]); c.lineTo(r[0], r[1]); c.closePath(); };
      const paper = rgb(SHEET.map((k) => Math.min(k * bright * (front ? 1 : 0.93), 255)));
      quad();
      c.fillStyle = c.strokeStyle = paper; c.lineWidth = 0.8;
      c.fill(); c.stroke();
      if (!front) continue;
      const sx = i % b.nx * w, sy = Math.floor(i / b.nx) * h;
      // Each half is a triangle cut from the sheet, in the sheet's own pixels. Filling it with
      // the sheet as a pattern spares a clip, and those are what phones are slowest at.
      c.fillStyle = b.pattern;
      for (const [o, ex, ey, far] of [[p, q, r, false], [s, r, q, true]]) {
        // The second half is laid from the opposite corner.
        const f = far ? -1 : 1, x = (sx + (far ? w : 0)) * scale, y = (sy + (far ? h : 0)) * scale, W = f * w * scale, H = f * h * scale;
        const xx = (ex[0] - o[0]) / W, xy = (ex[1] - o[1]) / W, yx = (ey[0] - o[0]) / H, yy = (ey[1] - o[1]) / H;
        c.save();
        c.transform(xx, xy, yx, yy, o[0] - xx * x - yx * y, o[1] - xy * x - yy * y);
        c.beginPath(); c.moveTo(x, y); c.lineTo(x + W, y); c.lineTo(x, y + H); c.closePath();
        c.fill();
        c.restore();
      }
      if (bright < 1) { quad(); c.fillStyle = `rgb(20 14 6 / ${(1 - bright) * 0.9})`; c.fill(); }
    }
  }

  // A wire basket. The far side is drawn before the paper and the near side after.
  function basket(c, near) {
    const { top, bottom, height } = BIN, half = (t) => bottom + (top - bottom) * t, flat = 0.2;
    const hoop = (t, width, color, a = near ? 0 : Math.PI, z = near ? Math.PI : TAU) => {
      c.beginPath(); c.ellipse(0, -height * t, half(t), half(t) * flat, 0, a, z);
      c.lineWidth = width; c.strokeStyle = color; c.stroke();
    };
    if (!near) {
      c.beginPath(); c.ellipse(2, 3, bottom * 1.25, bottom * 0.3, 0, 0, TAU); c.fillStyle = "rgb(0 0 0 / .28)"; c.fill();
      c.beginPath(); c.ellipse(0, -height, top, top * flat, 0, Math.PI, TAU); c.lineTo(bottom, 0); c.ellipse(0, 0, bottom, bottom * flat, 0, 0, Math.PI); c.closePath();
      c.fillStyle = "rgb(16 18 19 / .55)"; c.fill();
    }
    const wire = near ? "#16181a" : "#0f1112";
    for (let i = 0; i <= 11; i++) {
      const a = (near ? 0 : Math.PI) + i / 11 * Math.PI, x = Math.cos(a), y = Math.sin(a) * flat;
      c.beginPath(); c.moveTo(x * bottom, y * bottom); c.lineTo(x * top, y * top - height);
      c.lineWidth = 1.6; c.strokeStyle = wire; c.stroke();
      if (near) { c.translate(-0.9, 0); c.lineWidth = 0.6; c.strokeStyle = "rgb(255 255 255 / .22)"; c.stroke(); c.translate(0.9, 0); }
    }
    for (const t of [0.27, 0.54, 0.8]) hoop(t, 1.6, wire);
    if (near) {
      hoop(0.03, 6, "#1b1d1f");
      hoop(0.055, 1, "rgb(255 255 255 / .2)");
    }
    hoop(1, 4.5, near ? "#25282a" : "#17191b");
    if (near) { c.translate(0, -1.4); hoop(1, 1, "rgb(255 255 255 / .38)"); c.translate(0, 1.4); }
  }

  let painted = "", aloft = false, ceiling = 0;
  function litter() {
    // Paper at rest stays painted. Drawing it again on every frame would only warm the phone.
    const EDGE = 60, W = hero.clientWidth, H = hero.clientHeight, heap = balls.filter((b) => b.rest).length;
    const scene = `${W} ${H} ${binUp} ${heap}`;
    if (heap === balls.length && !aloft && scene === painted && ["bin", "lean", "squash", "hop"].every((n) => !springs[n]?.v)) return;
    painted = scene;
    // It covers no more of the hero than the paper can reach.
    const top = Math.max(Math.floor(box.querySelector(".slip").getBoundingClientRect().top - hero.getBoundingClientRect().top - 400), 0);
    if (top !== ceiling) $("litter").style.top = `${ceiling = top}px`;
    const c = sharp($("litter"), W + EDGE, H - top), bin = place();
    c.clearRect(0, 0, W + EDGE, H - top);
    c.translate(EDGE, -top);
    // Each ball decides for itself, as one may fill the bin for the next.
    for (const b of balls) if (!b.rest && !b.loose) fall(b, bin);
    const many = small.matches || balls.filter((b) => !b.rest && !b.loose).length > 4;
    const size = to("bin", binUp ? 1 : 0, FLYING, 0), lean = to("lean", 0, [17, 0.22]), squash = to("squash", 0, [24, 0.35]);
    const hop = Math.min(to("hop", 0, [19, 0.35]), 0);
    if (size > 0.02) {
      c.save();
      c.translate(bin.x, bin.y + hop); c.rotate(lean); c.scale(size * (1 + squash), size * (1 - squash));
      basket(c, false);
      for (const b of balls) if (b.rest) stamp(c, b);
      c.translate(-bin.x, -bin.y);
      for (const b of balls) if (b.slot && !b.rest) { if (many) freeze(b); if (b.still) stamp(c, b); else crumple(c, b); }
      c.translate(bin.x, bin.y);
      basket(c, true);
      c.restore();
      $("bin").hidden = false;
      $("bin").style.cssText = `left:${bin.x - BIN.top - 6}px;top:${bin.y - BIN.height - 14}px;width:${2 * BIN.top + 12}px;height:${BIN.height + 28}px`;
    }
    for (const b of balls) {
      if (b.slot || b.loose) continue;
      if (many && b.time > FROM + FOR + 0.1) freeze(b);
      const crumpled = ease((b.time - FROM) / FOR);
      c.save();
      if (b.time < THROWN) { c.beginPath(); c.rect(-EDGE, b.from, W + EDGE, H); c.clip(); }
      if (crumpled) shadow(c, b, crumpled);
      if (b.still) stamp(c, b); else crumple(c, b);
      c.restore();
    }

    const loose = balls.filter((b) => b.loose);
    if (loose.length || aloft) {
      const w = document.documentElement.clientWidth, h = innerHeight, air = sharp($("loose"), w, h);
      air.clearRect(0, 0, w, h);
      for (const b of loose) {
        fly(b, w, h);
        if (b.y - 2 * b.radius > h || b.x < -2 * b.radius || b.x > w + 2 * b.radius) { balls.splice(balls.indexOf(b), 1); continue; }
        shadow(air, b, 0.8);
        stamp(air, b);
      }
      aloft = loose.length > 0;
    }
    if (balls.some((b) => !b.rest) || aloft) moving = true;
  }

  function wake() {
    if (running) return;
    running = true;
    last = performance.now();
    requestAnimationFrame(tick);
  }
  function tick(now) {
    dt = clamp((now - last) / 1000, 0, 0.05);
    last = now;
    moving = false;
    if (jam) {
      jammed();
      moving = true;
    } else if (seen && playing) {
      time += dt;
      if (time >= tracks[at].length) show((at + 1) % tracks.length);
      moving = true;
    }
    draw();
    litter();
    if (moving) requestAnimationFrame(tick);
    else running = false;
  }

  $("bin").addEventListener("click", burst);
  $("bin").addEventListener("pointerenter", () => { knock(0.9, 0); wake(); });
  rows.forEach((row, i) => row.addEventListener("click", () => {
    if (i === at) return play(!playing);
    show(i);
    play(true);
  }));
  box.addEventListener("click", strain);
  box.addEventListener("click", (e) => {
    if (!jam) return;
    e.stopPropagation();
    cough();
  }, true);

  function play(on) {
    playing = on;
    box.classList.toggle("on", on);
    $("play").setAttribute("aria-label", on ? "Pause" : "Play");
    wake();
  }
  for (const id of ["play", "record"]) $(id).addEventListener("click", () => play(!playing));

  // As in the app, a click plays from there, and dragging moves without starting it.
  function seek(part) {
    time = clamp(part, 0, 0.999) * tracks[at].length;
    beatSeen = -1;
    wake();
  }
  const wave = $("wave");
  let held = null;
  const under = (e) => { const r = wave.getBoundingClientRect(); return (e.clientX - r.left - 10) / (r.width - 20); };
  wave.addEventListener("pointerdown", (e) => {
    if (e.button) return;
    held = { x: e.clientX, moved: false };
    wave.setPointerCapture(e.pointerId);
    seek(under(e));
  });
  wave.addEventListener("pointermove", (e) => {
    if (!held) return;
    held.moved ||= Math.abs(e.clientX - held.x) > 4;
    seek(under(e));
  });
  wave.addEventListener("pointerup", () => { if (held && !held.moved) play(true); held = null; });
  wave.addEventListener("pointercancel", () => { held = null; });
  wave.addEventListener("keydown", (e) => {
    const part = time / tracks[at].length;
    const go = { ArrowLeft: part - 0.05, ArrowDown: part - 0.05, ArrowRight: part + 0.05, ArrowUp: part + 0.05, Home: 0, End: 0.999 }[e.key];
    if (go === undefined) return;
    e.preventDefault();
    seek(go);
  });
  addEventListener("resize", () => { painted = ""; printCard(tracks[at].card); springs.card = { x: 1, v: 0 }; delete springs.pick; wake(); });
  still.addEventListener("change", wake);

  // It stops while scrolled out of view. The card needs its lettering first.
  Promise.allSettled(['15px "Fira Sans"', '500 12px "Roboto Condensed"'].map((f) => document.fonts.load(f))).then(() => {
    show(0);
    play(playing);
    // Halfway in, so the first throw is not long in coming.
    time = tracks[0].length / 2;
    new IntersectionObserver((all) => { seen = all.at(-1).isIntersecting; wake(); }).observe(box);
  });
})();
