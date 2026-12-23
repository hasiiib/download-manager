import {
  AlertTriangle, CheckCircle2, CircleDashed, Clapperboard, Clock3, Globe2, Inbox, ListPlus, Plus, Rss, Timer,
} from "lucide-react";
import type { ReactNode } from "react";
import type { Queue } from "../api";
import type { View } from "../rows";
import { FileIcon } from "../ui";

export interface SidebarProps {
  view: View;
  counts: Record<string, number>;
  categories: string[];
  queues: Queue[];
  onView: (view: View) => void;
  onTool: (tool: "grabber" | "batch" | "feeds" | "scheduler" | "media") => void;
  onNewQueue: () => void;
}

function Item({ active, icon, label, count, onClick, alert, badge }: {
  active: boolean; icon: ReactNode; label: string; count?: number; onClick: () => void; alert?: boolean; badge?: ReactNode;
}) {
  return (
    <button className={`nav-item${active ? " active" : ""}`} onClick={onClick} aria-current={active ? "page" : undefined}>
      <span className="nav-icon">{icon}</span>
      <span className="nav-label">{label}</span>
      {badge}
      {count ? <span className={`nav-count${alert ? " alert" : ""}`}>{count}</span> : null}
    </button>
  );
}

export function Logo({ size = 24 }: { size?: number }) {
  return (
    <svg viewBox="0 0 1024 1024" width={size} height={size} aria-hidden="true" className="logo">
      <defs>
        <linearGradient id="logo-g" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#5BE6A8" /><stop offset=".5" stopColor="#17B978" /><stop offset="1" stopColor="#0A7F57" />
        </linearGradient>
      </defs>
      <rect x="64" y="64" width="896" height="896" rx="220" fill="url(#logo-g)" />
      <g fill="none" stroke="#fff" strokeLinecap="round" strokeLinejoin="round">
        <path d="M512 232 C 566 300, 458 358, 512 426 C 558 484, 512 548, 512 628" strokeWidth="80" />
        <path d="M374 502 L 512 640 L 650 502" strokeWidth="80" />
        <path d="M340 784 L 684 784" strokeWidth="72" />
      </g>
    </svg>
  );
}

function queueBadge(queue: Queue) {
  if (queue.state === "running") return <i className="queue-state running" title="Running" />;
  if (queue.state === "armed") return <Clock3 size={12} className="queue-state armed" aria-label="Scheduled" />;
  if (queue.state === "power_pending") return <Timer size={12} className="queue-state pending" aria-label="Finishing" />;
  return null;
}

export function Sidebar({ view, counts, categories, queues, onView, onTool, onNewQueue }: SidebarProps) {
  return (
    <nav className="sidebar" aria-label="Download lists">
      <div className="brand" data-tauri-drag-region>
        <Logo size={24} />
        <span>Namao</span>
      </div>

      <div className="nav-scroll">
        <div className="nav-group">
          <Item active={view === "all"} icon={<Inbox size={15} />} label="All downloads" count={counts.all} onClick={() => onView("all")} />
          <Item active={view === "unfinished"} icon={<CircleDashed size={15} />} label="Unfinished" count={counts.unfinished} onClick={() => onView("unfinished")} />
          <Item active={view === "finished"} icon={<CheckCircle2 size={15} />} label="Finished" count={counts.finished} onClick={() => onView("finished")} />
          <Item active={view === "failed"} icon={<AlertTriangle size={15} />} label="Failed or stopped" count={counts.failed} alert onClick={() => onView("failed")} />
        </div>

        <div className="nav-group">
          <div className="nav-heading">
            <span>Queues</span>
            <button className="nav-add" onClick={onNewQueue} title="New queue" aria-label="New queue"><Plus size={13} /></button>
          </div>
          {queues.map((queue) => (
            <Item key={queue.id} active={view === `queue:${queue.id}`} icon={<ListPlus size={15} />} label={queue.name}
              count={counts[`queue:${queue.id}`]} badge={queueBadge(queue)} onClick={() => onView(`queue:${queue.id}`)} />
          ))}
        </div>

        <div className="nav-group">
          <div className="nav-heading"><span>Categories</span></div>
          {categories.map((category) => (
            <Item key={category} active={view === `cat:${category}`} icon={<FileIcon category={category} size={15} />} label={category}
              count={counts[`cat:${category}`]} onClick={() => onView(`cat:${category}`)} />
          ))}
          <Item active={view === "torrents"} icon={<FileIcon category="" torrent size={15} />} label="Torrents" count={counts.torrents} onClick={() => onView("torrents")} />
          <Item active={view === "media"} icon={<Clapperboard size={15} />} label="Video sites" count={counts.media} onClick={() => onView("media")} />
        </div>

        <div className="nav-group">
          <div className="nav-heading"><span>Tools</span></div>
          <Item active={false} icon={<Clock3 size={15} />} label="Scheduler" onClick={() => onTool("scheduler")} />
          <Item active={false} icon={<Clapperboard size={15} />} label="Video downloader" onClick={() => onTool("media")} />
          <Item active={false} icon={<Globe2 size={15} />} label="Site grabber" onClick={() => onTool("grabber")} />
          <Item active={false} icon={<ListPlus size={15} />} label="Batch download" onClick={() => onTool("batch")} />
          <Item active={false} icon={<Rss size={15} />} label="RSS feeds" onClick={() => onTool("feeds")} />
        </div>
      </div>
    </nav>
  );
}
