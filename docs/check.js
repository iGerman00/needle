"use strict";
// The checker: drop a sound, and a card with the answers comes out of the slot.
(() => {
  const $ = (id) => document.getElementById(id);
  const drop = $("drop"), picker = $("picker"), cards = $("cards"), says = $("says"), clear = $("clear");
  const version = document.currentScript.dataset.engine;
  const MOST = 20, LARGEST = 300e6, PATIENCE = 120e3, IDLE = 60e3;
  const idle = says.textContent;
  let worker = null, ready = false, queue = [], now = null, next = 0, timer = 0;

  const el = (tag, name, text) => {
    const e = document.createElement(tag);
    if (name) e.className = name;
    if (text !== undefined) e.textContent = text;
    return e;
  };

  // The engine is fetched on first use, and let go when nothing has been dropped for a while.
  // One timer serves both: patience while a file is being checked, idleness otherwise.
  function start() {
    if (!now) { clearTimeout(timer); timer = setTimeout(stop, IDLE); }
    if (worker) return;
    worker = new Worker("check-worker.js?v=" + version);
    worker.onmessage = ({ data }) => {
      if (data.ready) { ready = true; status(); }
      else if (data.failed) broken();
      else if (now && data.id === now.id) finish(data);
    };
    worker.onerror = broken;
  }
  function stop() {
    clearTimeout(timer);
    worker?.terminate();
    worker = null;
    ready = false;
  }
  function broken() {
    stop();
    queue = [];
    now = null;
    status("The checker did not load. Check your connection and drop the file again.");
  }

  function status(text) {
    const busy = !!now;
    drop.classList.toggle("busy", busy);
    const left = queue.length ? `, ${queue.length} more to go` : "";
    says.textContent = text ?? (!busy ? idle : ready ? `Listening to ${now.file.name}${left}` : "Getting the checker ready");
  }

  function take(files) {
    if (!files.length) return;
    start();
    queue.push(...files.slice(0, MOST).map((file) => ({ id: ++next, file })));
    if (files.length > MOST) print(`${files.length} files`, null, `This page takes ${MOST} at a time, so it checks the first ${MOST}. The app goes through whole folders.`);
    if (!now) work();
  }
  function work() {
    clearTimeout(timer);
    now = queue.shift() ?? null;
    status();
    if (!now) { timer = setTimeout(stop, IDLE); return; }
    if (now.file.size > LARGEST) return finish({ error: "large" });
    start();
    worker.postMessage(now);
    timer = setTimeout(() => { stop(); finish({ error: "slow" }); }, PATIENCE);
  }
  function finish({ result, error }) {
    const why = {
      large: "This file is too large to check in a browser. The app can open it.",
      slow: "This file took too long to check in a browser. The app is faster.",
      unreadable: "The browser could not open this. If it is a folder, use the app.",
      audio: "No readable sound in here. It should be a WAV, AIFF, FLAC, MP3, Ogg, AAC or M4A file.",
    };
    print(now.file.name, result, why[error]);
    work();
  }

  const signed = (x) => x.toFixed(1).replace("-", "\u2212");
  const percent = (x) => Math.round(x * 100) + "%";
  const written = { name: "from the file name", tag: "from its tags" };
  function length(s) {
    if (s >= 900) return "First 15 minutes";
    return s < 60 ? s.toFixed(s < 10 ? 2 : 1) + " s" : `${Math.floor(Math.round(s) / 60)}:${String(Math.round(s) % 60).padStart(2, "0")}`;
  }
  function type(r) {
    const kind = r.kind === "Full mix" || r.form === "Song" ? r.form : `${r.kind} ${r.form.toLowerCase()}`;
    return r.sure || kind === "Song" ? kind : kind + "?";
  }

  function print(name, r, problem) {
    const item = el("li"), card = el("article", "sheet");
    const title = el("h3", "", name);
    title.title = name;
    card.append(title);
    if (problem) card.append(el("p", "problem", problem));
    else {
      const main = el("div", "main"), key = el("div", "is"), tempo = el("div", "is"), what = el("div", "is what");
      const text = r.key ?? r.guess, hour = r.camelot ?? r.guessCamelot;
      const big = el("b", "", text ?? "No key");
      if (!text) big.className = "none";
      if (hour) {
        const cap = el("i", "cap");
        cap.style.background = window.hourColor(hour);
        cap.style.setProperty("--turn", parseInt(hour) % 12 * 30 + "deg");
        big.prepend(cap);
      }
      key.append(big, el("span", "", [r.note ? "root note" : hour, r.key ? written[r.keyFrom] : text && "best guess"].filter(Boolean).join(", ") || "nothing clear"));
      const bpm = el("b", r.bpm ? "" : "none", r.bpm ? String(Math.round(r.bpm * 100) / 100) : "No tempo");
      tempo.append(bpm, el("span", "", r.bpm ? ["BPM", written[r.bpmFrom]].filter(Boolean).join(", ") : r.form === "One-shot" ? "a single hit" : "nothing steady"));
      what.append(el("b", "", type(r)), el("span", "", length(r.seconds)));
      main.append(key, tempo, what);

      const wave = el("div", "print"), top = Math.max(...r.thumb, 1);
      wave.setAttribute("aria-hidden", "true");
      for (const v of r.thumb) wave.append(Object.assign(el("i"), { style: `height:${Math.max(v / top * 100, 3)}%` }));

      const facts = el("dl");
      const quiet = r.lufs === null || r.lufs < -69;
      for (const [label, value] of [
        ["Loudness", quiet ? "Too short or quiet" : signed(r.lufs) + " LUFS"], ["Energy", percent(r.energy)],
        ["True peak", r.peak === null || r.peak < -99 ? "Silent" : signed(r.peak) + " dB"], ["Dance", percent(r.dance)],
      ]) {
        const pair = el("div");
        pair.append(el("dt", "", label), el("dd", "", value));
        facts.append(pair);
      }
      card.append(main, wave, facts);
    }
    const hold = el("div");
    hold.append(card);
    item.append(hold);
    cards.prepend(item);
    while (cards.children.length > 2 * MOST) cards.lastChild.remove();
    clear.hidden = false;
    $("said").textContent = problem ? `${name}: ${problem}` : `${name}: ${[...card.querySelectorAll(".is")].map((e) => [...e.children].map((c) => c.textContent).join(" ")).join(", ")}`;
  }

  drop.onclick = () => { start(); picker.click(); };
  picker.onchange = () => { take([...picker.files]); picker.value = ""; };
  clear.onclick = () => {
    queue = [];
    if (now) { now = null; stop(); }
    status();
    cards.replaceChildren();
    clear.hidden = true;
    drop.focus({ preventScroll: true });
  };

  // A file may land anywhere on the page; without this the browser would leave to open it.
  const carries = (e) => e.dataTransfer?.types.includes("Files");
  let over = 0;
  const lit = (on) => drop.classList.toggle("over", on);
  addEventListener("dragover", (e) => {
    if (!carries(e)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    if (!over) start();
    lit(true);
    // Not every browser says when a drag has left the window.
    clearTimeout(over);
    over = setTimeout(() => { over = 0; lit(false); }, 900);
  });
  addEventListener("dragleave", (e) => { if (!e.relatedTarget) lit(false); });
  addEventListener("drop", (e) => {
    if (!carries(e)) return;
    e.preventDefault();
    clearTimeout(over);
    over = 0;
    lit(false);
    const r = drop.getBoundingClientRect();
    if (r.bottom < 0 || r.bottom > innerHeight - 120) $("check").scrollIntoView();
    take([...e.dataTransfer.files]);
  });
})();
