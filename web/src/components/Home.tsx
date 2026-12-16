"use client";

import { Fragment, useCallback, useEffect, useRef, useState } from "react";
import { APPS, LAYOUTS } from "./apps";
import { ArrowDown } from "./icons";
import { LiziAscii } from "./LiziAscii";
import { scrollToId } from "./scroll";

const INTRO = ["Press Ctrl+Shift+Space.", "I read your screen and", "suggest the next step."];
const POKES = ["hi, i'm lizi!", "i never go online", "drag the apps around", "that tickles", "try Ctrl+Alt+Space to talk"];
const FLY_ROT = [12, -12, 12, -12, 12, -12];
const ICON = 70;

const clamp = (v: number, a: number, b: number) => Math.max(a, Math.min(b, v));
const isMobile = () => matchMedia("(max-width: 760px)").matches;

type QuickLook = { i: number; left: number; top: number } | null;

export function Home() {
  const stageRef = useRef<HTMLDivElement>(null);
  const originRef = useRef<HTMLDivElement>(null);
  const heroRef = useRef<HTMLDivElement>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const bubbleRef = useRef<HTMLParagraphElement>(null);
  const textRef = useRef<HTMLSpanElement>(null);
  const introRef = useRef<HTMLParagraphElement>(null);
  const readyRef = useRef(false);
  const pokeRef = useRef(0);
  const [ql, setQl] = useState<QuickLook>(null);
  const [qlOn, setQlOn] = useState(false);

  // Animate the bubble's width to fit new text.
  const say = useCallback((s: string) => {
    const bubble = bubbleRef.current!;
    const txt = textRef.current!;
    txt.classList.add("is-swap");
    setTimeout(() => {
      const from = bubble.offsetWidth;
      txt.textContent = s;
      bubble.style.width = "auto";
      const to = bubble.offsetWidth;
      bubble.style.width = `${from}px`;
      void bubble.offsetWidth;
      bubble.style.width = `${to}px`;
      txt.classList.remove("is-swap");
    }, 180);
  }, []);

  const poke = useCallback(() => {
    if (!readyRef.current) return;
    pokeRef.current = (pokeRef.current + 1) % POKES.length;
    say(POKES[pokeRef.current]);
  }, [say]);

  useEffect(() => {
    const stage = stageRef.current!;
    const origin = originRef.current!;
    const hero = heroRef.current!;
    const wrap = wrapRef.current!;
    const txt = textRef.current!;
    const files = [...origin.querySelectorAll<HTMLAnchorElement>(".file")];
    const chars = [...introRef.current!.querySelectorAll<HTMLSpanElement>(".ch")];
    const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const timers: ReturnType<typeof setTimeout>[] = [];
    const later = (fn: () => void, ms: number) => timers.push(setTimeout(fn, ms));
    let raf = 0;

    const scale = () => parseFloat(origin.style.getPropertyValue("--s")) || 1;
    const fit = () => {
      const [bw, bh] = isMobile() ? [350, 740] : [960, 660];
      origin.style.setProperty("--s", Math.min(1, stage.clientWidth / bw, stage.clientHeight / bh).toFixed(3));
    };
    fit();

    // Scatter: one random layout per visit, spread out a little on big screens.
    const s = scale();
    const ex = clamp((stage.clientWidth / s - 80) / 900, 1, 1.5);
    const ey = clamp((stage.clientHeight / s - 40) / 620, 1, 1.2);
    const desk = LAYOUTS.desktop[Math.floor(Math.random() * LAYOUTS.desktop.length)];
    const mob = LAYOUTS.mobile[Math.floor(Math.random() * LAYOUTS.mobile.length)];
    files.forEach((f, i) => {
      const x = (desk[i][0] + 35) * ex - 35;
      const y = (desk[i][1] + 46) * ey - 46;
      f.style.setProperty("--x", `${x.toFixed(1)}px`);
      f.style.setProperty("--y", `${y.toFixed(1)}px`);
      f.style.setProperty("--mx", `${mob[i][0]}px`);
      f.style.setProperty("--my", `${mob[i][1]}px`);
      const [fxBase, fyBase] = isMobile() ? mob[i] : [x, y];
      f.style.setProperty("--fx", `${(-fxBase - 35).toFixed(1)}px`);
      f.style.setProperty("--fy", `${(-fyBase - 35).toFixed(1)}px`);
      f.style.setProperty("--fr", `${FLY_ROT[i]}deg`);
    });

    const burst = () =>
      files.forEach((f, i) => {
        f.style.setProperty("--d", `${i * 70}ms`);
        f.classList.add("is-in");
        requestAnimationFrame(() => requestAnimationFrame(() => f.classList.remove("is-hidden")));
      });

    const typeIn = () => {
      hero.classList.add("is-typed");
      const caret = document.createElement("span");
      caret.className = "caret";
      caret.setAttribute("aria-hidden", "true");
      let i = 0;
      const tick = () => {
        chars[i].classList.add("on");
        chars[i].after(caret);
        i++;
        if (i < chars.length) later(tick, chars[i - 1].textContent === "." ? 260 : 36);
        else later(() => caret.remove(), 1800);
      };
      later(tick, 450);
    };

    if (reduce) {
      txt.textContent = POKES[0];
      wrap.style.setProperty("--lp", "1");
      wrap.classList.add("is-light");
      hero.classList.add("is-typed");
      chars.forEach((c) => c.classList.add("on"));
      files.forEach((f) => f.classList.remove("is-hidden"));
      readyRef.current = true;
    } else {
      const start = performance.now() + 300;
      const dur = 2200;
      const step = (t: number) => {
        const p = clamp((t - start) / dur, 0, 1);
        const e = 1 - Math.pow(1 - p, 2.2);
        txt.textContent = `loading ${Math.round(e * 100)}%`;
        wrap.style.setProperty("--lp", Math.pow(e, 2.5).toFixed(3));
        wrap.classList.toggle("is-light", e > 0.76);
        if (p < 1) {
          raf = requestAnimationFrame(step);
          return;
        }
        later(() => {
          say(POKES[0]);
          later(() => {
            typeIn();
            later(burst, 260);
            readyRef.current = true;
          }, 200);
        }, 250);
      };
      raf = requestAnimationFrame(step);
    }

    // Finder behaviour: hover previews, click selects, drag moves, double-click / Enter opens.
    const pos = (f: HTMLElement) => {
      const m = isMobile();
      return {
        x: parseFloat(f.style.getPropertyValue(m ? "--mx" : "--x")),
        y: parseFloat(f.style.getPropertyValue(m ? "--my" : "--y")),
      };
    };
    const preview = (f: HTMLElement) => {
      const i = files.indexOf(f as HTMLAnchorElement);
      const { x, y } = pos(f);
      setQl({ i, left: x < 0 ? x + ICON + 16 : x - 256 - 16, top: y - 40 });
      setQlOn(true);
    };
    const selected = () => files.find((f) => f.classList.contains("is-selected"));
    const clearSel = () => {
      files.forEach((f) => f.classList.remove("is-selected"));
      setQlOn(false);
    };
    const open = () => {
      clearSel();
      scrollToId("skills");
    };

    const cleanups: (() => void)[] = [];
    const on = <K extends keyof HTMLElementEventMap>(el: HTMLElement | Document | Window, ev: K, fn: (e: HTMLElementEventMap[K]) => void) => {
      el.addEventListener(ev, fn as EventListener);
      cleanups.push(() => el.removeEventListener(ev, fn as EventListener));
    };

    files.forEach((f) => {
      let st: { id: number; sx: number; sy: number; x: number; y: number; moved: boolean } | null = null;
      on(f, "dragstart", (e) => e.preventDefault());
      on(f, "pointerenter", (e) => {
        if (e.pointerType === "mouse" && !st) preview(f);
      });
      on(f, "pointerleave", (e) => {
        if (e.pointerType !== "mouse" || st) return;
        const sel = selected();
        if (sel) preview(sel);
        else setQlOn(false);
      });
      on(f, "pointerdown", (e) => {
        if (e.button !== 0) return;
        const p = pos(f);
        st = { id: e.pointerId, sx: e.clientX, sy: e.clientY, x: p.x, y: p.y, moved: false };
      });
      on(f, "pointermove", (e) => {
        if (!st || e.pointerId !== st.id) return;
        const sc = scale();
        const dx = (e.clientX - st.sx) / sc;
        const dy = (e.clientY - st.sy) / sc;
        if (!st.moved) {
          if (Math.hypot(dx, dy) < 4) return;
          st.moved = true;
          f.setPointerCapture(e.pointerId);
          f.classList.add("is-dragging");
          files.forEach((g) => g.classList.remove("is-selected"));
          f.classList.add("is-selected");
          setQlOn(false);
        }
        const hw = stage.clientWidth / sc / 2;
        const hh = stage.clientHeight / sc / 2;
        const nx = clamp(st.x + dx, -hw + 8, hw - f.offsetWidth - 8);
        const ny = clamp(st.y + dy, -hh + 8, hh - f.offsetHeight - 8);
        const m = isMobile();
        f.style.setProperty(m ? "--mx" : "--x", `${nx.toFixed(1)}px`);
        f.style.setProperty(m ? "--my" : "--y", `${ny.toFixed(1)}px`);
      });
      const end = () => {
        if (!st) return;
        if (st.moved) {
          f.classList.remove("is-dragging");
          f.dataset.dragged = "1";
          preview(f);
        }
        st = null;
      };
      on(f, "pointerup", end);
      on(f, "pointercancel", end);
      on(f, "click", (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (f.dataset.dragged) {
          delete f.dataset.dragged;
          return;
        }
        if (e.detail === 0) return open();
        const was = f.classList.contains("is-selected");
        files.forEach((g) => g.classList.remove("is-selected"));
        f.classList.add("is-selected");
        preview(f);
        if (was && (e as PointerEvent).pointerType !== "mouse") open();
      });
      on(f, "dblclick", open);
    });
    on(stage, "click", (e) => {
      if (!(e.target as Element).closest(".file")) clearSel();
    });
    on(document, "keydown", (e) => {
      if (e.key === "Escape") clearSel();
    });
    on(window, "resize", fit);

    return () => {
      cancelAnimationFrame(raf);
      timers.forEach(clearTimeout);
      cleanups.forEach((c) => c());
    };
  }, [say]);

  const app = ql ? APPS[ql.i] : null;

  return (
    <section id="top" className="home">
      <h1 className="sr-only">Lizi, a private AI helper for Windows that reads your screen and suggests the next step</h1>
      <div ref={stageRef} className="stage">
        <div ref={originRef} className="stage__origin">
          <nav className="apps" aria-label="Apps Lizi helps with">
            {APPS.map((a) => {
              const Icon = a.icon;
              return (
                <a key={a.id} className="file is-hidden" href="#skills" draggable={false}>
                  <span className="file__icon">
                    <span className="file__art" style={{ background: a.art, color: a.id === "gmail" ? "#d93025" : "#fff" }}>
                      <Icon strokeWidth={1.8} />
                    </span>
                  </span>
                  <span className="file__label">{a.label}</span>
                  <span className="sr-only"> — what Lizi does here</span>
                </a>
              );
            })}
          </nav>

          <div
            className={`ql${qlOn ? " is-on" : ""}`}
            style={ql ? { left: ql.left, top: ql.top } : undefined}
            aria-hidden="true"
          >
            {app ? (
              <>
                <div className="ql__screen" style={{ background: app.screen }}>
                  <div className="ql__island">
                    <b>
                      {app.island.app}
                      <em>{app.island.time}</em>
                    </b>
                    {app.island.mono ? <code>{app.island.body}</code> : <span>{app.island.body}</span>}
                    <br />
                    <i>{app.island.action}</i>
                  </div>
                </div>
                <p className="ql__head">
                  <span>{app.title}</span>
                  <span>{app.kind}</span>
                </p>
                <p className="ql__line">{app.line}</p>
                <p className="ql__hint">Double-click to see more</p>
              </>
            ) : null}
          </div>

          <div ref={heroRef} className="hero">
            <div ref={wrapRef} className="bubble-wrap" aria-live="polite">
              <p ref={bubbleRef} className="bubble">
                <span ref={textRef} className="bubble__text">
                  loading 0%
                </span>
              </p>
              <svg className="bubble-tail" viewBox="42 44 19 14" aria-hidden="true">
                <path d="M43.25 45.57c6.58-1.39 10.52-1.06 16.5.09.62.12.66 1.02.07 1.25-3.26 1.29-5.14 3.41-5.39 9.54-.02.53-.67.8-1.05.43L42.96 46.57c-.34-.33-.17-.9.29-1Z" />
              </svg>
            </div>
            <LiziAscii onPoke={poke} />
            <div className="hero__intro-wrap">
              <p ref={introRef} className="hero__intro">
                {INTRO.map((line, li) => (
                  <Fragment key={li}>
                    {[...line].map((c, i) => (
                      <span key={i} className="ch">
                        {c}
                      </span>
                    ))}
                    {li < INTRO.length - 1 ? <br /> : null}
                  </Fragment>
                ))}
              </p>
            </div>
          </div>
        </div>
      </div>
      <a className="pill pill--ghost scroll-cue" href="#island">
        Scroll
        <ArrowDown />
      </a>
    </section>
  );
}
