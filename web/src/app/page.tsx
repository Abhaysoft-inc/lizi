import { Footer } from "@/components/Footer";
import { Home } from "@/components/Home";
import { IslandDemo } from "@/components/IslandDemo";
import { Pipeline } from "@/components/Pipeline";
import { Roll } from "@/components/Roll";
import { Shell } from "@/components/Shell";
import { Skills } from "@/components/Skills";
import { Thread } from "@/components/Thread";
import { Topbar } from "@/components/Topbar";
import { ArrowOut } from "@/components/icons";

const STACK = [
  ["Rust", "core"],
  ["egui", "island UI"],
  ["Ollama", "local models"],
  ["qwen3:1.7b", "text"],
  ["qwen3-vl:4b", "vision"],
  ["whisper.cpp", "voice"],
  ["Windows OCR", "reading"],
];

export default function Page() {
  return (
    <Shell>
      <Topbar />
      <main>
        <Home />

        <div className="gap-lg" />
        <section id="island" className="section">
          <p className="page-intro reveal">
            Meet the island
            <span>It sits at the top of your screen and grows when it has something for you.</span>
          </p>
          <IslandDemo />
          <p className="kbd-hint reveal">
            <kbd>Ctrl</kbd>+<kbd>Enter</kbd> approves · <kbd>Esc</kbd> dismisses · about 1 s from hotkey to suggestion on an RTX 3050
          </p>
        </section>

        <div className="gap-xl" />
        <Skills />

        <div className="gap-xl" />
        <Pipeline />

        <div className="gap-xl" />
        <section id="privacy" className="section">
          <p className="statement reveal">
            Lizi has no TLS compiled in. <span>It can only talk to 127.0.0.1, so your screen never leaves your laptop. Turn on airplane mode and it works the same.</span>
          </p>
          <ul className="stack reveal" aria-label="Built on">
            {STACK.map(([name, role]) => (
              <li key={name}>
                {name} <small>{role}</small>
              </li>
            ))}
          </ul>
        </section>

        <div className="gap-xl" />
        <section id="talk" className="section">
          <p className="page-intro reveal">
            Talk to Lizi
            <span>Pick a message. This is what the island says back.</span>
          </p>
          <Thread />
        </section>

        <section id="get" className="closing">
          <p className="statement reveal">
            Your AI, <span>on your machine.</span>
          </p>
          <div className="closing__row reveal">
            <span className="pill">
              <span className="dot" aria-hidden="true" />
              No account, no cloud
            </span>
            <a className="pill pill--ghost" href="https://github.com/Abhaysoft-inc/lizi" target="_blank" rel="noopener noreferrer">
              View source
            </a>
            <a
              className="pill pill--solid"
              href="https://github.com/Abhaysoft-inc/lizi/releases/latest/download/Lizi-standalone.exe"
            >
              <Roll text="Download for Windows" />
              <ArrowOut />
            </a>
          </div>
        </section>
      </main>
      <Footer />
    </Shell>
  );
}
