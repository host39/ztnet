/** The line icons of the design (#17), drawn on a 24 by 24 grid. */
const paths = {
  home: "M3 10.5 12 3l9 7.5V20a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z",
  shield: "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z",
  pulse: "M3 12h4l3 8 4-16 3 8h4",
  search: "M4 11a7 7 0 1 0 14 0a7 7 0 1 0-14 0M20 20l-4-4",
  globe:
    "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M3 12h18M12 3c3 3 4 6 4 9s-1 6-4 9c-3-3-4-6-4-9s1-6 4-9",
  wifi: "M2 9a15 15 0 0 1 20 0M5.5 12.8a10 10 0 0 1 13 0M9 16.4a5 5 0 0 1 6 0M12 20h.01",
  wired: "M4 5h16v11H4zM9 20h6",
  lan: "M9 3h6v5H9zM3 16h6v5H3zM15 16h6v5h-6zM12 8v4M6 16v-4h12v4",
  lines: "M4 6h16M4 12h10M4 18h16",
  copy: "M9 9h11v11H9zM5 15H4V4h11v1",
  check: "M5 12.5l4.5 4.5L19 7.5",
  close: "M6 6l12 12M18 6L6 18",
  plus: "M12 5v14M5 12h14",
  forward: "M9 5l7 7-7 7",
  dots: "M5 12h.01M12 12h.01M19 12h.01",
  pause: "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M10 9v6M14 9v6",
  clock: "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M12 7v5l3 2",
  lock: "M5 11h14v10H5zM8 11V7a4 4 0 0 1 8 0v4",
  trash: "M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14",
  help: "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M9.5 9.2a2.6 2.6 0 0 1 5 .8c0 1.8-2.5 2.2-2.5 4M12 17h.01",
  settings:
    "M4 7h9M17 7h3M4 17h3M11 17h9M13 7a2 2 0 1 0 4 0a2 2 0 1 0-4 0M7 17a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
} as const;

export type IconName = keyof typeof paths;

export function Icon({ name, size = 16 }: { name: IconName; size?: number }) {
  return (
    <svg
      aria-hidden="true"
      className="icon"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      strokeWidth={name === "dots" ? 3 : 1.8}
    >
      <path d={paths[name]} />
    </svg>
  );
}

/** The brand kit's mark, Node Z on its tile. */
export function Mark({ size = 30, className }: { size?: number; className?: string }) {
  const nodes = [34, 94].flatMap((x) => [38, 90].map((y) => [x, y] as const));
  return (
    <svg aria-hidden="true" className={className} width={size} height={size} viewBox="0 0 128 128">
      <rect width="128" height="128" rx="28" fill="#b4532a" />
      <path
        d="M34 38H94L34 90H94"
        fill="none"
        stroke="#fff4e6"
        strokeWidth="10"
        strokeLinecap="round"
        strokeLinejoin="round"
        pathLength={1}
      />
      {nodes.map(([x, y]) => (
        <g key={`${x} ${y}`}>
          <circle cx={x} cy={y} r="13" fill="#fff4e6" />
          <circle cx={x} cy={y} r="5" fill="#b4532a" />
        </g>
      ))}
    </svg>
  );
}
