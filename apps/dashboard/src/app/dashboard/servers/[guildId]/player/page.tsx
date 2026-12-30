"use client";

import { use, useEffect, useRef, useState } from "react";
import { apiFetch, formatDuration, WS_URL } from "@/lib/api";
import type { PlayerSnapshot } from "@/lib/types";
import {
  GripVertical,
  Pause,
  Play,
  Repeat,
  Shuffle,
  SkipBack,
  SkipForward,
  Square,
  Trash2,
  Volume2,
} from "lucide-react";

export default function LivePlayerPage({
  params,
}: {
  params: Promise<{ guildId: string }>;
}) {
  const { guildId } = use(params);
  const [player, setPlayer] = useState<PlayerSnapshot | null>(null);
  const [wsState, setWsState] = useState<"connecting" | "live" | "reconnecting">("connecting");
  const [query, setQuery] = useState("");
  const [dragIdx, setDragIdx] = useState<number | null>(null);
  const wsRef = useRef<WebSocket | null>(null);

  useEffect(() => {
    apiFetch<PlayerSnapshot>(`/api/v1/guilds/${guildId}/player`)
      .then(setPlayer)
      .catch(() => {});

    let closed = false;
    let attempt = 0;

    const connect = () => {
      if (closed) return;
      const ws = new WebSocket(WS_URL);
      wsRef.current = ws;

      ws.onopen = () => {
        attempt = 0;
        setWsState("live");
        ws.send(JSON.stringify({ op: "subscribe_guild", guild_id: guildId }));
      };

      ws.onmessage = (evt) => {
        try {
          const env = JSON.parse(evt.data);
          if (env?.payload?.type === "PLAYER_STATE" && env.payload.data?.guild_id === guildId) {
            setPlayer(env.payload.data);
          }
        } catch {
          // ignore malformed frame
        }
      };

      ws.onclose = () => {
        if (closed) return;
        setWsState("reconnecting");
        const delay = Math.min(15_000, 500 * 2 ** attempt++);
        setTimeout(connect, delay);
      };
    };

    connect();
    return () => {
      closed = true;
      wsRef.current?.close();
    };
  }, [guildId]);

  const sendAction = async (body: Record<string, unknown>) => {
    await apiFetch(`/api/v1/guilds/${guildId}/player/action`, {
      method: "POST",
      body: JSON.stringify(body),
    }).catch(() => {});
  };

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-3xl font-bold text-white">Real-Time Music Player</h1>
          <p className="font-mono text-xs text-slate-400">Guild: {guildId}</p>
        </div>
        <span
          className={`rounded-full px-3 py-1 text-xs font-medium ${
            wsState === "live"
              ? "bg-emerald-500/15 text-emerald-300"
              : "bg-amber-500/15 text-amber-300"
          }`}
        >
          WebSocket: {wsState}
        </span>
      </div>

      <section className="glass-panel rounded-2xl p-6">
        {player?.current ? (
          <div className="space-y-4">
            <div>
              <p className="text-xs uppercase tracking-wider text-cyan-400">
                {player.paused ? "Paused" : "Now Playing"} • {player.current.source}
              </p>
              <h2 className="mt-1 text-2xl font-bold text-white">{player.current.title}</h2>
              <p className="text-slate-400">{player.current.author}</p>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <CtrlBtn onClick={() => sendAction({ action: "previous" })} label="Previous"><SkipBack className="h-4 w-4" /></CtrlBtn>
              <CtrlBtn onClick={() => sendAction({ action: player.paused ? "resume" : "pause" })} label={player.paused ? "Resume" : "Pause"}>
                {player.paused ? <Play className="h-4 w-4" /> : <Pause className="h-4 w-4" />}
              </CtrlBtn>
              <CtrlBtn onClick={() => sendAction({ action: "skip" })} label="Skip"><SkipForward className="h-4 w-4" /></CtrlBtn>
              <CtrlBtn onClick={() => sendAction({ action: "shuffle" })} label="Shuffle"><Shuffle className="h-4 w-4" /></CtrlBtn>
              <CtrlBtn
                onClick={() =>
                  sendAction({
                    action: "loop",
                    mode: player.loop_mode === "off" ? "track" : player.loop_mode === "track" ? "queue" : "off",
                  })
                }
                label={`Loop: ${player.loop_mode}`}
              >
                <Repeat className="h-4 w-4" />
              </CtrlBtn>
              <CtrlBtn onClick={() => sendAction({ action: "stop" })} label="Stop"><Square className="h-4 w-4" /></CtrlBtn>
              <div className="ml-auto flex items-center gap-2 text-sm text-slate-300">
                <Volume2 className="h-4 w-4 text-cyan-400" />
                <input
                  type="range"
                  min={0}
                  max={150}
                  value={player.volume}
                  onChange={(e) => sendAction({ action: "volume", volume: Number(e.target.value) })}
                  className="w-28 accent-cyan-400"
                />
                <span className="font-mono text-xs">{player.volume}%</span>
              </div>
            </div>
          </div>
        ) : (
          <p className="text-sm text-slate-400">Nothing is currently playing in this server.</p>
        )}

        <form
          className="mt-5 flex gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (query.trim()) {
              sendAction({ action: "play", query: query.trim() });
              setQuery("");
            }
          }}
        >
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Add song title or URL to queue..."
            className="flex-1 rounded-xl border border-sky-400/20 bg-navy-900 px-3.5 py-2 text-sm text-white placeholder-slate-500 focus:border-cyan-400 focus:outline-none"
          />
          <button
            type="submit"
            className="rounded-xl bg-sky-500 px-4 py-2 text-sm font-semibold text-navy-950 hover:bg-cyan-400"
          >
            Enqueue
          </button>
        </form>
      </section>

      <section className="glass-panel rounded-2xl p-6">
        <h2 className="mb-3 text-lg font-semibold text-white">
          Queue ({player?.queue.length ?? 0}) — drag rows to reorder
        </h2>
        {!player || player.queue.length === 0 ? (
          <p className="text-sm text-slate-400">Queue is empty.</p>
        ) : (
          <ul className="space-y-2">
            {player.queue.map((t, i) => (
              <li
                key={t.entry_id}
                draggable
                onDragStart={() => setDragIdx(i)}
                onDragOver={(e) => e.preventDefault()}
                onDrop={() => {
                  if (dragIdx !== null && dragIdx !== i) {
                    sendAction({ action: "move", from: dragIdx, to: i });
                  }
                  setDragIdx(null);
                }}
                className="flex items-center gap-3 rounded-xl border border-white/5 bg-navy-900/75 p-3 text-sm hover:border-sky-400/25"
              >
                <GripVertical className="h-4 w-4 cursor-grab text-slate-500" />
                <span className="w-6 font-mono text-xs text-slate-500">{i + 1}</span>
                <div className="min-w-0 flex-1">
                  <p className="truncate font-medium text-white">{t.title}</p>
                  <p className="truncate text-xs text-slate-400">{t.author}</p>
                </div>
                <span className="font-mono text-xs text-slate-400">{formatDuration(t.length_ms)}</span>
                <button
                  type="button"
                  aria-label="Remove track"
                  onClick={() => sendAction({ action: "remove", index: i })}
                  className="rounded-lg p-1.5 text-slate-400 hover:bg-rose-500/20 hover:text-rose-300"
                >
                  <Trash2 className="h-4 w-4" />
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

function CtrlBtn({ children, label, onClick }: { children: React.ReactNode; label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-label={label}
      title={label}
      className="inline-flex items-center gap-1.5 rounded-xl border border-white/10 bg-navy-800 px-3 py-2 text-xs font-medium text-slate-100 hover:border-cyan-400/40 hover:bg-navy-700"
    >
      {children}
      <span>{label}</span>
    </button>
  );
}
