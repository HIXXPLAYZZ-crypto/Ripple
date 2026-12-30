"use client";

import { useState } from "react";
import {
  Play,
  SkipBack,
  Pause,
  SkipForward,
  Repeat,
  Volume1,
  Rewind,
  Heart,
  FastForward,
  Volume2,
  Mic,
  Shuffle,
  Square,
  Sliders,
  Settings,
} from "lucide-react";
import { formatDuration } from "@/lib/api";

const DEMO_TRACKS = [
  { id: "d1", title: "Midnight Wave (Demo)", artist: "Synthetic Horizons", length_ms: 224_000, source: "Demo Simulation" },
  { id: "d2", title: "Electric Tide (Demo)", artist: "Cyan Pulse", length_ms: 198_000, source: "Demo Simulation" },
  { id: "d3", title: "Deep Horizon (Demo)", artist: "Azure Drift", length_ms: 262_000, source: "Demo Simulation" },
];

export function PanelSimulator() {
  const [idx, setIdx] = useState(0);
  const [paused, setPaused] = useState(false);
  const [volume, setVolume] = useState(80);
  const [pos, setPos] = useState(64_000);
  const [loop, setLoop] = useState<"Off" | "Track" | "Queue">("Off");
  const [fav, setFav] = useState(false);
  const [activeFilter, setActiveFilter] = useState("None");
  const [lastAction, setLastAction] = useState("Interactive preview — simulated data only");

  const track = DEMO_TRACKS[idx];
  const progressPct = Math.min(100, Math.round((pos / track.length_ms) * 100));

  const act = (label: string, fn: () => void) => {
    fn();
    setLastAction(label);
  };

  return (
    <div className="glass-panel rounded-2xl p-5 shadow-2xl shadow-sky-950/40">
      <div className="mb-3 flex items-center justify-between">
        <span className="inline-flex items-center gap-2 rounded-full border border-amber-400/30 bg-amber-500/10 px-2.5 py-0.5 text-[11px] font-medium text-amber-300">
          Simulated Interactive Control Panel
        </span>
        <span className="font-mono text-[11px] text-cyan-300">3×5 Grid • 15 Stable IDs</span>
      </div>

      <div className="rounded-xl border border-sky-400/20 bg-navy-900/90 p-4">
        <div className="flex items-start justify-between gap-4">
          <div>
            <p className="text-xs font-semibold uppercase tracking-wider text-sky-400">
              {paused ? "Paused" : "Now Playing"} • {track.source}
            </p>
            <h3 className="mt-1 text-lg font-semibold text-white">{track.title}</h3>
            <p className="text-sm text-slate-400">{track.artist}</p>
          </div>
          <div className="flex h-12 w-12 items-center justify-center rounded-xl bg-gradient-to-br from-sky-500/25 to-cyan-400/20 text-cyan-300 ring-1 ring-sky-400/30">
            <Sliders className="h-5 w-5" />
          </div>
        </div>

        <div className="mt-4">
          <div className="h-1.5 w-full overflow-hidden rounded-full bg-slate-800">
            <div
              className="h-full rounded-full bg-gradient-to-r from-sky-500 to-cyan-300 transition-all duration-300"
              style={{ width: `${progressPct}%` }}
            />
          </div>
          <div className="mt-1.5 flex justify-between font-mono text-xs text-slate-400">
            <span>{formatDuration(pos)}</span>
            <span>Vol {volume}% • Loop: {loop} • Filter: {activeFilter}</span>
            <span>{formatDuration(track.length_ms)}</span>
          </div>
        </div>

        <select
          aria-label="Select a suggested song"
          className="mt-4 w-full rounded-lg border border-sky-400/20 bg-navy-800 px-3 py-2 text-sm text-slate-200 focus:border-cyan-400 focus:outline-none"
          value={track.id}
          onChange={(e) => {
            const next = DEMO_TRACKS.findIndex((t) => t.id === e.target.value);
            if (next >= 0) {
              act(`Selected suggested: ${DEMO_TRACKS[next].title}`, () => {
                setIdx(next);
                setPos(0);
                setPaused(false);
              });
            }
          }}
        >
          {DEMO_TRACKS.map((t) => (
            <option key={t.id} value={t.id}>
              {t.title} — {t.artist}
            </option>
          ))}
        </select>

        {/* Exact 3x5 button grid */}
        <div className="mt-3 grid grid-cols-5 gap-2">
          {/* Row 1 */}
          <SimBtn label="Play" active={!paused} onClick={() => act("Resume playback", () => setPaused(false))}><Play className="h-4 w-4" /></SimBtn>
          <SimBtn label="Prev" onClick={() => act("Previous track", () => { setIdx((idx + DEMO_TRACKS.length - 1) % DEMO_TRACKS.length); setPos(0); })}><SkipBack className="h-4 w-4" /></SimBtn>
          <SimBtn label="Pause" active={paused} onClick={() => act("Paused playback", () => setPaused(true))}><Pause className="h-4 w-4" /></SimBtn>
          <SimBtn label="Skip" onClick={() => act("Skipped track", () => { setIdx((idx + 1) % DEMO_TRACKS.length); setPos(0); })}><SkipForward className="h-4 w-4" /></SimBtn>
          <SimBtn label={`Loop`} active={loop !== "Off"} onClick={() => act("Cycled loop mode", () => setLoop(loop === "Off" ? "Track" : loop === "Track" ? "Queue" : "Off"))}><Repeat className="h-4 w-4" /></SimBtn>

          {/* Row 2 */}
          <SimBtn label="Vol -" onClick={() => act("Volume -10%", () => setVolume((v) => Math.max(0, v - 10)))}><Volume1 className="h-4 w-4" /></SimBtn>
          <SimBtn label="-15s" onClick={() => act("Rewound 15s", () => setPos((p) => Math.max(0, p - 15_000)))}><Rewind className="h-4 w-4" /></SimBtn>
          <SimBtn label="Fav" active={fav} onClick={() => act(fav ? "Removed favorite" : "Saved favorite", () => setFav(!fav))}><Heart className="h-4 w-4" /></SimBtn>
          <SimBtn label="+15s" onClick={() => act("Forwarded 15s", () => setPos((p) => Math.min(track.length_ms, p + 15_000)))}><FastForward className="h-4 w-4" /></SimBtn>
          <SimBtn label="Vol +" onClick={() => act("Volume +10%", () => setVolume((v) => Math.min(150, v + 10)))}><Volume2 className="h-4 w-4" /></SimBtn>

          {/* Row 3 */}
          <SimBtn label="Voice" onClick={() => act("Opened Voice Effects modal", () => {})}><Mic className="h-4 w-4" /></SimBtn>
          <SimBtn label="Shuffle" onClick={() => act("Shuffled demo queue", () => {})}><Shuffle className="h-4 w-4" /></SimBtn>
          <SimBtn label="Stop" danger onClick={() => act("Stopped playback", () => { setPaused(true); setPos(0); })}><Square className="h-4 w-4" /></SimBtn>
          <SimBtn label="Filters" active={activeFilter !== "None"} onClick={() => act("Toggled Bassboost DSP", () => setActiveFilter(activeFilter === "None" ? "Bassboost" : "None"))}><Sliders className="h-4 w-4" /></SimBtn>
          <SimBtn label="Settings" onClick={() => act("Opened Server Settings menu", () => {})}><Settings className="h-4 w-4" /></SimBtn>
        </div>
      </div>

      <p className="mt-3 text-center font-mono text-xs text-slate-400">{lastAction}</p>
    </div>
  );
}

function SimBtn({
  children,
  label,
  active,
  danger,
  onClick,
}: {
  children: React.ReactNode;
  label: string;
  active?: boolean;
  danger?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`flex flex-col items-center justify-center gap-1 rounded-lg border px-1 py-2 text-[11px] font-medium transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-cyan-400 ${
        danger
          ? "border-rose-500/35 bg-rose-500/15 text-rose-200 hover:bg-rose-500/25"
          : active
          ? "border-cyan-400/50 bg-sky-500/20 text-cyan-200"
          : "border-white/10 bg-navy-800/80 text-slate-200 hover:border-sky-400/35 hover:bg-navy-700"
      }`}
    >
      {children}
      <span className="truncate">{label}</span>
    </button>
  );
}
