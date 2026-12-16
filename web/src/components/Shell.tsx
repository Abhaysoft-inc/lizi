"use client";

import Lenis from "lenis";
import { useEffect, useRef, type ReactNode } from "react";
import { SkyCanvas } from "./SkyCanvas";
import { setLenis } from "./scroll";

export function Shell({ children }: { children: ReactNode }) {
  const scrollerRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const scroller = scrollerRef.current!;
    const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const lenis = reduce
      ? null
      : new Lenis({ wrapper: scroller, content: scroller, lerp: 0.1, autoRaf: true, anchors: { offset: -8 } });
    setLenis(lenis);

    const bar = scroller.querySelector(".topbar");
    const glass = () => bar?.classList.toggle("is-glass", scroller.scrollTop > 8);
    scroller.addEventListener("scroll", glass, { passive: true });
    glass();

    const io = new IntersectionObserver(
      (entries) =>
        entries.forEach((e) => {
          if (!e.isIntersecting) return;
          e.target.classList.add("is-in");
          io.unobserve(e.target);
        }),
      { root: scroller, threshold: 0.25 }
    );
    scroller.querySelectorAll(".reveal, .exp__item").forEach((el) => io.observe(el));

    return () => {
      io.disconnect();
      scroller.removeEventListener("scroll", glass);
      lenis?.destroy();
      setLenis(null);
    };
  }, []);

  return (
    <div className="card">
      <SkyCanvas />
      <div ref={scrollerRef} className="scroller">
        {children}
      </div>
    </div>
  );
}
