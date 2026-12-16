"use client";

import { useEffect, useRef } from "react";

// The island itself as a face: eyes follow the cursor, it leans toward it, blinks, and smiles now and then.
export function Mascot({ onPoke }: { onPoke?: () => void }) {
  const rootRef = useRef<HTMLDivElement>(null);
  const tiltRef = useRef<HTMLDivElement>(null);
  const eyesRef = useRef<HTMLDivElement>(null);
  const onPokeRef = useRef(onPoke);

  useEffect(() => {
    onPokeRef.current = onPoke;
  }, [onPoke]);

  useEffect(() => {
    const root = rootRef.current!;
    const tilt = tiltRef.current!;
    const eyes = eyesRef.current!;
    let raf = 0;
    const cur = { x: 0, y: 0 };
    const tgt = { x: 0, y: 0 };
    let happyTimer: ReturnType<typeof setTimeout> | undefined;

    const step = () => {
      cur.x += (tgt.x - cur.x) * 0.16;
      cur.y += (tgt.y - cur.y) * 0.16;
      eyes.style.transform = `translate3d(${(cur.x * 16).toFixed(2)}px, ${(cur.y * 9).toFixed(2)}px, 0)`;
      raf = Math.hypot(tgt.x - cur.x, tgt.y - cur.y) > 0.002 ? requestAnimationFrame(step) : 0;
    };
    const aim = (x: number, y: number) => {
      tgt.x = x;
      tgt.y = y;
      if (!raf) raf = requestAnimationFrame(step);
    };

    const onMove = (e: PointerEvent) => {
      if (e.pointerType === "touch") return;
      const r = root.getBoundingClientRect();
      const x = Math.max(-1, Math.min(1, (e.clientX - (r.left + r.width / 2)) / (innerWidth / 2)));
      const y = Math.max(-1, Math.min(1, (e.clientY - (r.top + r.height / 2)) / (innerHeight / 2)));
      aim(x, y);
      tilt.style.rotate = `${(x * 3).toFixed(2)}deg`;
      tilt.style.translate = `${(x * 9).toFixed(1)}px ${(y * 6).toFixed(1)}px`;
    };
    const onLeave = () => {
      aim(0, 0);
      tilt.style.rotate = "";
      tilt.style.translate = "";
    };

    const smile = (ms: number) => {
      root.classList.add("is-happy");
      clearTimeout(happyTimer);
      happyTimer = setTimeout(() => root.classList.remove("is-happy"), ms);
    };
    const loop = setInterval(() => smile(1600), 8000);
    const onClick = () => {
      smile(1400);
      onPokeRef.current?.();
    };

    window.addEventListener("pointermove", onMove, { passive: true });
    document.documentElement.addEventListener("pointerleave", onLeave);
    root.addEventListener("click", onClick);
    return () => {
      cancelAnimationFrame(raf);
      clearInterval(loop);
      clearTimeout(happyTimer);
      window.removeEventListener("pointermove", onMove);
      document.documentElement.removeEventListener("pointerleave", onLeave);
      root.removeEventListener("click", onClick);
    };
  }, []);

  return (
    <div ref={rootRef} className="mascot" role="img" aria-label="Lizi, a black island with two glowing eyes">
      <div className="mascot__float">
        <div ref={tiltRef} className="mascot__tilt">
          <div className="mascot__body" />
          <span className="mascot__cheek mascot__cheek--l" />
          <span className="mascot__cheek mascot__cheek--r" />
          <div ref={eyesRef} className="mascot__eyes">
            <span className="eye" />
            <span className="eye" />
          </div>
        </div>
      </div>
    </div>
  );
}
