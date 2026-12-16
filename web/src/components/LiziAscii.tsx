"use client";

import { useEffect, useRef } from "react";
import { MASK_B64, MASK_N } from "./liziMask";

// The Lizi logo (cat with headphones) as a real 3D object drawn in ASCII, the way
// donut.c does it: the logo becomes a thick tile with the line art raised on top,
// every frame it is rotated, lit and projected, and each character cell keeps the
// nearest surface (a z-buffer). Brighter surfaces get denser characters.
// It leans toward the cursor, sways when idle, and spins when poked.

const COLS = 112;
const CELL = 0.6; // JetBrains Mono: character width / line height
const ROWS = Math.round(COLS * CELL);
// Two layers so the cat stands out: the tile in faint night-blue, the line art in white.
const TILE_RAMP = ".:-=+";
const INK_RAMP = "+*#%@";
const PLATE = 0.1; // tile thickness
const EMBOSS = 0.07; // how far the line art stands out
const CAM = 3.2; // camera distance (perspective)
const FIT = 0.47; // logo size inside the frame
// Light from the top left, slightly in front.
const LIGHT = (() => {
  const v = [-0.45, -0.55, 0.7];
  const n = Math.hypot(v[0], v[1], v[2]);
  return v.map((x) => x / n);
})();
// Material: [base, gain] brightness for tile top/bottom, tile sides, line art, line-art sides.
const MAT = [
  [0.08, 0.16],
  [0.2, 0.4],
  [0.72, 0.28],
  [0.4, 0.45],
];

type Model = { n: number; p: Float32Array; nv: Float32Array; m: Uint8Array };
let model: Model | null = null;

function decodeMask(): Uint8Array {
  const raw = atob(MASK_B64);
  const out = new Uint8Array(MASK_N * MASK_N);
  for (let i = 0; i < out.length; i++) {
    const byte = raw.charCodeAt(i >> 2);
    out[i] = (byte >> (6 - 2 * (i & 3))) & 3;
  }
  return out;
}

function buildModel(): Model {
  if (model) return model;
  const N = MASK_N;
  const mask = decodeMask();
  const at = (i: number, j: number) => (i < 0 || j < 0 || i >= N || j >= N ? 0 : mask[i * N + j]);
  const pts: number[] = [];
  const nrm: number[] = [];
  const mat: number[] = [];
  const add = (x: number, y: number, z: number, nx: number, ny: number, nz: number, k: number) => {
    pts.push(x, y, z);
    nrm.push(nx, ny, nz);
    mat.push(k);
  };
  const sides: [number, number][] = [
    [0, 1],
    [0, -1],
    [1, 0],
    [-1, 0],
  ];
  for (let i = 0; i < N; i++) {
    for (let j = 0; j < N; j++) {
      const v = at(i, j);
      if (!v) continue;
      const x = (j - N / 2) / (N / 2);
      const y = (i - N / 2) / (N / 2);
      add(x, y, 0, 0, 0, 1, 0); // tile top
      add(x, y, -PLATE, 0, 0, -1, 0); // tile bottom
      for (const [dy, dx] of sides) {
        if (!at(i + dy, j + dx)) {
          add(x, y, -PLATE / 3, dx, dy, 0, 1); // tile sides
          add(x, y, (-2 * PLATE) / 3, dx, dy, 0, 1);
        }
      }
      if (v === 2) {
        add(x, y, EMBOSS, 0, 0, 1, 2); // raised line art
        for (const [dy, dx] of sides) {
          if (at(i + dy, j + dx) !== 2) add(x, y, EMBOSS / 2, dx, dy, 0, 3);
        }
      }
    }
  }
  model = { n: mat.length, p: Float32Array.from(pts), nv: Float32Array.from(nrm), m: Uint8Array.from(mat) };
  return model;
}

const zbuf = new Float32Array(COLS * ROWS);
const lum = new Float32Array(COLS * ROWS);
const kind = new Uint8Array(COLS * ROWS);

/** Returns [tile layer, line-art layer] as text of the same size. */
function render(yaw: number, pitch: number): [string, string] {
  const { n, p, nv, m } = buildModel();
  const ca = Math.cos(yaw), sa = Math.sin(yaw), cb = Math.cos(pitch), sb = Math.sin(pitch);
  zbuf.fill(-1e9);
  const scale = COLS * FIT;
  for (let k = 0; k < n; k++) {
    const i3 = k * 3;
    const x = p[i3], y = p[i3 + 1], z = p[i3 + 2];
    // yaw (around Y), then pitch (around X)
    const x1 = x * ca + z * sa;
    const z1 = -x * sa + z * ca;
    const y2 = y * cb - z1 * sb;
    const z2 = y * sb + z1 * cb;
    const f = CAM / (CAM - z2);
    const c = Math.round(COLS / 2 + x1 * f * scale);
    const r = Math.round(ROWS / 2 + y2 * f * scale * CELL);
    if (c < 0 || c >= COLS || r < 0 || r >= ROWS) continue;
    const cell = r * COLS + c;
    if (z2 <= zbuf[cell]) continue;
    zbuf[cell] = z2;
    const nx = nv[i3], ny = nv[i3 + 1], nz = nv[i3 + 2];
    const nx1 = nx * ca + nz * sa;
    const nz1 = -nx * sa + nz * ca;
    const ny2 = ny * cb - nz1 * sb;
    const nz2 = ny * sb + nz1 * cb;
    const d = Math.max(0, nx1 * LIGHT[0] + ny2 * LIGHT[1] + nz2 * LIGHT[2]);
    const [base, gain] = MAT[m[k]];
    lum[cell] = Math.min(1, base + gain * d);
    kind[cell] = m[k] >= 2 ? 1 : 0;
  }
  let tile = "";
  let ink = "";
  for (let r = 0; r < ROWS; r++) {
    for (let c = 0; c < COLS; c++) {
      const cell = r * COLS + c;
      if (zbuf[cell] <= -1e8) {
        tile += " ";
        ink += " ";
      } else if (kind[cell]) {
        // line art: brightness 0.4..1 → "+*#%@"
        const t = Math.max(0, Math.min(1, (lum[cell] - 0.4) / 0.6));
        ink += INK_RAMP[Math.round(t * (INK_RAMP.length - 1))];
        tile += " ";
      } else {
        // tile faces and sides: brightness 0..0.6 → ".:-=+"
        const t = Math.max(0, Math.min(1, lum[cell] / 0.6));
        tile += TILE_RAMP[Math.round(t * (TILE_RAMP.length - 1))];
        ink += " ";
      }
    }
    tile += "\n";
    ink += "\n";
  }
  return [tile, ink];
}

const easeOut = (t: number) => 1 - Math.pow(1 - t, 3);

export function LiziAscii({ onPoke }: { onPoke?: () => void }) {
  const rootRef = useRef<HTMLDivElement>(null);
  const tileRef = useRef<HTMLPreElement>(null);
  const inkRef = useRef<HTMLPreElement>(null);
  const onPokeRef = useRef(onPoke);

  useEffect(() => {
    onPokeRef.current = onPoke;
  }, [onPoke]);

  useEffect(() => {
    const root = rootRef.current!;
    const tilePre = tileRef.current!;
    const inkPre = inkRef.current!;
    const draw = (yaw: number, pitch: number) => {
      const [tile, ink] = render(yaw, pitch);
      tilePre.textContent = tile;
      inkPre.textContent = ink;
    };
    const still = matchMedia("(prefers-reduced-motion: reduce)").matches;

    // Font size so the grid fills the box exactly (one cell = 0.6em x 1em).
    const fit = () => {
      root.style.setProperty("--ascii-fs", `${root.clientWidth / (COLS * CELL)}px`);
    };
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(root);

    if (still) {
      draw(0.32, 0.12);
      return () => ro.disconnect();
    }

    let raf = 0;
    let visible = true;
    let last = 0;
    const aim = { x: 0, y: 0 }; // cursor, -1..1
    const cur = { yaw: 0, pitch: 0 };
    let spinFrom = -1; // poke spin start time

    const frame = (t: number) => {
      raf = 0;
      if (!visible || document.hidden) return;
      raf = requestAnimationFrame(frame);
      if (t - last < 1000 / 40) return; // ~40 fps is plenty for text
      last = t;
      const s = t / 1000;
      const ty = aim.x * 0.55 + Math.sin(s * 0.6) * 0.12;
      const tp = -aim.y * 0.35 + Math.sin(s * 0.8) * 0.05;
      cur.yaw += (ty - cur.yaw) * 0.08;
      cur.pitch += (tp - cur.pitch) * 0.08;
      let spin = 0;
      if (spinFrom >= 0) {
        const k = (t - spinFrom) / 1100;
        if (k >= 1) spinFrom = -1;
        else spin = easeOut(k) * Math.PI * 2;
      }
      draw(cur.yaw + spin, cur.pitch);
    };
    const start = () => {
      if (!raf && visible && !document.hidden) raf = requestAnimationFrame(frame);
    };

    const onMove = (e: PointerEvent) => {
      if (e.pointerType === "touch") return;
      const r = root.getBoundingClientRect();
      aim.x = Math.max(-1, Math.min(1, (e.clientX - (r.left + r.width / 2)) / (innerWidth / 2)));
      aim.y = Math.max(-1, Math.min(1, (e.clientY - (r.top + r.height / 2)) / (innerHeight / 2)));
    };
    const onLeave = () => {
      aim.x = 0;
      aim.y = 0;
    };
    const onClick = () => {
      spinFrom = performance.now();
      onPokeRef.current?.();
    };
    const io = new IntersectionObserver(([e]) => {
      visible = e.isIntersecting;
      start();
    });
    io.observe(root);
    document.addEventListener("visibilitychange", start);
    window.addEventListener("pointermove", onMove, { passive: true });
    document.documentElement.addEventListener("pointerleave", onLeave);
    root.addEventListener("click", onClick);
    draw(0, 0);
    start();
    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      io.disconnect();
      document.removeEventListener("visibilitychange", start);
      window.removeEventListener("pointermove", onMove);
      document.documentElement.removeEventListener("pointerleave", onLeave);
      root.removeEventListener("click", onClick);
    };
  }, []);

  return (
    <div ref={rootRef} className="ascii-cat" role="img" aria-label="Lizi, a cat with headphones, drawn in 3D ASCII">
      <div className="ascii-cat__float">
        <pre ref={tileRef} className="ascii-cat__pre ascii-cat__tile" aria-hidden="true" />
        <pre ref={inkRef} className="ascii-cat__pre ascii-cat__ink" aria-hidden="true" />
      </div>
    </div>
  );
}
