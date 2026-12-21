import { MODE_ADAPTIVE, MODE_ANC, MODE_OFF, MODE_TRANSPARENCY } from "../types/podstudio";

/**
 * One family of ring glyphs:
 * Off = empty ring · Noise Cancellation = solid · Transparency = permeable (dashed)
 * · Adaptive = half and half.
 */
export function ModeIcon({ mode, size = 18 }: { mode: number; size?: number }) {
  const ring = { cx: 9, cy: 9, r: 6.75, fill: "none", stroke: "currentColor", strokeWidth: 1.5 };
  return (
    <svg width={size} height={size} viewBox="0 0 18 18" aria-hidden>
      {mode === MODE_OFF && <circle {...ring} />}
      {mode === MODE_ANC && <circle cx={9} cy={9} r={7.5} fill="currentColor" />}
      {mode === MODE_TRANSPARENCY && (
        <>
          <circle {...ring} strokeDasharray="2.2 2.2" strokeLinecap="round" />
          <circle cx={9} cy={9} r={1.6} fill="currentColor" />
        </>
      )}
      {mode === MODE_ADAPTIVE && (
        <>
          <circle {...ring} />
          <path d="M9 2.25 A6.75 6.75 0 0 0 9 15.75 Z" fill="currentColor" />
        </>
      )}
    </svg>
  );
}
