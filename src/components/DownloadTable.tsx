import { ArrowDown, ArrowUp } from "lucide-react";
import { memo, type MouseEvent, type ReactNode } from "react";
import { bytes, shortDate, speed as formatSpeed } from "../format";
import type { Row, SortKey } from "../rows";
import { Current, FileIcon } from "../ui";

export interface TableProps {
  rows: Row[];
  selected: Set<string>;
  sort: { key: SortKey; dir: 1 | -1 };
  /** In a queue's view: each download's position in that queue. */
  queueOrder: Map<string, number> | null;
  onSort: (key: SortKey) => void;
  onSelect: (row: Row, event: MouseEvent) => void;
  onOpen: (row: Row) => void;
  onMenu: (row: Row, x: number, y: number) => void;
  empty: ReactNode;
}

const COLUMNS: { key: SortKey; label: string; className: string }[] = [
  { key: "name", label: "Name", className: "c-name" },
  { key: "size", label: "Size", className: "c-size" },
  { key: "progress", label: "Progress", className: "c-progress" },
  { key: "speed", label: "Speed", className: "c-speed" },
  { key: "eta", label: "Time left", className: "c-eta" },
  { key: "status", label: "Status", className: "c-status" },
  { key: "added", label: "Added", className: "c-added" },
];

function barState(row: Row): "flow" | "still" | "done" | "fail" | "hold" {
  if (row.status === "complete") return "done";
  if (row.status === "active" || row.status === "downloading") return row.speed > 0 || row.kind === "media" ? "flow" : "still";
  if (row.status === "error" || row.status === "removed" || row.status === "cancelled") return "fail";
  if (row.status === "paused" || row.status === "interrupted") return "hold";
  return "still";
}

const SHOWN: (keyof Row)[] = ["name", "size", "done", "progress", "speed", "speedText", "etaText", "status", "statusText", "addedAt", "completedAt", "category", "host", "torrent", "error"];

function sameRow(a: { row: Row; selected: boolean; position: number | null | undefined; onSelect: unknown; onOpen: unknown; onMenu: unknown },
  b: typeof a): boolean {
  return a.selected === b.selected && a.position === b.position && a.onSelect === b.onSelect && a.onOpen === b.onOpen && a.onMenu === b.onMenu
    && a.row.id === b.row.id && SHOWN.every((key) => a.row[key] === b.row[key]);
}

const TableRow = memo(function TableRow({ row, selected, position, onSelect, onOpen, onMenu }: {
  row: Row; selected: boolean; position: number | null | undefined;
  onSelect: TableProps["onSelect"]; onOpen: TableProps["onOpen"]; onMenu: TableProps["onMenu"];
}) {
  const state = barState(row);
  const size = row.size > 0 ? bytes(row.size) : row.done > 0 ? bytes(row.done) : "—";
  const justDone = row.status === "complete" && row.completedAt > 0 && Date.now() / 1000 - row.completedAt < 5;
  return (
    <div role="row" data-row-id={row.id} aria-selected={selected}
      className={`row s-${row.status}${selected ? " selected" : ""}${justDone ? " just-done" : ""}`}
      onMouseDown={(event) => { if (event.button === 0) onSelect(row, event); }}
      onDoubleClick={() => onOpen(row)}
      onContextMenu={(event) => { event.preventDefault(); if (!selected) onSelect(row, event); onMenu(row, event.clientX, event.clientY); }}>
      {position !== undefined && <div role="gridcell" className="c-queue num">{position != null ? position + 1 : ""}</div>}
      <div role="gridcell" className="c-name" title={row.error ? `${row.name}\n${row.error}` : row.name}>
        <FileIcon category={row.category} torrent={row.torrent} />
        <span className="name-text">{row.name}</span>
        {row.host && <span className="name-host">{row.host}</span>}
      </div>
      <div role="gridcell" className="c-size num">{size}</div>
      <div role="gridcell" className="c-progress">
        <Current value={row.progress} state={state} />
        <span className="num pct">{row.status === "complete" ? "" : `${row.progress < 10 && row.progress > 0 ? row.progress.toFixed(1) : Math.floor(row.progress)}%`}</span>
      </div>
      <div role="gridcell" className="c-speed num">{row.speedText || formatSpeed(row.speed)}</div>
      <div role="gridcell" className="c-eta num">{row.etaText}</div>
      <div role="gridcell" className={`c-status st-${row.status}`} title={row.error ?? undefined}>
        <i className="dot" aria-hidden="true" />{row.statusText}
      </div>
      <div role="gridcell" className="c-added num">{shortDate(row.status === "complete" && row.completedAt ? row.completedAt : row.addedAt)}</div>
    </div>
  );
}, sameRow);

export function DownloadTable({ rows, selected, sort, queueOrder, onSort, onSelect, onOpen, onMenu, empty }: TableProps) {
  const queueView = queueOrder !== null;
  return (
    <div className={`table${queueView ? " queue" : ""}`} role="grid" aria-label="Downloads" aria-multiselectable="true" aria-rowcount={rows.length}>
      <div className="thead" role="row">
        {queueView && <div role="columnheader" className="c-queue">#</div>}
        {COLUMNS.map((column) => (
          <button key={column.key} role="columnheader" className={`${column.className}${sort.key === column.key ? " sorted" : ""}`}
            aria-sort={sort.key === column.key ? (sort.dir === 1 ? "ascending" : "descending") : "none"}
            onClick={() => onSort(column.key)} disabled={queueView}>
            {column.label}
            {sort.key === column.key && !queueView && (sort.dir === 1 ? <ArrowUp size={12} /> : <ArrowDown size={12} />)}
          </button>
        ))}
      </div>
      <div className="tbody">
        {rows.length === 0 ? empty : rows.map((row) => (
          <TableRow key={row.id} row={row} selected={selected.has(row.id)} position={queueOrder ? queueOrder.get(row.id) ?? null : undefined}
            onSelect={onSelect} onOpen={onOpen} onMenu={onMenu} />
        ))}
      </div>
    </div>
  );
}
