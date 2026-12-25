"use strict";
// Runs the app's engine (crates/web) away from the page, so the page stays smooth.
// Files are read here and nowhere else: nothing is sent.
const version = new URL(location).search;
let loading = null;
const load = () => loading ??= (async () => {
  const answer = await fetch("check.wasm" + version);
  if (!answer.ok) throw new Error("status " + answer.status);
  const module = await WebAssembly.compile(await answer.arrayBuffer());
  return (await WebAssembly.instantiate(module, {})).exports;
})();
load().then(() => postMessage({ ready: true }), () => postMessage({ failed: true }));

onmessage = async ({ data: { id, file } }) => {
  let engine, bytes;
  try { engine = await load(); } catch { return; }
  try { bytes = new Uint8Array(await file.arrayBuffer()); }
  catch { return postMessage({ id, error: "unreadable" }); }
  try {
    const name = new TextEncoder().encode(file.name);
    const at = engine.needle_room(name.length + bytes.length);
    if (!at) return postMessage({ id, error: "large" });
    // The memory may have moved to make room, so look at it again after every call.
    const room = new Uint8Array(engine.memory.buffer, at, name.length + bytes.length);
    room.set(name);
    room.set(bytes, name.length);
    bytes = null;
    const length = engine.needle_check(name.length);
    const text = new TextDecoder().decode(new Uint8Array(engine.memory.buffer, engine.needle_answer(), length));
    const result = JSON.parse(text);
    postMessage(result.error ? { id, error: "audio" } : { id, result });
  } catch {
    // The engine stopped on this file. The next one gets a fresh start.
    loading = null;
    postMessage({ id, error: "audio" });
  }
};
