// RevCraft zero-dependency WebGL2 BIM Viewer powered by @revcraft/wasm.
// Build wasm bundle via:
//   cargo build --release --target wasm32-unknown-unknown -p revcraft-wasm
//   wasm-bindgen --target web --out-dir web/viewer/pkg target/wasm32-unknown-unknown/release/revcraft_wasm.wasm

import init, {
  eval_design_json,
  eval_to_glb,
  eval_to_ifc,
  eval_to_mesh_json,
  eval_to_pdf,
  eval_to_saf_xlsx,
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

const canvas = document.getElementById("viewport");
const scriptEl = document.getElementById("script");
const readoutEl = document.getElementById("readout");
const statusText = document.getElementById("status-text");
const statusDot = document.getElementById("status-dot");
const metricsEl = document.getElementById("metrics");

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

const program = gl.createProgram();
const vs = compileShader(gl.VERTEX_SHADER, VS_SRC);
const fs = compileShader(gl.FRAGMENT_SHADER, FS_SRC);
gl.attachShader(program, vs);
gl.attachShader(program, fs);
gl.linkProgram(program);
gl.deleteShader(vs);
gl.deleteShader(fs);
if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
  throw new Error(gl.getProgramInfoLog(program) || "program link error");
}

canvas.addEventListener("webglcontextlost", (e) => {
  e.preventDefault();
  statusDot.classList.add("err");
  statusText.textContent = "WebGL context lost";
});

const uViewProj = gl.getUniformLocation(program, "uViewProj");
const uColor = gl.getUniformLocation(program, "uColor");

let drawables = [];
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
    });
  }
  // Sort opaque first, translucent glazing last.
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
  return totalTris;
}

function render() {
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const w = Math.max(1, Math.floor(canvas.clientWidth * dpr));
  const h = Math.max(1, Math.floor(canvas.clientHeight * dpr));
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  gl.viewport(0, 0, w, h);
  gl.clearColor(0.051, 0.067, 0.090, 1.0);
  gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
  gl.enable(gl.DEPTH_TEST);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);

  const cp = Math.cos(cam.pitch);
  const eye = [
    cam.target[0] + cam.dist * cp * Math.cos(cam.yaw),
    cam.target[1] + cam.dist * cp * Math.sin(cam.yaw),
    cam.target[2] + cam.dist * Math.sin(cam.pitch),
  ];
  const proj = mat4Perspective((45 * Math.PI) / 180, w / h, 0.1, 1000.0);
  const view = mat4LookAt(eye, cam.target, [0, 0, 1]);
  const vp = mat4Mul(proj, view);

  gl.useProgram(program);
  gl.uniformMatrix4fv(uViewProj, false, vp);

  for (const d of drawables) {
    gl.depthMask(!d.alpha);
    gl.uniform4fv(uColor, d.color);
    gl.bindVertexArray(d.vao);
    gl.drawElements(gl.TRIANGLES, d.count, gl.UNSIGNED_INT, 0);
  }
  gl.depthMask(true);
  gl.bindVertexArray(null);
}

let dragging = false;
let lastX = 0, lastY = 0;
canvas.addEventListener("pointerdown", (e) => {
  dragging = true;
  lastX = e.clientX;
  lastY = e.clientY;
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
canvas.addEventListener("pointerup", () => { dragging = false; });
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
    readoutEl.textContent = `Evaluated "${scene.project}" in ${ms} ms\nElements: ${scene.elements} | Meshes: ${scene.meshes.length} | Triangles: ${tris}`;
    render();
  } catch (err) {
    statusDot.classList.add("err");
    statusText.textContent = "Error";
    readoutEl.textContent = String(err);
  }
}

document.getElementById("btn-eval").addEventListener("click", evaluate);
scriptEl.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
    e.preventDefault();
    evaluate();
  }
});
document.getElementById("btn-design").addEventListener("click", () => {
  try {
    readoutEl.textContent = eval_design_json(scriptEl.value, "both");
  } catch (err) {
    readoutEl.textContent = String(err);
  }
});
function safeExport(fn, filename, mime) {
  try {
    downloadBlob(fn(), filename, mime);
  } catch (err) {
    statusDot.classList.add("err");
    statusText.textContent = "Export Error";
    readoutEl.textContent = String(err);
  }
}

document.getElementById("btn-ifc").addEventListener("click", () => {
  safeExport(() => eval_to_ifc(scriptEl.value), "revcraft_model.ifc", "text/plain");
});
document.getElementById("btn-xlsx").addEventListener("click", () => {
  safeExport(
    () => eval_to_saf_xlsx(scriptEl.value, 10.0, "fixed"),
    "revcraft_saf.xlsx",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  );
});
document.getElementById("btn-glb").addEventListener("click", () => {
  safeExport(() => eval_to_glb(scriptEl.value), "revcraft_model.glb", "model/gltf-binary");
});
document.getElementById("btn-pdf").addEventListener("click", () => {
  safeExport(() => eval_to_pdf(scriptEl.value, null, "arch-d"), "revcraft_sheet.pdf", "application/pdf");
});

window.addEventListener("resize", render);

init().then(() => {
  evaluate();
}).catch((err) => {
  statusDot.classList.add("err");
  statusText.textContent = "WASM Load Error";
  readoutEl.textContent = `Failed to load ./pkg/revcraft_wasm.js: ${err}`;
});
