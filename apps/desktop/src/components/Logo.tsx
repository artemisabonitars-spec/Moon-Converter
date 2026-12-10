import styles from "./Logo.module.css";

/** Símbolo Moon: una "O" con una creciente cóncava en su interior (identidad Moon Player). */
export function LogoMark({
  size = 24,
  weight = 4.5,
  title,
}: {
  size?: number | string;
  weight?: number;
  title?: string;
}) {
  const r = 50 - weight / 2;
  const top = 50 - Math.sqrt(r * r - 11.3 * 11.3);
  const bottom = 100 - top;
  return (
    <svg
      viewBox="0 0 100 100"
      width={size}
      height={size}
      fill="none"
      role={title ? "img" : undefined}
      aria-label={title}
      aria-hidden={title ? undefined : true}
    >
      <circle cx="50" cy="50" r={r} stroke="currentColor" strokeWidth={weight} />
      <path
        d={`M38.7 ${top} C62 ${top + 15} 73 36 73 50 C73 64 62 ${bottom - 15} 38.7 ${bottom} A${r} ${r} 0 1 0 38.7 ${top} Z`}
        fill="currentColor"
      />
    </svg>
  );
}

/** Wordmark "Moon Converter": "Moon" en semibold 600 con la segunda "o" como símbolo, "Converter" en light 300. */
export function Wordmark({ className }: { className?: string }) {
  return (
    <span className={`${styles.wordmark} ${className ?? ""}`} aria-label="Moon Converter" role="img">
      <span className={styles.moon} aria-hidden>
        Mo
        <span className={styles.o}>
          <LogoMark size="100%" weight={15} />
        </span>
        n
      </span>
      <span className={styles.sub} aria-hidden>
        Converter
      </span>
    </span>
  );
}
