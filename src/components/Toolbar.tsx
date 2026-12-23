import {
  CalendarClock, CirclePause, CirclePlay, Clapperboard, Globe2, ListChecks, ListEnd, ListStart, Pause, Play, Plus, Search,
  Settings2, Square, Trash2,
} from "lucide-react";
import type { ReactNode, RefObject } from "react";

export const MOD = navigator.platform.toLowerCase().includes("mac") ? "⌘" : "Ctrl+";

export interface ToolbarProps {
  canResume: boolean;
  canPause: boolean;
  canStop: boolean;
  canDelete: boolean;
  hasFinished: boolean;
  queueName: string;
  queueRunning: boolean;
  search: string;
  searchRef: RefObject<HTMLInputElement | null>;
  onSearch: (value: string) => void;
  onAdd: () => void;
  onResume: () => void;
  onPause: () => void;
  onStop: () => void;
  onDelete: () => void;
  onClearFinished: () => void;
  onStartAll: () => void;
  onPauseAll: () => void;
  onStartQueue: () => void;
  onStopQueue: () => void;
  onScheduler: () => void;
  onMedia: () => void;
  onGrabber: () => void;
  onSettings: () => void;
}

type Tone = "go" | "hold" | "stop" | "flow" | "info";

function Tool({ icon, tip, onClick, disabled, active, tone }: {
  icon: ReactNode; tip: string; onClick: () => void; disabled?: boolean; active?: boolean; tone?: Tone;
}) {
  return (
    <button className={`tool${tone ? ` t-${tone}` : ""}${active ? " active" : ""}`} onClick={onClick} disabled={disabled} data-tip={tip} aria-label={tip}>
      {icon}
    </button>
  );
}

export function Toolbar(props: ToolbarProps) {
  return (
    <header className="toolbar">
      <button className="add-button primary" onClick={props.onAdd} data-tip={`Add a download (${MOD}N)`}>
        <Plus size={16} strokeWidth={2.4} /><span>Add URL</span>
      </button>
      <div className="tool-group" role="group" aria-label="Selected downloads">
        <Tool icon={<Play size={16} />} tone="go" tip="Resume" onClick={props.onResume} disabled={!props.canResume} />
        <Tool icon={<Pause size={16} />} tone="hold" tip="Pause" onClick={props.onPause} disabled={!props.canPause} />
        <Tool icon={<Square size={14} />} tone="stop" tip="Stop" onClick={props.onStop} disabled={!props.canStop} />
        <Tool icon={<Trash2 size={16} />} tone="stop" tip="Delete" onClick={props.onDelete} disabled={!props.canDelete} />
        <Tool icon={<ListChecks size={16} />} tone="flow" tip="Remove finished from the list" onClick={props.onClearFinished} disabled={!props.hasFinished} />
      </div>
      <div className="tool-group" role="group" aria-label="All downloads">
        <Tool icon={<CirclePlay size={16} />} tone="go" tip="Resume all" onClick={props.onStartAll} />
        <Tool icon={<CirclePause size={16} />} tone="hold" tip="Pause all" onClick={props.onPauseAll} />
      </div>
      <div className="tool-group" role="group" aria-label="Queue">
        <Tool icon={<ListStart size={16} />} tone="go" tip={`Start ${props.queueName}`} onClick={props.onStartQueue} active={props.queueRunning} />
        <Tool icon={<ListEnd size={16} />} tone="stop" tip={`Stop ${props.queueName}`} onClick={props.onStopQueue} disabled={!props.queueRunning} />
        <Tool icon={<CalendarClock size={16} />} tone="flow" tip="Scheduler" onClick={props.onScheduler} />
      </div>
      <div className="tool-group" role="group" aria-label="Tools">
        <Tool icon={<Clapperboard size={16} />} tone="info" tip="Download a video" onClick={props.onMedia} />
        <Tool icon={<Globe2 size={16} />} tone="flow" tip="Site grabber" onClick={props.onGrabber} />
      </div>
      <div className="toolbar-end">
        <label className="search">
          <Search size={14} />
          <input ref={props.searchRef} value={props.search} onChange={(event) => props.onSearch(event.target.value)}
            placeholder="Search" aria-label="Search downloads" spellCheck={false} />
          {!props.search && <kbd>{MOD}F</kbd>}
        </label>
        <Tool icon={<Settings2 size={17} />} tip={`Settings (${MOD},)`} onClick={props.onSettings} />
      </div>
    </header>
  );
}
