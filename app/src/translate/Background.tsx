import styles from "./Background.module.css";
import { LETTERS } from "./letters";

const DOT = 4;
/** The order in which the 16 places of a 4 by 4 square are filled, so that few dots lie evenly. */
const ORDER = [0, 10, 2, 8, 5, 15, 7, 13, 1, 11, 3, 9, 4, 14, 6, 12];
/** How many of the 16 are filled in each row of squares, from the top. */
const ROWS = [1, 2, 3, 4, 6, 8, 10, 12, 14, 16];

/** Letters of many scripts over a horizon of dots. */
export function Background() {
  return (
    <div className={styles.background} aria-hidden="true">
      {LETTERS.map(({ x, y, size, letter }) => (
        <svg
          key={letter}
          className={styles.letter}
          style={{ left: `${x}%`, top: `${y}%` }}
          width={size}
          height={size}
          viewBox="0 0 16 16"
        >
          <path d={letter} />
        </svg>
      ))}
      <svg className={styles.horizon} width="100%" height={ROWS.length * 4 * DOT}>
        <defs>
          {ROWS.map((filled) => (
            <pattern
              key={filled}
              id={`dots-${filled}`}
              width={4 * DOT}
              height={4 * DOT}
              patternUnits="userSpaceOnUse"
            >
              <path d={ORDER.slice(0, filled).map(dot).join("")} />
            </pattern>
          ))}
        </defs>
        {ROWS.map((filled, row) => (
          <rect
            key={filled}
            width="100%"
            y={row * 4 * DOT}
            height={4 * DOT}
            fill={`url(#dots-${filled})`}
          />
        ))}
      </svg>
    </div>
  );
}

function dot(place: number): string {
  return `M${(place % 4) * DOT} ${Math.floor(place / 4) * DOT}h${DOT}v${DOT}h-${DOT}z`;
}
