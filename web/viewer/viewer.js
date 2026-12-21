// RevCraft zero-dependency WebGL2 + 2D SVG BIM Viewer powered by @revcraft/wasm.
// Build wasm bundle via:
//   cargo build --release --target wasm32-unknown-unknown -p revcraft-wasm
//   wasm-bindgen --target web --out-dir web/viewer/pkg target/wasm32-unknown-unknown/release/revcraft_wasm.wasm

import init, {
  eval_design_json,
  eval_fea_json,
  eval_to_glb,
  eval_to_ifc,
  eval_to_mesh_json,
  eval_to_pdf,
  eval_to_saf_xlsx,
  eval_to_section_svg,
  eval_to_svg,
} from "./pkg/revcraft_wasm.js";

const VS_SRC = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aPos;
uniform mat4 uViewProj;
out vec3 vWorldPos;
void main() {
  vWorldPos = aPos;
  gl_Position = uViewProj * vec4(aPos, 1.0);
}`;

const FS_SRC = `#version 300 es
precision highp float;
in vec3 vWorldPos;
uniform vec4 uColor;
out vec4 fragColor;
void main() {
  vec3 rawN = cross(dFdx(vWorldPos), dFdy(vWorldPos));
  float nLen = length(rawN);
  vec3 n = nLen > 1e-6 ? rawN / nLen : vec3(0.0, 0.0, 1.0);
  vec3 keyDir = normalize(vec3(0.55, 0.35, 0.76));
  vec3 fillDir = normalize(vec3(-0.6, -0.4, 0.5));
  float key = max(dot(n, keyDir), 0.0);
  float fill = max(dot(n, fillDir), 0.0) * 0.35;
  float lit = 0.28 + 0.62 * key + fill;
  fragColor = vec4(uColor.rgb * lit, uColor.a);
}`;

const PICK_FS_SRC = `#version 300 es
precision highp float;
uniform vec4 uPickColor;
out vec4 fragColor;
void main() {
  fragColor = uPickColor;
}`;

const canvas = document.getElementById("viewport");
const svgStage = document.getElementById("svg-stage");
const camHud = document.getElementById("cam-hud");
const scriptEl = document.getElementById("script");
const readoutEl = document.getElementById("readout");
const statusText = document.getElementById("status-text");
const statusDot = document.getElementById("status-dot");
const metricsEl = document.getElementById("metrics");
const inspectorBody = document.getElementById("inspector-body");
const selBadge = document.getElementById("sel-badge");
const chkHidden = document.getElementById("chk-hidden");

const gl = canvas.getContext("webgl2", { antialias: true, alpha: false });
if (!gl) {
  readoutEl.textContent = "WebGL2 is required for the RevCraft 3D viewer.";
  throw new Error("WebGL2 unavailable");
}

function compileShader(type, src) {
  const s = gl.createShader(type);
  gl.shaderSource(s, src);
  gl.compileShader(s);
  if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
    throw new Error(gl.getShaderInfoLog(s) || "shader compile error");
  }
  return s;
}

function createProgram(vsSrc, fsSrc) {
  const prog = gl.createProgram();
  const vs = compileShader(gl.VERTEX_SHADER, vsSrc);
  const fs = compileShader(gl.FRAGMENT_SHADER, fsSrc);
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    throw new Error(gl.getProgramInfoLog(prog) || "program link error");
  }
  return prog;
}

const program = createProgram(VS_SRC, FS_SRC);
const pickProgram = createProgram(VS_SRC, PICK_FS_SRC);

const uViewProj = gl.getUniformLocation(program, "uViewProj");
const uColor = gl.getUniformLocation(program, "uColor");
const uPickViewProj = gl.getUniformLocation(pickProgram, "uViewProj");
const uPickColor = gl.getUniformLocation(pickProgram, "uPickColor");

let pickFbo = null;
let pickTex = null;
let pickDepth = null;
let pickW = 0;
let pickH = 0;

function ensurePickFramebuffer(w, h) {
  if (w <= 0 || h <= 0) return false;
  if (pickFbo && pickW === w && pickH === h) return true;
  if (pickTex) gl.deleteTexture(pickTex);
  if (pickDepth) gl.deleteRenderbuffer(pickDepth);
  if (pickFbo) gl.deleteFramebuffer(pickFbo);

  pickW = w;
  pickH = h;
  pickFbo = gl.createFramebuffer();
  gl.bindFramebuffer(gl.FRAMEBUFFER, pickFbo);

  pickTex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, pickTex);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, pickTex, 0);

  pickDepth = gl.createRenderbuffer();
  gl.bindRenderbuffer(gl.RENDERBUFFER, pickDepth);
  gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT16, w, h);
  gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, pickDepth);

  const status = gl.checkFramebufferStatus(gl.FRAMEBUFFER);
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  if (status !== gl.FRAMEBUFFER_COMPLETE) {
    gl.deleteTexture(pickTex);
    gl.deleteRenderbuffer(pickDepth);
    gl.deleteFramebuffer(pickFbo);
    pickFbo = pickTex = pickDepth = null;
    pickW = pickH = 0;
    return false;
  }
  return true;
}

canvas.addEventListener("webglcontextlost", (e) => {
  e.preventDefault();
  pickFbo = pickTex = pickDepth = null;
  pickW = pickH = 0;
  statusDot.classList.add("err");
  statusText.textContent = "WebGL context lost";
});

let drawables = [];
let selectedPickId = 0;
let activeView = "3d";
const cam = {
  target: [6, 4, 2.5],
  yaw: -0.75,
  pitch: 0.52,
  dist: 22.0,
};

function mat4Perspective(fovy, aspect, near, far) {
  const f = 1.0 / Math.tan(fovy * 0.5);
  const nf = 1.0 / (near - far);
  return new Float32Array([
    f / aspect, 0, 0, 0,
    0, f, 0, 0,
    0, 0, (far + near) * nf, -1,
    0, 0, 2 * far * near * nf, 0,
  ]);
}

function mat4LookAt(eye, center, up) {
  let zx = eye[0] - center[0], zy = eye[1] - center[1], zz = eye[2] - center[2];
  const zl = Math.hypot(zx, zy, zz) || 1;
  zx /= zl; zy /= zl; zz /= zl;
  let xx = up[1] * zz - up[2] * zy;
  let xy = up[2] * zx - up[0] * zz;
  let xz = up[0] * zy - up[1] * zx;
  const xl = Math.hypot(xx, xy, xz) || 1;
  xx /= xl; xy /= xl; xz /= xl;
  const yx = zy * xz - zz * xy;
  const yy = zz * xx - zx * xz;
  const yz = zx * xy - zy * xx;
  return new Float32Array([
    xx, yx, zx, 0,
    xy, yy, zy, 0,
    xz, yz, zz, 0,
    -(xx * eye[0] + xy * eye[1] + xz * eye[2]),
    -(yx * eye[0] + yy * eye[1] + yz * eye[2]),
    -(zx * eye[0] + zy * eye[1] + zz * eye[2]),
    1,
  ]);
}

function mat4Mul(a, b) {
  const out = new Float32Array(16);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      out[c * 4 + r] =
        a[r] * b[c * 4] +
        a[4 + r] * b[c * 4 + 1] +
        a[8 + r] * b[c * 4 + 2] +
        a[12 + r] * b[c * 4 + 3];
    }
  }
  return out;
}

function computeViewProj(w, h) {
  const cp = Math.cos(cam.pitch);
  const eye = [
    cam.target[0] + cam.dist * cp * Math.cos(cam.yaw),
    cam.target[1] + cam.dist * cp * Math.sin(cam.yaw),
    cam.target[2] + cam.dist * Math.sin(cam.pitch),
  ];
  const proj = mat4Perspective((45 * Math.PI) / 180, w / h, 0.1, 1000.0);
  const view = mat4LookAt(eye, cam.target, [0, 0, 1]);
  return mat4Mul(proj, view);
}

function disposeDrawables() {
  for (const d of drawables) {
    gl.deleteVertexArray(d.vao);
    gl.deleteBuffer(d.vbo);
    gl.deleteBuffer(d.ibo);
  }
  drawables = [];
}

function uploadScene(scene) {
  disposeDrawables();
  let totalTris = 0;
  for (const m of scene.meshes) {
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    const vbo = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(m.positions), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);

    const ibo = gl.createBuffer();
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ibo);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array(m.indices), gl.STATIC_DRAW);
    gl.bindVertexArray(null);

    totalTris += m.indices.length / 3;
    drawables.push({
      vao,
      vbo,
      ibo,
      count: m.indices.length,
      color: m.color,
      alpha: m.color[3] < 0.99,
      pickId: m.pick_id || 0,
      meta: m,
    });
  }
  drawables.sort((a, b) => Number(a.alpha) - Number(b.alpha));

  const cx = 0.5 * (scene.bbox_min[0] + scene.bbox_max[0]);
  const cy = 0.5 * (scene.bbox_min[1] + scene.bbox_max[1]);
  const cz = 0.5 * (scene.bbox_min[2] + scene.bbox_max[2]);
  const span = Math.max(
    scene.bbox_max[0] - scene.bbox_min[0],
    scene.bbox_max[1] - scene.bbox_min[1],
    scene.bbox_max[2] - scene.bbox_min[2],
    4.0,
  );
  cam.target = [cx, cy, cz];
  cam.dist = span * 1.75;
  selectedPickId = 0;
  renderInspector(null);
  return totalTris;
}

function render() {
  if (activeView !== "3d") return;
  if (canvas.clientWidth <= 0 || canvas.clientHeight <= 0) return;
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const w = Math.floor(canvas.clientWidth * dpr);
  const h = Math.floor(canvas.clientHeight * dpr);
  if (w <= 0 || h <= 0) return;
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.viewport(0, 0, w, h);
  gl.clearColor(0.051, 0.067, 0.090, 1.0);
  gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
  gl.enable(gl.DEPTH_TEST);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);

  const vp = computeViewProj(w, h);
  gl.useProgram(program);
  gl.uniformMatrix4fv(uViewProj, false, vp);

  for (const d of drawables) {
    gl.depthMask(!d.alpha);
    const col = d.pickId === selectedPickId
      ? [0.23, 0.55, 0.98, Math.max(d.color[3], 0.85)]
      : d.color;
    gl.uniform4fv(uColor, col);
    gl.bindVertexArray(d.vao);
    gl.drawElements(gl.TRIANGLES, d.count, gl.UNSIGNED_INT, 0);
  }
  gl.depthMask(true);
  gl.bindVertexArray(null);
}

function pickAt(clientX, clientY) {
  if (activeView !== "3d" || drawables.length === 0) return;
  const rect = canvas.getBoundingClientRect();
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const w = Math.max(1, Math.floor(canvas.clientWidth * dpr));
  const h = Math.max(1, Math.floor(canvas.clientHeight * dpr));
  const px = Math.floor((clientX - rect.left) * dpr);
  const py = h - 1 - Math.floor((clientY - rect.top) * dpr);
  if (px < 0 || py < 0 || px >= w || py >= h) return;

  if (!ensurePickFramebuffer(w, h)) return;
  gl.bindFramebuffer(gl.FRAMEBUFFER, pickFbo);
  gl.viewport(0, 0, w, h);
  gl.disable(gl.BLEND);
  gl.enable(gl.DEPTH_TEST);
  gl.depthMask(true);
  gl.clearColor(0, 0, 0, 1);
  gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

  const vp = computeViewProj(w, h);
  gl.useProgram(pickProgram);
  gl.uniformMatrix4fv(uPickViewProj, false, vp);
  for (const d of drawables) {
    const id = d.pickId;
    const r = (id & 0xff) / 255.0;
    const g = ((id >> 8) & 0xff) / 255.0;
    const b = ((id >> 16) & 0xff) / 255.0;
    gl.uniform4f(uPickColor, r, g, b, 1.0);
    gl.bindVertexArray(d.vao);
    gl.drawElements(gl.TRIANGLES, d.count, gl.UNSIGNED_INT, 0);
  }
  gl.bindVertexArray(null);

  const pixel = new Uint8Array(4);
  gl.readPixels(px, py, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);

  const hitId = pixel[0] + (pixel[1] << 8) + (pixel[2] << 16);
  selectedPickId = hitId;
  const found = drawables.find((d) => d.pickId === hitId);
  renderInspector(found ? found.meta : null);
  render();
}

function renderInspector(meta) {
  inspectorBody.replaceChildren();
  if (!meta) {
    selBadge.textContent = "None";
    const p = document.createElement("p");
    p.className = "prop-empty";
    p.textContent = "Click any element in the 3D WebGL2 viewport to inspect its BIM parameters, watertightness, volume, and bounding dimensions.";
    inspectorBody.appendChild(p);
    return;
  }
  selBadge.textContent = `#${meta.pick_id}`;
  const title = document.createElement("div");
  title.className = "prop-title";
  title.textContent = meta.name;
  const cat = document.createElement("div");
  cat.className = "prop-cat";
  cat.textContent = `${meta.category} · Element ID ${meta.id}`;
  const grid = document.createElement("div");
  grid.className = "prop-grid";

  const rows = [
    ["Dimensions", `${meta.dims_m[0]} × ${meta.dims_m[1]} × ${meta.dims_m[2]} m`],
    ["Volume", `${meta.volume_m3} m³`],
    ["Triangles", String(meta.triangles)],
    ["Watertight", meta.watertight ? "Yes (2-manifold)" : "Open"],
  ];
  if (meta.props && typeof meta.props === "object") {
    for (const [k, v] of Object.entries(meta.props)) {
      if (v !== null && v !== undefined) {
        rows.push([k, String(v)]);
      }
    }
  }
  for (const [k, v] of rows) {
    const ke = document.createElement("div");
    ke.className = "prop-k";
    ke.textContent = k;
    const ve = document.createElement("div");
    ve.className = "prop-v";
    ve.textContent = v;
    grid.appendChild(ke);
    grid.appendChild(ve);
  }
  inspectorBody.append(title, cat, grid);
}

function render2dSvg() {
  try {
    const svgText = activeView === "plan"
      ? eval_to_svg(scriptEl.value, undefined)
      : eval_to_section_svg(scriptEl.value, "section-aa", chkHidden.checked);
    const parsed = new DOMParser().parseFromString(svgText, "image/svg+xml");
    const parseErr = parsed.querySelector("parsererror");
    if (parseErr) {
      throw new Error(`Invalid SVG markup: ${parseErr.textContent || "parse error"}`);
    }
    const svgEl = parsed.documentElement;
    if (svgEl && svgEl.nodeName.toLowerCase() === "svg") {
      svgStage.replaceChildren(document.importNode(svgEl, true));
    }
  } catch (err) {
    statusDot.classList.add("err");
    statusText.textContent = "2D View Error";
    readoutEl.textContent = String(err);
  }
}

function setViewMode(mode) {
  activeView = mode;
  for (const tab of document.querySelectorAll("[data-view]")) {
    tab.classList.toggle("active", tab.getAttribute("data-view") === mode);
  }
  const is3d = mode === "3d";
  canvas.style.display = is3d ? "block" : "none";
  camHud.style.display = is3d ? "flex" : "none";
  svgStage.classList.toggle("active", !is3d);
  if (is3d) {
    render();
  } else {
    render2dSvg();
  }
}

let dragging = false;
let downX = 0, downY = 0;
let lastX = 0, lastY = 0;
canvas.addEventListener("pointerdown", (e) => {
  dragging = true;
  downX = lastX = e.clientX;
  downY = lastY = e.clientY;
  canvas.setPointerCapture(e.pointerId);
});
canvas.addEventListener("pointermove", (e) => {
  if (!dragging) return;
  const dx = e.clientX - lastX;
  const dy = e.clientY - lastY;
  lastX = e.clientX;
  lastY = e.clientY;
  if (e.shiftKey) {
    const scale = cam.dist * 0.0018;
    cam.target[0] -= dx * scale * Math.sin(cam.yaw);
    cam.target[1] += dx * scale * Math.cos(cam.yaw);
    cam.target[2] += dy * scale;
  } else {
    cam.yaw -= dx * 0.007;
    cam.pitch = Math.max(-1.45, Math.min(1.45, cam.pitch + dy * 0.007));
  }
  render();
});
canvas.addEventListener("pointerup", (e) => {
  if (!dragging) return;
  dragging = false;
  if (Math.hypot(e.clientX - downX, e.clientY - downY) < 5) {
    pickAt(e.clientX, e.clientY);
  }
});
canvas.addEventListener("wheel", (e) => {
  e.preventDefault();
  cam.dist = Math.max(1.5, Math.min(400, cam.dist * (1 + e.deltaY * 0.0012)));
  render();
}, { passive: false });

for (const btn of document.querySelectorAll("[data-cam]")) {
  btn.addEventListener("click", () => {
    const mode = btn.getAttribute("data-cam");
    if (mode === "iso") { cam.yaw = -0.75; cam.pitch = 0.52; }
    else if (mode === "top") { cam.yaw = -Math.PI / 2; cam.pitch = 1.44; }
    else if (mode === "front") { cam.yaw = -Math.PI / 2; cam.pitch = 0.05; }
    else if (mode === "right") { cam.yaw = 0.0; cam.pitch = 0.05; }
    render();
  });
}

for (const tab of document.querySelectorAll("[data-view]")) {
  tab.addEventListener("click", () => setViewMode(tab.getAttribute("data-view")));
}
chkHidden.addEventListener("change", () => {
  if (activeView === "section") render2dSvg();
});
document.getElementById("btn-clear-sel").addEventListener("click", () => {
  selectedPickId = 0;
  renderInspector(null);
  render();
});

function downloadBlob(data, filename, mime) {
  const blob = new Blob([data], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function evaluate() {
  const t0 = performance.now();
  try {
    const scene = JSON.parse(eval_to_mesh_json(scriptEl.value));
    const tris = uploadScene(scene);
    const ms = (performance.now() - t0).toFixed(2);
    statusDot.classList.remove("err");
    statusText.textContent = `OK (${ms} ms)`;
    metricsEl.textContent = `${scene.project} · ${scene.elements} elements · ${scene.meshes.length} meshes · ${tris.toLocaleString()} tris`;
    readoutEl.textContent = `Evaluated "${scene.project}" in ${ms} ms\nElements: ${scene.elements} | Meshes: ${scene.meshes.length} | Triangles: ${tris}\nTip: Click any 3D element to inspect properties, or switch to 2D Plan / Section A-A.`;
    if (activeView === "3d") {
      render();
    } else {
      render2dSvg();
    }
  } catch (err) {
    statusDot.classList.add("err");
    statusText.textContent = "Error";
    readoutEl.textContent = String(err);
  }
}

function runAction(fn) {
  try {
    fn();
  } catch (err) {
    statusDot.classList.add("err");
    statusText.textContent = "Error";
    readoutEl.textContent = String(err);
  }
}

document.getElementById("btn-eval").addEventListener("click", evaluate);
document.getElementById("btn-fea").addEventListener("click", () => runAction(() => {
  const rep = JSON.parse(eval_fea_json(scriptEl.value, 25.0));
  const lines = [
    `3D Direct-Stiffness FEA (${rep.node_count} nodes, ${rep.member_count} members, ${rep.free_dofs}/${rep.total_dofs} free DOFs)`,
    `Peak disp: ${rep.max_displacement_mm} mm @ ${rep.governing_node} | ΣRz: ${rep.total_vertical_reaction_kn} kN`,
    ...rep.members.map(
      (m) => `${m.member} (${m.member_type}): M=${m.max_moment_kn_m} kN·m, V=${m.max_shear_kn} kN | EC2: ${m.ec2_rebar.longitudinal_callout} + ${m.ec2_rebar.stirrup_callout} (${m.ec2_rebar.status}) | ACI: ${m.aci318_rebar.longitudinal_callout} + ${m.aci318_rebar.stirrup_callout} (${m.aci318_rebar.status})`
    ),
  ];
  readoutEl.textContent = lines.join("\n");
}));
document.getElementById("btn-design").addEventListener("click", () => runAction(() => {
  const report = JSON.parse(eval_design_json(scriptEl.value, "both"));
  readoutEl.textContent =
    `Structural Code Checks: ${report.passed}/${report.checks.length} PASS (${report.failed} FAIL)\n` +
    report.checks.map((c) => `[${c.status}] ${c.code} ${c.element} (${c.check}): ratio=${c.utilization.toFixed(2)} — ${c.detail}`).join("\n");
}));
document.getElementById("btn-ifc").addEventListener("click", () => runAction(() => {
  downloadBlob(eval_to_ifc(scriptEl.value), "revcraft_model.ifc", "text/plain");
}));
document.getElementById("btn-xlsx").addEventListener("click", () => runAction(() => {
  downloadBlob(eval_to_saf_xlsx(scriptEl.value, 10.0, "fixed"), "revcraft_saf_v2_1.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
}));
document.getElementById("btn-glb").addEventListener("click", () => runAction(() => {
  downloadBlob(eval_to_glb(scriptEl.value), "revcraft_model.glb", "model/gltf-binary");
}));
document.getElementById("btn-pdf").addEventListener("click", () => runAction(() => {
  downloadBlob(eval_to_pdf(scriptEl.value, undefined, "arch-d"), "revcraft_sheet.pdf", "application/pdf");
}));
scriptEl.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
    e.preventDefault();
    evaluate();
  }
});
window.addEventListener("resize", render);

init()
  .then(evaluate)
  .catch((err) => {
    statusDot.classList.add("err");
    statusText.textContent = "WASM Load Error";
    readoutEl.textContent =
      `Failed to load ./pkg/revcraft_wasm.js (${err}).\n` +
      `Build with:\n  cargo build --release --target wasm32-unknown-unknown -p revcraft-wasm\n` +
      `  wasm-bindgen --target web --out-dir web/viewer/pkg target/wasm32-unknown-unknown/release/revcraft_wasm.wasm`;
  });
