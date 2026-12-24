import {
  AlertTriangle, CheckCircle2, ChevronDown, CircleDashed, Clock3, Globe2, Inbox, ListPlus, PanelLeftClose, PanelLeftOpen,
  Plus, Rss, Timer,
} from "lucide-react";
import { useState, type ReactNode } from "react";
import type { Queue } from "../api";
import type { View } from "../rows";
import { FileIcon } from "../ui";

export interface SidebarProps {
  view: View;
  counts: Record<string, number>;
  categories: string[];
  queues: Queue[];
  onView: (view: View) => void;
  onTool: (tool: "grabber" | "batch" | "feeds" | "scheduler") => void;
  onNewQueue: () => void;
  narrow: boolean;
  onNarrow: (narrow: boolean) => void;
}

type Section = "queues" | "categories" | "tools";
const CLOSED_KEY = "namao.nav.closed";

function loadClosed(): Section[] {
  try {
    const value = JSON.parse(localStorage.getItem(CLOSED_KEY) ?? "[]");
    return Array.isArray(value) ? value.filter((item): item is Section => typeof item === "string") : [];
  } catch {
    return [];
  }
}

function Item({ active, icon, label, count, onClick, alert, badge }: {
  active: boolean; icon: ReactNode; label: string; count?: number; onClick: () => void; alert?: boolean; badge?: ReactNode;
}) {
  return (
    <button className={`nav-item${active ? " active" : ""}`} onClick={onClick} aria-current={active ? "page" : undefined}
      title={label} aria-label={label}>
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

function Heading({ section, label, open, onToggle, children }: {
  section: Section; label: string; open: boolean; onToggle: (section: Section) => void; children?: ReactNode;
}) {
  return (
    <div className="nav-heading">
      <button className={`nav-toggle${open ? "" : " closed"}`} onClick={() => onToggle(section)} aria-expanded={open}
        title={open ? `Hide ${label.toLowerCase()}` : `Show ${label.toLowerCase()}`}>
        <span>{label}</span>
        <ChevronDown size={12} className="nav-chevron" />
      </button>
      {children}
    </div>
  );
}

export function Sidebar({ view, counts, categories, queues, onView, onTool, onNewQueue, narrow, onNarrow }: SidebarProps) {
  const [closed, setClosed] = useState<Section[]>(loadClosed);
  const toggle = (section: Section) => setClosed((current) => {
    const next = current.includes(section) ? current.filter((item) => item !== section) : [...current, section];
    localStorage.setItem(CLOSED_KEY, JSON.stringify(next));
    return next;
  });
  // In the icon rail every item stays reachable; a closed section still shows the list that is open.
  const shows = (section: Section, active: boolean) => narrow || !closed.includes(section) || active;

  return (
    <nav className={`sidebar${narrow ? " narrow" : ""}`} aria-label="Download lists">
      <div className="brand" data-tauri-drag-region>
        <Logo size={24} />
        <span className="brand-name">Namao</span>
        <button className="nav-collapse" onClick={() => onNarrow(!narrow)}
          title={narrow ? "Show the full sidebar" : "Show icons only"} aria-label={narrow ? "Show the full sidebar" : "Show icons only"}>
          {narrow ? <PanelLeftOpen size={15} /> : <PanelLeftClose size={15} />}
        </button>
      </div>

      <div className="nav-scroll">
        <div className="nav-group">
          <Item active={view === "all"} icon={<Inbox size={15} />} label="All downloads" count={counts.all} onClick={() => onView("all")} />
          <Item active={view === "unfinished"} icon={<CircleDashed size={15} />} label="Unfinished" count={counts.unfinished} onClick={() => onView("unfinished")} />
          <Item active={view === "finished"} icon={<CheckCircle2 size={15} />} label="Finished" count={counts.finished} onClick={() => onView("finished")} />
          <Item active={view === "failed"} icon={<AlertTriangle size={15} />} label="Failed or stopped" count={counts.failed} alert onClick={() => onView("failed")} />
        </div>

        <div className="nav-group">
          <Heading section="queues" label="Queues" open={!closed.includes("queues")} onToggle={toggle}>
            <button className="nav-add" onClick={onNewQueue} title="New queue" aria-label="New queue"><Plus size={13} /></button>
          </Heading>
          {queues.filter((queue) => shows("queues", view === `queue:${queue.id}`)).map((queue) => (
            <Item key={queue.id} active={view === `queue:${queue.id}`} icon={<ListPlus size={15} />} label={queue.name}
              count={counts[`queue:${queue.id}`]} badge={queueBadge(queue)} onClick={() => onView(`queue:${queue.id}`)} />
          ))}
        </div>

        <div className="nav-group">
          <Heading section="categories" label="Categories" open={!closed.includes("categories")} onToggle={toggle} />
          {categories.filter((category) => shows("categories", view === `cat:${category}`)).map((category) => (
            <Item key={category} active={view === `cat:${category}`} icon={<FileIcon category={category} size={15} />} label={category}
              count={counts[`cat:${category}`]} onClick={() => onView(`cat:${category}`)} />
          ))}
          {shows("categories", view === "torrents") && (
            <Item active={view === "torrents"} icon={<FileIcon category="" torrent size={15} />} label="Torrents" count={counts.torrents} onClick={() => onView("torrents")} />
          )}
        </div>

        <div className="nav-group">
          <Heading section="tools" label="Tools" open={!closed.includes("tools")} onToggle={toggle} />
          {shows("tools", false) && (
            <>
              <Item active={false} icon={<Clock3 size={15} />} label="Scheduler" onClick={() => onTool("scheduler")} />
              <Item active={false} icon={<Globe2 size={15} />} label="Site grabber" onClick={() => onTool("grabber")} />
              <Item active={false} icon={<ListPlus size={15} />} label="Batch download" onClick={() => onTool("batch")} />
              <Item active={false} icon={<Rss size={15} />} label="RSS feeds" onClick={() => onTool("feeds")} />
            </>
          )}
        </div>
      </div>
    </nav>
  );
}
