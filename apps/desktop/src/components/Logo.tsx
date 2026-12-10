import { useId } from "react";
import styles from "./Logo.module.css";

/**
 * Símbolo Moon Converter: anillo circular con doble creciente cóncava en su interior
 * (evocando transformación de fase / formato dentro de la familia visual Moon).
 */
export function LogoMark({
  size = 24,
  weight = 5.5,
  title,
}: {
  size?: number | string;
  weight?: number;
  title?: string;
}) {
  const clipId = useId();
  const r = 50 - weight / 2;
  const arcR = r * 1.14;
  // Dos arcos concéntricos paralelos desplazados a la derecha para formar la doble creciente izquierda
  const cx1 = 50 + r * 0.34;
  const cx2 = 50 + r * 0.54;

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
      <defs>
        <clipPath id={clipId}>
          <circle cx="50" cy="50" r={r} />
        </clipPath>
      </defs>
      <circle cx="50" cy="50" r={r} stroke="currentColor" strokeWidth={weight} />
      <g clipPath={`url(#${clipId})`} stroke="currentColor" strokeWidth={weight}>
        <circle cx={cx1} cy="50" r={arcR} />
        <circle cx={cx2} cy="50" r={arcR} />
      </g>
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
          <LogoMark size="100%" weight={11} />
        </span>
        n
      </span>
      <span className={styles.sub} aria-hidden>
        Converter
      </span>
    </span>
  );
}
