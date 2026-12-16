"use client";

import { useEffect, useRef } from "react";

const CELL = 6;
const DOT = 3;
const LIFE = 480;
const SPREAD = 175;
const FOLLOW = 0.07;
const FLUID_SCALE = 0.5;

type Cell = { x: number; y: number; l: number };
type Blob = { x: number; y: number; vx: number; vy: number; r: number; l: number };
type Pulse = { x: number; y: number; t0: number; seed: number };

const gauss = () => (Math.random() + Math.random() + Math.random() - 1.5) / 1.5;

// Pixel dust that trails the cursor, over a soft fluid sheen. The loop only runs while something is alive.
export function SkyCanvas() {
  const fluidRef = useRef<HTMLCanvasElement>(null);
  const dustRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const fl = fluidRef.current!;
    const cv = dustRef.current!;
    const card = cv.parentElement!;
    const fx = fl.getContext("2d")!;
    const cx = cv.getContext("2d")!;
    const cells = new Map<number, Cell>();
    const blobs: Blob[] = [];
    const pulses: Pulse[] = [];
    let raf = 0;
    let dpr = 1;
    let prev = 0;
    let lastMove = 0;
    let target: { x: number; y: number } | null = null;
    let em: { x: number; y: number } | null = null;

    const fit = () => {
      dpr = Math.min(2, devicePixelRatio || 1);
      cv.width = card.clientWidth * dpr;
      cv.height = card.clientHeight * dpr;
      fl.width = card.clientWidth * FLUID_SCALE;
      fl.height = card.clientHeight * FLUID_SCALE;
    };
    fit();

    const frame = (t: number) => {
      const dt = Math.min(64, t - (prev || t));
      prev = t;
      if (target && em) {
        const nx = em.x + (target.x - em.x) * FOLLOW;
        const ny = em.y + (target.y - em.y) * FOLLOW;
        const d = Math.hypot(nx - em.x, ny - em.y);
        if (d > 2 && t - lastMove < 90) {
          blobs.push({ x: nx, y: ny, vx: (nx - em.x) * 0.9, vy: (ny - em.y) * 0.9, r: 90 + Math.min(80, d * 3.4), l: 1 });
        }
        em = { x: nx, y: ny };
        const n = Math.min(120, Math.round(d * 5));
        for (let i = 0; i < n; i++) {
          const sp = SPREAD * (Math.random() < 0.55 ? 0.38 : 1);
          const gx = Math.round((em.x + gauss() * sp) / CELL);
          const gy = Math.round((em.y + gauss() * sp) / CELL);
          const key = gx * 4096 + gy;
          const c = cells.get(key);
          if (c) c.l = Math.min(1, c.l + 0.3);
          else cells.set(key, { x: gx, y: gy, l: 0.45 + Math.random() * 0.55 });
        }
      }

      cx.clearRect(0, 0, cv.width, cv.height);
      cx.fillStyle = "rgb(170,198,245)";
      for (const [k, c] of cells) {
        c.l -= dt / LIFE;
        if (c.l <= 0) {
          cells.delete(k);
          continue;
        }
        cx.globalAlpha = c.l * 0.26 * (0.72 + 0.28 * Math.sin(t * 0.011 + c.x * 0.9 + c.y * 1.3));
        cx.fillRect(c.x * CELL * dpr, c.y * CELL * dpr, DOT * dpr, DOT * dpr);
      }

      fx.clearRect(0, 0, fl.width, fl.height);
      for (let i = blobs.length - 1; i >= 0; i--) {
        const o = blobs[i];
        const k = dt / 16.7;
        o.x += o.vx * k;
        o.y += o.vy * k;
        o.vx *= Math.pow(0.93, k);
        o.vy *= Math.pow(0.93, k);
        o.r += 2 * k;
        o.l -= dt / 1000;
        if (o.l <= 0) {
          blobs.splice(i, 1);
          continue;
        }
        const sp = Math.hypot(o.vx, o.vy);
        const str = 1 + Math.min(1.6, sp * 0.12);
        fx.save();
        fx.translate(o.x * FLUID_SCALE, o.y * FLUID_SCALE);
        fx.rotate(Math.atan2(o.vy, o.vx));
        fx.scale(str, 1 / Math.sqrt(str));
        const pr = o.r * (1 + 0.07 * Math.sin(t * 0.009 + o.x * 0.02)) * FLUID_SCALE;
        const g = fx.createRadialGradient(0, 0, 0, 0, 0, pr);
        g.addColorStop(0, `rgba(110,140,205,${(o.l * o.l * 0.22).toFixed(3)})`);
        g.addColorStop(0.6, `rgba(80,105,170,${(o.l * o.l * 0.1).toFixed(3)})`);
        g.addColorStop(1, "rgba(80,105,170,0)");
        fx.fillStyle = g;
        fx.beginPath();
        fx.arc(0, 0, pr, 0, Math.PI * 2);
        fx.fill();
        fx.restore();
      }

      cx.fillStyle = "rgb(170,198,245)";
      for (let i = pulses.length - 1; i >= 0; i--) {
        const p = pulses[i];
        const q = (t - p.t0) / 700;
        if (q >= 1) {
          pulses.splice(i, 1);
          continue;
        }
        const r = 6 + (1 - Math.pow(1 - q, 3)) * 90;
        const steps = Math.max(10, Math.round((2 * Math.PI * r) / CELL));
        const seen = new Set<number>();
        cx.globalAlpha = (1 - q) * 0.32;
        for (let k = 0; k < steps; k++) {
          const a = (k / steps) * Math.PI * 2;
          const v = Math.sin(k * 12.9898 + p.seed) * 43758.5453;
          if (v - Math.floor(v) < 0.25) continue;
          const gx = Math.round((p.x + Math.cos(a) * r) / CELL);
          const gy = Math.round((p.y + Math.sin(a) * r) / CELL);
          const key = gx * 4096 + gy;
          if (seen.has(key)) continue;
          seen.add(key);
          cx.fillRect(gx * CELL * dpr, gy * CELL * dpr, DOT * dpr, DOT * dpr);
        }
      }

      const moving = target && em && Math.hypot(target.x - em.x, target.y - em.y) > 0.5;
      if (cells.size || blobs.length || pulses.length || moving) raf = requestAnimationFrame(frame);
      else {
        raf = 0;
        prev = 0;
      }
    };
    const wake = () => {
      if (!raf) raf = requestAnimationFrame(frame);
    };

    const onMove = (e: PointerEvent) => {
      if (e.pointerType === "touch") return;
      const r = card.getBoundingClientRect();
      target = { x: e.clientX - r.left, y: e.clientY - r.top };
      if (!em) em = { ...target };
      lastMove = performance.now();
      wake();
    };
    const onLeave = () => {
      target = em = null;
    };
    const onDown = (e: PointerEvent) => {
      if (e.pointerType === "touch" || e.button) return;
      const r = card.getBoundingClientRect();
      const x = e.clientX - r.left;
      const y = e.clientY - r.top;
      pulses.push({ x, y, t0: performance.now(), seed: Math.random() * 99 });
      blobs.push({ x, y, vx: 0, vy: 0, r: 60, l: 0.8 });
      for (let i = 0; i < 40; i++) {
        const sp = 40 * (Math.random() < 0.6 ? 0.5 : 1);
        const gx = Math.round((x + gauss() * sp) / CELL);
        const gy = Math.round((y + gauss() * sp) / CELL);
        cells.set(gx * 4096 + gy, { x: gx, y: gy, l: 0.5 + Math.random() * 0.5 });
      }
      wake();
    };

    window.addEventListener("resize", fit);
    window.addEventListener("pointermove", onMove, { passive: true });
    window.addEventListener("pointerdown", onDown);
    document.documentElement.addEventListener("pointerleave", onLeave);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener("resize", fit);
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerdown", onDown);
      document.documentElement.removeEventListener("pointerleave", onLeave);
    };
  }, []);

  return (
    <>
      <canvas ref={fluidRef} className="bg-fluid" aria-hidden="true" />
      <canvas ref={dustRef} className="bg-pixels" aria-hidden="true" />
    </>
  );
}
