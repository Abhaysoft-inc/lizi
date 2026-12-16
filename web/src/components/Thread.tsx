"use client";

import { useEffect, useRef, useState, type ReactNode } from "react";
import { Send } from "./icons";

type Msg = { id: number; me: boolean; body: ReactNode };

const GREETING: ReactNode[] = [
  "hey! i'm lizi.",
  <>press <b>Ctrl+Shift+Space</b> anywhere and I&rsquo;ll read what&rsquo;s on screen. or hold <b>Ctrl+Alt+Space</b> and just tell me.</>,
];

const PROMPTS: { ask: string; reply: ReactNode }[] = [
  {
    ask: "explain this error",
    reply: <>serde&rsquo;s derive macros aren&rsquo;t enabled. Run <code>cargo add serde --features derive</code>. Approve and I&rsquo;ll paste it into your terminal.</>,
  },
  {
    ask: "reply saying I'll be there by 7",
    reply: <>Draft for Priya: &ldquo;Sounds good! I&rsquo;ll be there by 7.&rdquo; I&rsquo;ll put it in the chat box. You press send.</>,
  },
  {
    ask: "put this table in Excel",
    reply: <>Found a 4 × 3 table and read it straight from the page layout, so no numbers are guessed. Save as table.xlsx?</>,
  },
  {
    ask: "summarise this",
    reply: <>Vendor contract: 12 months, 30-day exit clause, renews automatically in March. Copy it?</>,
  },
  {
    ask: "isko Hindi mein translate karo",
    reply: <>हो गया: &ldquo;मीटिंग कल सुबह 10 बजे है।&rdquo; Copy kar doon?</>,
  },
];

export function Thread() {
  const rootRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const idRef = useRef(0);
  const [msgs, setMsgs] = useState<Msg[]>([]);
  const [typing, setTyping] = useState(false);
  const [used, setUsed] = useState<Set<number>>(() => new Set());
  const busy = typing;

  const push = (me: boolean, body: ReactNode) => setMsgs((m) => [...m, { id: idRef.current++, me, body }]);

  // Greet once, the first time the thread scrolls into view.
  useEffect(() => {
    const timers: ReturnType<typeof setTimeout>[] = [];
    const io = new IntersectionObserver(
      ([e]) => {
        if (!e.isIntersecting) return;
        io.disconnect();
        setTyping(true);
        timers.push(
          setTimeout(() => {
            push(false, GREETING[0]);
            timers.push(
              setTimeout(() => {
                push(false, GREETING[1]);
                setTyping(false);
              }, 1100)
            );
          }, 900)
        );
      },
      { root: document.querySelector(".scroller"), threshold: 0.5 }
    );
    io.observe(rootRef.current!);
    return () => {
      io.disconnect();
      timers.forEach(clearTimeout);
    };
  }, []);

  useEffect(() => {
    const b = bodyRef.current;
    if (b) b.scrollTo({ top: b.scrollHeight, behavior: "smooth" });
  }, [msgs, typing]);

  const ask = (i: number) => {
    if (busy || used.has(i)) return;
    setUsed((u) => new Set(u).add(i));
    push(true, PROMPTS[i].ask);
    setTimeout(() => setTyping(true), 350);
    setTimeout(() => {
      push(false, PROMPTS[i].reply);
      setTyping(false);
    }, 1500);
  };

  // Group consecutive messages from the same side, like iMessage.
  const groups: Msg[][] = [];
  msgs.forEach((m) => {
    const last = groups[groups.length - 1];
    if (last && last[0].me === m.me) last.push(m);
    else groups.push([m]);
  });

  return (
    <div ref={rootRef} className="thread reveal" data-lenis-prevent>
      <div className="thread__head">
        <span className="thread__avatar" aria-hidden="true">
          <span />
          <span />
        </span>
        <span className="thread__name">Lizi · on this device</span>
      </div>
      <div ref={bodyRef} className="thread__body" aria-live="polite">
        <p className="thread__time">
          <b>Today</b> · offline
        </p>
        {groups.map((g) => (
          <div key={g[0].id} className={`msg-group${g[0].me ? " msg-group--me" : ""}`}>
            {g.map((m) => (
              <p key={m.id} className="msg pop-in">
                {m.body}
              </p>
            ))}
          </div>
        ))}
        {typing ? (
          <div className="msg-group">
            <p className="msg typing pop-in" aria-label="Lizi is typing">
              <i />
              <i />
              <i />
            </p>
          </div>
        ) : null}
      </div>
      <div className="composer">
        <div className="composer__chips" role="group" aria-label="Things to ask Lizi">
          {PROMPTS.map((p, i) => (
            <button key={p.ask} type="button" className="chip-btn" disabled={busy || used.has(i)} onClick={() => ask(i)}>
              {p.ask}
            </button>
          ))}
        </div>
        <div className="composer__row">
          <span className="composer__field">Pick a message above</span>
          <span className="composer__send" aria-hidden="true">
            <Send />
          </span>
        </div>
      </div>
    </div>
  );
}
