export function Logo({ size = 28 }: { size?: number }) {
  return (
    <svg className="logo" viewBox="0 0 256 256" width={size} height={size} aria-hidden="true">
      <rect width="256" height="256" rx="61" fill="#ffb400" />
      <circle cx="128" cy="128" r="84" fill="#1b1d21" />
      <circle cx="128" cy="128" r="56" fill="#ffb400" />
      <circle cx="128" cy="128" r="26" fill="#1b1d21" />
    </svg>
  );
}
