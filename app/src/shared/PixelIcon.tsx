/** Icons drawn on a grid of 16 by 16 pixels. */
const DRAWINGS = {
  translate:
    "M2 4h10v1H2zM10 2h1v5h-1zM11 3h1v3h-1zM12 4h1v1h-1zM4 11h10v1H4zM5 9h1v5H5zM4 10h1v3H4zM3 11h1v1H3z",
  library:
    "M2 2h5v1H2zM2 6h5v1H2zM2 2h1v5H2zM6 2h1v5H6zM9 2h5v1H9zM9 6h5v1H9zM9 2h1v5H9zM13 2h1v5h-1zM2 9h5v1H2zM2 13h5v1H2zM2 9h1v5H2zM6 9h1v5H6zM9 9h5v1H9zM9 13h5v1H9zM9 9h1v5H9zM13 9h1v5h-1z",
  settings: "M2 4h12v1H2zM9 2h3v5H9zM2 11h12v1H2zM4 9h3v5H4z",
  arrow: "M2 7h9v2H2zM9 4h1v8H9zM10 5h1v6h-1zM11 6h1v4h-1zM12 7h1v2h-1z",
  back: "M5 7h9v2H5zM6 4h1v8H6zM5 5h1v6H5zM4 6h1v4H4zM3 7h1v2H3z",
  down: "M3 5h2v2H3zM5 7h2v2H5zM7 9h2v2H7zM9 7h2v2H9zM11 5h2v2h-2z",
  pause: "M4 3h3v10H4zM9 3h3v10H9z",
  resume: "M4 3h2v10H4zM6 4h2v8H6zM8 5h2v6H8zM10 6h2v4h-2zM12 7h1v2h-1z",
  remove:
    "M3 3h2v2H3zM5 5h2v2H5zM7 7h2v2H7zM9 9h2v2H9zM11 11h2v2h-2zM11 3h2v2h-2zM9 5h2v2H9zM5 9h2v2H5zM3 11h2v2H3z",
  attention: "M7 2h2v8H7zM7 12h2v2H7z",
  info: "M5 1h6v1H5zM3 2h2v1H3zM11 2h2v1h-2zM2 3h1v2H2zM13 3h1v2h-1zM1 5h1v6H1zM14 5h1v6h-1zM2 11h1v2H2zM13 11h1v2h-1zM3 13h2v1H3zM11 13h2v1h-2zM5 14h6v1H5zM7 4h2v2H7zM7 7h2v5H7z",
  done: "M12 3h2v2h-2zM10 5h2v2h-2zM8 7h2v2H8zM6 9h2v2H6zM4 7h2v2H4zM2 5h2v2H2z",
  show: "M5 4h6v1H5zM3 5h2v1H3zM11 5h2v1h-2zM2 6h1v1H2zM13 6h1v1h-1zM1 7h1v2H1zM14 7h1v2h-1zM2 9h1v1H2zM13 9h1v1h-1zM3 10h2v1H3zM11 10h2v1h-2zM5 11h6v1H5zM6 7h4v2H6zM7 6h2v4H7z",
  hide: "M1 7h1v1H1zM14 7h1v1h-1zM2 8h1v1H2zM13 8h1v1h-1zM3 9h2v1H3zM11 9h2v1h-2zM5 10h6v1H5zM2 11h1v1H2zM13 11h1v1h-1zM5 12h1v1H5zM10 12h1v1h-1z",
} as const;

export type IconName = keyof typeof DRAWINGS;

export function PixelIcon({ name, size = 16 }: { name: IconName; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="currentColor"
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      <path d={DRAWINGS[name]} />
    </svg>
  );
}
