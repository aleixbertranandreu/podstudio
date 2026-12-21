import { MODE_ADAPTIVE, MODE_ANC, MODE_OFF, MODE_TRANSPARENCY } from "../types/podstudio";

const WAVES_LEFT = "M5.1 8.6a7.6 7.6 0 0 0 0 6.8M2.1 6.6a11.6 11.6 0 0 0 0 10.8";
const WAVES_RIGHT = "M18.9 8.6a7.6 7.6 0 0 1 0 6.8M21.9 6.6a11.6 11.6 0 0 1 0 10.8";

/**
 * A listener and the sound around them:
 * Off = just the listener · Cancellation = sealed in · Transparency = sound
 * comes in from both sides · Adaptive = half sealed, half open.
 */
export function ModeIcon({ mode, size = 24 }: { mode: number; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.6}
      strokeLinecap="round"
      className="block"
      aria-hidden
    >
      <g
        fill="currentColor"
        stroke="none"
        transform={mode === MODE_OFF ? "translate(12 12) scale(1.35) translate(-12 -12)" : undefined}
      >
        <circle cx={12} cy={9.1} r={2.9} />
        <path d="M7.2 17.2a4.8 4.1 0 0 1 9.6 0Z" />
      </g>
      {mode === MODE_ANC && <circle cx={12} cy={12} r={10} />}
      {mode === MODE_TRANSPARENCY && <path d={`${WAVES_LEFT}${WAVES_RIGHT}`} />}
      {mode === MODE_ADAPTIVE && <path d={`M12 2a10 10 0 0 0 0 20${WAVES_RIGHT}`} />}
    </svg>
  );
}
