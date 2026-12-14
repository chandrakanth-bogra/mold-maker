// Geometry calls for the browser build: thin wrappers over manifold-3d
// (loaded by worker.js into globalThis.__manifold). Manifolds live in a
// table and Rust holds their ids; every id is freed from Rust.
const M = () => {
  const m = globalThis.__manifold;
  if (!m) throw new Error("manifold-3d is not loaded");
  return m;
};
const table = new Map();
let nextId = 1;
let lastError = "";
let lastMesh = null;

function put(m) {
  const id = nextId++;
  table.set(id, m);
  return id;
}
function get(id) {
  const m = table.get(id);
  if (!m) throw new Error("no manifold " + id);
  return m;
}
function guard(f) {
  try {
    return f();
  } catch (e) {
    lastError = String((e && e.message) || e);
    return -1;
  }
}

export function mf_last_error() { return lastError; }

export function mf_free(id) {
  const m = table.get(id);
  if (m) { m.delete(); table.delete(id); }
}

export function mf_from_mesh(pos, tri) {
  return guard(() => {
    const { Mesh, Manifold } = M();
    const mesh = new Mesh({ numProp: 3, vertProperties: Float32Array.from(pos), triVerts: Uint32Array.from(tri) });
    mesh.merge();
    return put(new Manifold(mesh));
  });
}

export function mf_empty() {
  return guard(() => put(new (M().Manifold)()));
}

export function mf_bool(op, a, b) {
  return guard(() => {
    const x = get(a), y = get(b);
    return put(op === 0 ? x.add(y) : op === 1 ? x.subtract(y) : x.intersect(y));
  });
}

export function mf_batch(op, ids) {
  return guard(() => {
    const { Manifold } = M();
    const list = Array.from(ids, get);
    return put(op === 0 ? Manifold.union(list) : Manifold.difference(list));
  });
}

export function mf_split(id, nx, ny, nz, off) {
  const r = guard(() => {
    const [a, b] = get(id).splitByPlane([nx, ny, nz], off);
    return [put(a), put(b)];
  });
  return r === -1 ? Int32Array.of(-1, -1) : Int32Array.from(r);
}

export function mf_hull(pts) {
  return guard(() => {
    const arr = [];
    for (let i = 0; i + 2 < pts.length; i += 3) arr.push([pts[i], pts[i + 1], pts[i + 2]]);
    return put(M().Manifold.hull(arr));
  });
}

// SDF sampled on a grid by Rust (positive inside), read back trilinearly.
export function mf_level_set(grid, nx, ny, nz, ox, oy, oz, h, edge) {
  return guard(() => {
    const g = Float32Array.from(grid);
    const at = (i, j, k) => g[(k * ny + j) * nx + i];
    const clamp = (v, n) => (v < 0 ? 0 : v > n - 1.0001 ? n - 1.0001 : v);
    const sdf = (p) => {
      const fx = clamp((p[0] - ox) / h, nx), fy = clamp((p[1] - oy) / h, ny), fz = clamp((p[2] - oz) / h, nz);
      const i = Math.floor(fx), j = Math.floor(fy), k = Math.floor(fz);
      const u = fx - i, v = fy - j, w = fz - k;
      const c00 = at(i, j, k) * (1 - u) + at(i + 1, j, k) * u;
      const c10 = at(i, j + 1, k) * (1 - u) + at(i + 1, j + 1, k) * u;
      const c01 = at(i, j, k + 1) * (1 - u) + at(i + 1, j, k + 1) * u;
      const c11 = at(i, j + 1, k + 1) * (1 - u) + at(i + 1, j + 1, k + 1) * u;
      return (c00 * (1 - v) + c10 * v) * (1 - w) + (c01 * (1 - v) + c11 * v) * w;
    };
    const bounds = {
      min: [ox + h, oy + h, oz + h],
      max: [ox + (nx - 2) * h, oy + (ny - 2) * h, oz + (nz - 2) * h],
    };
    const ls = M().Manifold.levelSet(sdf, bounds, edge, 0, edge * 0.05);
    const out = ls.simplify(edge * 0.1); // merge tiny triangles, booleans after stay quick
    ls.delete();
    return put(out);
  });
}

export function mf_decompose(id) {
  const r = guard(() => get(id).decompose().map(put));
  return r === -1 ? new Int32Array(0) : Int32Array.from(r);
}

export function mf_status(id) {
  const m = table.get(id);
  if (!m) return lastError || "missing";
  const s = m.status();
  return String(s);
}

// positions of the manifold's mesh; triangles come from mf_tris() after
export function mf_positions(id) {
  lastMesh = get(id).getMesh();
  const n = lastMesh.numProp;
  const vp = lastMesh.vertProperties;
  if (n === 3) return vp;
  const out = new Float32Array((vp.length / n) * 3);
  for (let i = 0, o = 0; i < vp.length; i += n, o += 3) {
    out[o] = vp[i]; out[o + 1] = vp[i + 1]; out[o + 2] = vp[i + 2];
  }
  return out;
}

export function mf_tris() {
  const t = lastMesh ? lastMesh.triVerts : new Uint32Array(0);
  lastMesh = null;
  return t;
}
