"use client";

import { AnimatePresence, motion } from "framer-motion";
import { Check, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";

interface Scene {
  id: string;
  window: string;
  app: string;
  time: string;
  island: ReactNode;
  action: string;
  pane: ReactNode;
}

const SCENES: Scene[] = [
  {
    id: "terminal",
    window: "Windows Terminal — lizi",
    app: "Windows Terminal",
    time: "1.1s",
    action: "Paste & run",
    island: (
      <>
        <p className="di-sub">Build failed: missing derive feature</p>
        <code className="di-code">cargo add serde --features derive</code>
      </>
    ),
    pane: (
      <>
        <div>PS C:\dev\lizi&gt; cargo build --release</div>
        <div>&nbsp;&nbsp;Compiling lizi v0.1.0</div>
        <div className="err">error: cannot find derive macro `Deserialize` in this scope</div>
        <div className="err">&nbsp;--&gt; src/settings.rs:4:17</div>
        <div>&nbsp;&nbsp;&nbsp;|</div>
        <div>4 | #[derive(Debug, Deserialize)]</div>
        <div className="err">error: could not compile `lizi` (bin) due to 1 previous error</div>
        <div>PS C:\dev\lizi&gt; _</div>
      </>
    ),
  },
  {
    id: "chat",
    window: "WhatsApp",
    app: "WhatsApp · Priya",
    time: "1.3s",
    action: "Paste reply",
    island: (
      <>
        <p className="di-sub">Reply to the latest message</p>
        <div className="di-text">Sounds good! I&rsquo;ll be there by 7. Want me to bring anything?</div>
      </>
    ),
    pane: (
      <>
        <div>Priya · 18:42</div>
        <div style={{ color: "#f3f4f6" }}>dinner at mine tonight? everyone&rsquo;s coming around 7</div>
        <div>&nbsp;</div>
        <div>You · 18:10</div>
        <div style={{ color: "#f3f4f6" }}>finally done with the demo build</div>
      </>
    ),
  },
  {
    id: "pdf",
    window: "Q4-report.pdf — Acrobat",
    app: "Acrobat · table found",
    time: "0.4s",
    action: "Save to Excel",
    island: (
      <>
        <p className="di-sub">Read from the layout, no model used</p>
        <div className="mini-table">
          {["Item", "Q3", "Q4", "Revenue", "2.4M", "2.8M", "Costs", "1.1M", "1.2M"].map((c, i) => (
            <span key={i}>{c}</span>
          ))}
        </div>
      </>
    ),
    pane: (
      <>
        <div style={{ color: "#f3f4f6" }}>Quarterly summary</div>
        <div>&nbsp;</div>
        <div>Item&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;Q3&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;Q4</div>
        <div>Revenue&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;2.4M&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;2.8M</div>
        <div>Costs&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;1.1M&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;1.2M</div>
        <div>Margin&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;54%&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;57%</div>
      </>
    ),
  },
];

const SPRING = { type: "spring", stiffness: 260, damping: 30, mass: 1 } as const;
const FADE = { duration: 0.3, ease: [0.32, 0.72, 0, 1] } as const;

export function IslandDemo() {
  const rootRef = useRef<HTMLDivElement>(null);
  const [index, setIndex] = useState(0);
  const [open, setOpen] = useState(false);
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    const io = new IntersectionObserver(([e]) => setVisible(e.isIntersecting), { root: document.querySelector(".scroller"), threshold: 0.3 });
    io.observe(rootRef.current!);
    return () => io.disconnect();
  }, []);

  useEffect(() => {
    if (!visible) return;
    const t = setTimeout(
      () => {
        if (open) setIndex((i) => (i + 1) % SCENES.length);
        setOpen((o) => !o);
      },
      open ? 4200 : 1400
    );
    return () => clearTimeout(t);
  }, [open, visible]);

  const scene = SCENES[index];

  return (
    <div ref={rootRef} className="window reveal">
      <div className="window__frame">
        <div className="window__bar">
          <span>{scene.window}</span>
          <span className="window__ctrls" aria-hidden="true">
            <span>
              <svg viewBox="0 0 10 10"><path d="M0 5h10" stroke="currentColor" /></svg>
            </span>
            <span>
              <svg viewBox="0 0 10 10"><rect x="0.5" y="0.5" width="9" height="9" fill="none" stroke="currentColor" /></svg>
            </span>
            <span>
              <svg viewBox="0 0 10 10"><path d="M0 0l10 10M10 0 0 10" stroke="currentColor" /></svg>
            </span>
          </span>
        </div>
        <div className="desk">
          <div className="desk__island">
            <motion.div
              layout
              transition={SPRING}
              className="di"
              style={{ borderRadius: open ? 30 : 24, width: open ? "min(88%, 440px)" : 180 }}
            >
              <AnimatePresence mode="popLayout" initial={false}>
                {open ? (
                  <motion.div
                    key={scene.id}
                    layout
                    initial={{ opacity: 0, scale: 0.96, filter: "blur(6px)" }}
                    animate={{ opacity: 1, scale: 1, filter: "blur(0px)" }}
                    exit={{ opacity: 0, scale: 0.96, filter: "blur(6px)" }}
                    transition={{ ...FADE, delay: 0.06 }}
                    className="di-open"
                  >
                    <div className="di-head">
                      <span>{scene.app}</span>
                      <em>{scene.time}</em>
                    </div>
                    {scene.island}
                    <div className="di-acts">
                      <span className="di-btn di-btn--white">
                        <Check size={12} strokeWidth={3} />
                        {scene.action}
                      </span>
                      <span className="di-btn di-btn--ghost">
                        <X size={12} strokeWidth={3} />
                        Dismiss
                      </span>
                    </div>
                  </motion.div>
                ) : (
                  <motion.div
                    key="idle"
                    layout
                    initial={{ opacity: 0, scale: 0.9, filter: "blur(4px)" }}
                    animate={{ opacity: 1, scale: 1, filter: "blur(0px)" }}
                    exit={{ opacity: 0, scale: 0.9, filter: "blur(4px)" }}
                    transition={FADE}
                    className="di-idle"
                  >
                    <span className="di-dot" />
                    Reading your screen…
                  </motion.div>
                )}
              </AnimatePresence>
            </motion.div>
          </div>
          <div className="desk__app">
            <AnimatePresence mode="wait" initial={false}>
              <motion.div key={scene.id} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.25 }}>
                {scene.pane}
              </motion.div>
            </AnimatePresence>
          </div>
          <div className="desk__task" aria-hidden="true">
            <span />
            <span />
            <span />
            <span />
          </div>
        </div>
      </div>
    </div>
  );
}
