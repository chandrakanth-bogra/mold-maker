// Runs the mold jobs off the page's main thread so the 3D view never stalls.
// Loads manifold-3d (the geometry kernel) and the app's own wasm, then answers
// each request with run_job.
import Module from "./manifold.js";
import init, { run_job } from "./mold_app.js";

const ready = (async () => {
  const m = await Module();
  m.setup();
  globalThis.__manifold = m;
  await init();
})();

self.onmessage = async (e) => {
  await ready;
  const out = run_job(new Uint8Array(e.data.buffer ?? e.data));
  self.postMessage(out, [out.buffer]);
};
