export function RippleMark({ size = 28 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 36 36"
      fill="none"
      aria-hidden="true"
      className="shrink-0"
    >
      <circle cx="18" cy="18" r="16" stroke="url(#rip1)" strokeWidth="2" opacity="0.45" />
      <circle cx="18" cy="18" r="10.5" stroke="url(#rip1)" strokeWidth="2.2" opacity="0.8" />
      <circle cx="18" cy="18" r="4.5" fill="url(#rip2)" />
      <defs>
        <linearGradient id="rip1" x1="2" y1="2" x2="34" y2="34" gradientUnits="userSpaceOnUse">
          <stop stopColor="#38bdf8" />
          <stop offset="1" stopColor="#22d3ee" />
        </linearGradient>
        <linearGradient id="rip2" x1="13" y1="13" x2="23" y2="23" gradientUnits="userSpaceOnUse">
          <stop stopColor="#0ea5e9" />
          <stop offset="1" stopColor="#22d3ee" />
        </linearGradient>
      </defs>
    </svg>
  );
}
