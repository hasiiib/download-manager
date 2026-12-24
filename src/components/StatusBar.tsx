import { ArrowDown, ArrowUp, CalendarClock, ClipboardCheck, Gauge, ListStart, Timer } from "lucide-react";
import type { MouseEvent } from "react";
import type { Queue, Stats } from "../api";
import { speed } from "../format";

export function StatusBar({ stats, engine, limiter, queues, clipboard, shown, total, onLimiter, onQueue, onEngine }: {
  stats: Stats;
  engine: { ok: boolean; message?: string };
  limiter: string | null;
  queues: Queue[];
  clipboard: boolean;
  shown: number;
  total: number;
  onLimiter: (event: MouseEvent) => void;
  onQueue: (id: string) => void;
  onEngine: () => void;
}) {
  const busy = queues.filter((queue) => queue.state !== "idle");
  return (
    <footer className="statusbar">
      <button className={`engine ${engine.ok ? "ok" : "down"}`} onClick={onEngine} title={engine.ok ? "Download engine is running" : engine.message}>
        <i className="dot" />{engine.ok ? (stats.active ? `${stats.active} downloading` : "Ready") : "Engine stopped. Click to check"}
      </button>
      <span className="num"><ArrowDown size={12} />{speed(stats.downloadSpeed) || "0 B/s"}</span>
      {stats.uploadSpeed > 0 && <span className="num"><ArrowUp size={12} />{speed(stats.uploadSpeed)}</span>}
      <span className="spacer" />
      {busy.map((queue) => (
        <button key={queue.id} onClick={() => onQueue(queue.id)} className={`status-chip q-${queue.state}`} title={queue.message}>
          {queue.state === "running" ? <ListStart size={12} /> : queue.state === "armed" ? <CalendarClock size={12} /> : <Timer size={12} />}
          <span className="truncate">{queue.state === "running" ? `${queue.name} running` : queue.message || queue.name}</span>
        </button>
      ))}
      {limiter && <button onClick={onLimiter} className="status-chip warm"><Gauge size={12} />Limited to {limiter}</button>}
      {clipboard && <span className="muted hide-narrow" title="Namao offers to download links you copy"><ClipboardCheck size={12} />Clipboard</span>}
      <span className="muted num">{shown === total ? `${total} item${total === 1 ? "" : "s"}` : `${shown} of ${total}`}</span>
    </footer>
  );
}
