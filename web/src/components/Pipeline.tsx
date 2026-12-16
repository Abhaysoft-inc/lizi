const LEFT = [
  { n: "01", title: "Capture", sub: "The window you're working in" },
  { n: "03", title: "Route", sub: "Rules pick the task, no model needed" },
  { n: "05", title: "Approve", sub: "Nothing runs until you click" },
];
const RIGHT = [
  { n: "02", title: "Read", sub: "Windows OCR, on the device" },
  { n: "04", title: "Think", sub: "qwen3:1.7b through local Ollama" },
  { n: "06", title: "Act", sub: "Paste, run, save to Excel or copy" },
];

function Col({ items, side }: { items: typeof LEFT; side: "l" | "r" }) {
  return (
    <div className={`exp__col exp__col--${side}`}>
      {items.map((it) => (
        <p key={it.n} className="exp__item">
          <span>
            <span className="exp__num">{it.n}</span> {it.title}
          </span>
          <span>{it.sub}</span>
        </p>
      ))}
    </div>
  );
}

export function Pipeline() {
  return (
    <section className="section exp" aria-labelledby="how-label">
      <p id="how-label" className="section-label reveal">
        How it works, in about a second
      </p>
      <div className="exp__list">
        <Col items={LEFT} side="l" />
        <Col items={RIGHT} side="r" />
      </div>
    </section>
  );
}
