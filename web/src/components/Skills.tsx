import { FileSpreadsheet, MessageCircle, Mic, ShieldCheck, Sparkles, SquareTerminal, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { ArrowUpRight } from "./icons";

interface Skill {
  title: string;
  sub: string;
  bg: string;
  glyph: LucideIcon;
  app: string;
  time: string;
  body: ReactNode;
  actions: [string, string];
}

const Bars = () => (
  <span className="mini-wave" aria-hidden="true">
    {[10, 18, 26, 32, 22, 28, 14, 20, 12, 24, 16].map((h, i) => (
      <i key={i} className="wave-bar" style={{ height: h, animationDelay: `${i * 0.08}s` }} />
    ))}
  </span>
);

const SKILLS: Skill[] = [
  {
    title: "Terminal fixes",
    sub: "Reads the error, writes the command.",
    bg: "linear-gradient(150deg,#1b2a4a,#0c1220)",
    glyph: SquareTerminal,
    app: "Windows Terminal",
    time: "1.1s",
    body: <code>npm install --save-dev typescript</code>,
    actions: ["Paste & run", "Dismiss"],
  },
  {
    title: "PDF to Excel",
    sub: "Geometry, not guesswork. No model involved.",
    bg: "linear-gradient(150deg,#1f3a2c,#0b1510)",
    glyph: FileSpreadsheet,
    app: "Acrobat · 0 model calls",
    time: "0.4s",
    body: (
      <div className="mini-table">
        {["Item", "Q3", "Q4", "Revenue", "2.4M", "2.8M", "Costs", "1.1M", "1.2M"].map((c, i) => (
          <span key={i}>{c}</span>
        ))}
      </div>
    ),
    actions: ["Save to Excel", "Copy"],
  },
  {
    title: "Chat replies",
    sub: "WhatsApp, Gmail, Slack, Teams. It drafts, you send.",
    bg: "linear-gradient(150deg,#3a2140,#140b17)",
    glyph: MessageCircle,
    app: "WhatsApp · Priya",
    time: "1.3s",
    body: <code style={{ fontFamily: "var(--font)", fontSize: 13 }}>Sounds good! I&rsquo;ll be there by 7.</code>,
    actions: ["Paste reply", "Dismiss"],
  },
  {
    title: "Summaries",
    sub: "One line for whatever is on screen.",
    bg: "linear-gradient(150deg,#4a2e17,#170e07)",
    glyph: Sparkles,
    app: "Chrome · article",
    time: "1.0s",
    body: <code style={{ fontFamily: "var(--font)", fontSize: 13, whiteSpace: "normal" }}>Rates hold at 6.5%; next review in February.</code>,
    actions: ["Copy", "Dismiss"],
  },
  {
    title: "Voice",
    sub: "Hold Ctrl+Alt+Space and talk. Hindi, English, Hinglish.",
    bg: "linear-gradient(150deg,#163a3d,#071416)",
    glyph: Mic,
    app: "Listening",
    time: "whisper.cpp",
    body: (
      <div className="mini-voice">
        <Bars />
        <span>&ldquo;isko Hindi mein translate karo&rdquo;</span>
      </div>
    ),
    actions: ["Stop", "Cancel"],
  },
  {
    title: "Safety first",
    sub: "Nothing runs until you approve. Risky commands can't be approved.",
    bg: "linear-gradient(150deg,#3d1a1a,#150808)",
    glyph: ShieldCheck,
    app: "Blocked by Lizi",
    time: "safe",
    body: <code style={{ color: "#ff8a80" }}>Remove-Item C:\ -Recurse -Force</code>,
    actions: ["Copy instead", "Dismiss"],
  },
];

export function Skills() {
  return (
    <section id="skills" className="section">
      <p className="page-intro reveal">
        What Lizi does
        <span>One hotkey, the right action for the app you&rsquo;re in.</span>
      </p>
      <div className="skills-grid">
        {SKILLS.map((s, i) => {
          const Glyph = s.glyph;
          return (
            <a key={s.title} href="#talk" className="skill reveal" style={{ "--rd": `${(i % 3) * 0.08}s` } as React.CSSProperties}>
              <div className="skill__img">
                <div className="skill__scene" style={{ background: s.bg }}>
                  <Glyph className="skill__glyph" strokeWidth={1} aria-hidden="true" />
                  <div className="mini-island">
                    <div className="mini-island__top">
                      <span>{s.app}</span>
                      <em>{s.time}</em>
                    </div>
                    {s.body}
                    <div className="mini-island__acts">
                      <span>{s.actions[0]}</span>
                      <span>{s.actions[1]}</span>
                    </div>
                  </div>
                </div>
                <span className="skill__arrow" aria-hidden="true">
                  <ArrowUpRight />
                </span>
              </div>
              <p className="skill__title">
                <span>{s.title}</span>
                <span>{s.sub}</span>
              </p>
            </a>
          );
        })}
      </div>
    </section>
  );
}
