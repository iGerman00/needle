"use strict";
(() => {
  const $ = (id) => document.getElementById(id);
  const tracks = window.tracks;
  const box = document.querySelector(".console");
  const rows = [...document.querySelectorAll(".row")];
  const still = matchMedia("(prefers-reduced-motion: reduce)");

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

  // The app's own colour for each hour of the key wheel: a circle in OKLab.
  function hourColor(cam) {
    const h = (parseInt(cam) - 1) / 12 * 2 * Math.PI + 2.6;
    const [l, c] = cam.endsWith("A") ? [0.60, 0.105] : [0.71, 0.10];
    return `oklab(${l} ${c * Math.cos(h)} ${c * Math.sin(h)})`;
  }
  const turn = (cam) => parseInt(cam) % 12 * 30;
  for (const cap of document.querySelectorAll(".cap")) {
    cap.style.background = hourColor(cap.dataset.cam);
    cap.style.setProperty("--turn", turn(cap.dataset.cam) + "deg");
  }

  // Tempo counter: three digits and a red tenth.
  const digits = [0, 1, 2, 3].map(() => {
    const digit = document.createElement("span"), strip = document.createElement("span");
    digit.className = "digit";
    strip.textContent = "\u00a0\n0\n1\n2\n3\n4\n5\n6\n7\n8\n9";
    digit.append(strip);
    $("counter").append(digit);
    return strip;
  });
  function count(bpm) {
    const text = String(bpm).padStart(3, " ") + "0";
    digits.forEach((d, i) => { d.style.transform = `translateY(${-38 * (text[i] === " " ? 0 : +text[i] + 1)}px)`; });
  }

  let idle = false, idleFrom = 0, idleBeat = -1, accent = 1;
  let at = 0, audio, gain, meter, samples, source = null, begun = 0, from = 0, asked = 0;
  const buffers = new Map();

  function show(i) {
    at = i;
    const t = tracks[i];
    rows.forEach((r, n) => r.setAttribute("aria-pressed", n === i));
    $("key").textContent = t.key || "–";
    $("cam").textContent = t.cam || "no clear key";
    $("kind").textContent = t.kind;
    $("bpm").textContent = t.bpm + " BPM";
    $("cap").style.fill = t.cam ? hourColor(t.cam) : "#7b7f7f";
    $("pointer").style.transform = `rotate(${t.cam ? turn(t.cam) : 0}deg)`;
    count(t.bpm);
    $("wave").replaceChildren(...t.peaks.map((h) => {
      const bar = document.createElement("i");
      bar.style.setProperty("--h", Math.max(h, 4));
      return bar;
    }));
  }

  async function load(t) {
    if (!buffers.has(t.file)) {
      const answer = await fetch(`sounds/${t.file}.mp3`);
      if (!answer.ok) throw new Error(answer.status);
      buffers.set(t.file, await audio.decodeAudioData(await answer.arrayBuffer()));
    }
    return buffers.get(t.file);
  }

  function silence() {
    if (!source) return;
    source.stop();
    source.disconnect();
    source = null;
  }

  // Until someone presses play the console runs on its own, without sound: time moves
  // on, and the needle jumps to made-up levels on the beat.
  const idleAt = () => (performance.now() - idleFrom) / 1000;
  function rest() {
    idle = false;
    box.classList.remove("idle");
  }
  function idleLevel(t) {
    const beat = t * tracks[at].bpm / 60, n = Math.floor(beat);
    if (n !== idleBeat) {
      idleBeat = n;
      accent = (n % 4 === 0 ? 1 : 0.55) + Math.random() * 0.45;
    }
    return -9 + 9 * accent * Math.exp(-3.2 * (beat - n)) + Math.random() * 1.5;
  }
  function progress(seconds) {
    const { length, peaks } = tracks[at], done = seconds / length * peaks.length;
    [...$("wave").children].forEach((bar, i) => bar.classList.toggle("done", i < done));
  }

  function halt() {
    asked++;
    if (source) from = (audio.currentTime - begun) % tracks[at].length;
    silence();
    box.classList.remove("on");
    $("play").setAttribute("aria-label", "Play");
  }

  async function play(start) {
    const ticket = ++asked, t = tracks[at];
    if (!audio) {
      audio = new AudioContext();
      gain = audio.createGain();
      gain.gain.value = 0.7;
      meter = audio.createAnalyser();
      meter.fftSize = 2048;
      samples = new Float32Array(meter.fftSize);
      meter.connect(gain).connect(audio.destination);
    }
    audio.resume();
    let buffer;
    try { buffer = await load(t); } catch { if (ticket === asked) halt(); return; }
    if (ticket !== asked) return;
    silence();
    source = audio.createBufferSource();
    source.buffer = buffer;
    source.loop = true;
    source.loopEnd = Math.min(t.length, buffer.duration);
    source.connect(meter);
    source.start(0, start);
    begun = audio.currentTime - start;
    box.classList.add("on");
    $("play").setAttribute("aria-label", "Pause");
    wake();
  }

  // The needle is a damped spring that follows voltage, as a real movement does.
  let x = -0.045, v = 0, last = 0, running = false;
  const hand = (t) => $("hand").setAttribute("transform", `rotate(${(t - 0.5) * 89.4} 152 156.5)`);
  function wake() {
    if (running) return;
    running = true;
    last = performance.now();
    requestAnimationFrame(tick);
  }
  function tick(now) {
    const dt = Math.min((now - last) / 1000, 0.05);
    last = now;
    let goal = -0.045;
    if (idle) {
      if (idleAt() >= tracks[at].length) {
        idleFrom = performance.now();
        show((at + 1) % tracks.length);
      }
      goal = 10 ** ((idleLevel(idleAt()) - 3) / 20);
      progress(idleAt());
    } else if (source) {
      meter.getFloatTimeDomainData(samples);
      let sum = 0;
      for (const s of samples) sum += s * s;
      const vu = 10 * Math.log10(sum / samples.length + 1e-9) + 10;
      goal = still.matches ? 0.6 : Math.min(10 ** ((vu - 3) / 20), 1.03);
      progress((audio.currentTime - begun) % tracks[at].length);
    }
    if (still.matches) { x = goal; v = 0; }
    for (let i = 0; i < 4; i++) {
      v += ((goal - x) * 210 - v * 23) * dt / 4;
      x += v * dt / 4;
    }
    hand(x);
    if (source || idle || Math.abs(goal - x) + Math.abs(v) > 0.002) requestAnimationFrame(tick);
    else { hand(goal); running = false; }
  }

  rows.forEach((row, i) => row.addEventListener("click", () => {
    if (i === at && source) return halt();
    const jump = i !== at || idle;
    touched();
    if (jump) { halt(); show(i); from = 0; }
    play(from);
  }));
  $("play").addEventListener("click", () => {
    if (idle) from = idleAt() % tracks[at].length;
    touched();
    if (source) halt(); else play(from);
  });
  $("wave").addEventListener("click", (e) => {
    touched();
    const r = $("wave").getBoundingClientRect();
    from = Math.min(Math.max((e.clientX - r.left - 10) / (r.width - 20), 0), 0.999) * tracks[at].length;
    play(from);
  });

  function touched() {
    rest();
    // Only changes someone asked for are worth reading out.
    $("readout").setAttribute("aria-live", "polite");
    seen.disconnect();
  }
  // It stops while scrolled out of view.
  const seen = new IntersectionObserver(([box_]) => {
    if (box_.isIntersecting === idle) return;
    if (idle) {
      from = idleAt();
      rest();
    } else {
      idle = true;
      idleFrom = performance.now() - from * 1000;
      box.classList.add("idle");
      wake();
    }
  });

  show(0);
  hand(x);
  if (!still.matches) seen.observe(box);
})();
