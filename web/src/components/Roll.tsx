// Letters slide up while a copy rolls in from below, staggered per letter (CSS in globals.css).
export function Roll({ text }: { text: string }) {
  const letters = [...text];
  const row = letters.map((c, i) => (
    <span key={i} style={{ "--i": i } as React.CSSProperties}>
      {c}
    </span>
  ));
  return (
    <>
      <span className="sr-only">{text}</span>
      <span className="roll" aria-hidden="true">
        <span className="roll__a">{row}</span>
        <span className="roll__b">{row}</span>
      </span>
    </>
  );
}
