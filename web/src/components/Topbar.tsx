"use client";

import { useEffect, useRef, useState } from "react";
import { Roll } from "./Roll";
import { ArrowOut } from "./icons";

const LINKS = [
  { id: "top", label: "Home" },
  { id: "island", label: "Island" },
  { id: "skills", label: "Skills" },
  { id: "talk", label: "Talk" },
];

function Clock() {
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const fmt = new Intl.DateTimeFormat("en-GB", { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
    const tick = () => {
      const p = Object.fromEntries(fmt.formatToParts(new Date()).map((x) => [x.type, x.value]));
      if (ref.current) ref.current.textContent = `${p.weekday} ${p.day} ${p.month}, ${p.hour}:${p.minute}`;
    };
    tick();
    const id = setInterval(tick, 15000);
    return () => clearInterval(id);
  }, []);
  return <span ref={ref} className="pill pill--clock" aria-label="Your local time">&nbsp;</span>;
}

export function Topbar() {
  const [open, setOpen] = useState(false);
  const [current, setCurrent] = useState("top");

  useEffect(() => {
    const scroller = document.querySelector(".scroller");
    const io = new IntersectionObserver(
      (entries) => entries.forEach((e) => e.isIntersecting && setCurrent(e.target.id)),
      { root: scroller, rootMargin: "-45% 0px -50% 0px" }
    );
    LINKS.forEach((l) => {
      const el = document.getElementById(l.id);
      if (el) io.observe(el);
    });
    const close = (e: Event) => {
      if (!(e.target as Element).closest?.(".nav")) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("click", close);
    document.addEventListener("keydown", esc);
    return () => {
      io.disconnect();
      document.removeEventListener("click", close);
      document.removeEventListener("keydown", esc);
    };
  }, []);

  return (
    <header className="topbar">
      <nav className={`nav${open ? " is-open" : ""}`} aria-label="Main">
        <a href="#top" aria-label="Lizi, home" onClick={() => setOpen(false)}>
          <span className="logo">
            <i />
            lizi
            <i />
          </span>
        </a>
        <button
          className="nav__burger"
          type="button"
          aria-label="Menu"
          aria-expanded={open}
          aria-controls="nav-items"
          onClick={() => setOpen((v) => !v)}
        >
          <span />
          <span />
        </button>
        <div className="nav__items" id="nav-items">
          {LINKS.map((l, i) => (
            <a
              key={l.id}
              className={`nav__item${current === l.id ? " is-current" : ""}`}
              href={`#${l.id}`}
              aria-current={current === l.id ? "true" : undefined}
              onClick={() => setOpen(false)}
            >
              <small>{i + 1}</small>
              <Roll text={l.label} />
            </a>
          ))}
        </div>
      </nav>
      <div className="actions">
        <Clock />
        <span className="pill">
          <span className="dot" aria-hidden="true" />
          Runs 100% offline
        </span>
        <a className="pill pill--solid" href="#get">
          <Roll text="Download" />
          <ArrowOut />
        </a>
      </div>
    </header>
  );
}
