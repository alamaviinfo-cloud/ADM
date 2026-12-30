import { useId } from "react";

/** ADM's mark: many connections joining into one file. Drawn from the chosen logo
 *  (assets/brand/adm) so it stays sharp at small sizes. */
export function AdmMark({ size = 30 }: { size?: number }) {
  const id = useId().replace(/:/g, "");
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" fill="none" aria-hidden="true" className="adm-mark">
      <defs>
        <linearGradient id={`${id}t`} x1="12" y1="0" x2="52" y2="64" gradientUnits="userSpaceOnUse">
          <stop stopColor="#e6f2fe" />
          <stop offset="1" stopColor="#b7d8f8" />
        </linearGradient>
        <linearGradient id={`${id}a`} x1="32" y1="9" x2="32" y2="56" gradientUnits="userSpaceOnUse">
          <stop stopColor="#3f93ee" />
          <stop offset="1" stopColor="#1760c8" />
        </linearGradient>
      </defs>
      <rect x="1" y="1" width="62" height="62" rx="17" fill={`url(#${id}t)`} stroke="#fff" strokeOpacity=".9" strokeWidth="1.5" />
      <path d="M16.5 13v5c0 9 11.5 10.500 14 22" stroke="#6fd3bb" strokeWidth="7.500" strokeLinecap="round" />
      <path d="M47.500 13v5c0 9-11.500 10.500-14 22" stroke="#ffab80" strokeWidth="7.500" strokeLinecap="round" />
      <path d="M28 12.500a3 3 0 0 1 3-3h2a3 3 0 0 1 3 3V38h6.800a2.600 2.600 0 0 1 1.900 4.400L34 54.200a2.700 2.700 0 0 1-4 0L19.300 42.400A2.600 2.600 0 0 1 21.200 38H28z" fill={`url(#${id}a)`} />
    </svg>
  );
}
