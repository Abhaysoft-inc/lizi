const LINKS = [
  { href: "https://github.com/Abhaysoft-inc/lizi", label: "GitHub", external: true },
  { href: "#island", label: "Island" },
  { href: "#privacy", label: "Privacy" },
  { href: "#talk", label: "Talk to Lizi" },
];

export function Footer() {
  return (
    <footer className="footer">
      <p className="footer__copy">© 2026 Lizi. Built in Rust, runs on your machine.</p>
      <ul className="footer__links">
        {LINKS.map((l) => (
          <li key={l.label}>
            <a href={l.href} {...(l.external ? { target: "_blank", rel: "noopener noreferrer" } : {})}>
              {l.label}
            </a>
          </li>
        ))}
      </ul>
    </footer>
  );
}
