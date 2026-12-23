import { ArrowDown, ArrowUp, CalendarClock, ListPlus, Play, Plus, Square, Trash2, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { api, errorText, type Download, type Queue } from "../api";
import { bytes, fullDate, STATUS_LABEL } from "../format";
import { Field, FileIcon, Modal, Toggle } from "../ui";

const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const AFTER = [
  { value: "none", label: "Do nothing" },
  { value: "quit", label: "Quit Namao" },
  { value: "sleep", label: "Put the computer to sleep" },
  { value: "hibernate", label: "Hibernate the computer" },
  { value: "shutdown", label: "Shut down the computer" },
];

function localInput(unix: number): string {
  const date = new Date(unix * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function fromInput(value: string): number {
  const time = new Date(value).getTime();
  return Number.isFinite(time) ? Math.floor(time / 1000) : 0;
}

function tonight(): number {
  const date = new Date();
  date.setHours(2, 0, 0, 0);
  if (date.getTime() < Date.now() + 60_000) date.setDate(date.getDate() + 1);
  return Math.floor(date.getTime() / 1000);
}

interface Draft {
  name: string; concurrent: number; scheduleEnabled: boolean; start: string; useStop: boolean; stop: string;
  days: number[]; after: string;
}

function draftOf(queue: Queue): Draft {
  const start = queue.startAtUnix > 0 ? queue.startAtUnix : tonight();
  return {
    name: queue.name, concurrent: queue.concurrent, scheduleEnabled: queue.scheduleEnabled,
    start: localInput(start), useStop: queue.stopAtUnix > 0, stop: localInput(queue.stopAtUnix || start + 6 * 3600),
    days: queue.repeatDays, after: queue.afterComplete,
  };
}

export function SchedulerDialog({ queues, downloads, initialId, onClose, onQueues, onToast }: {
  queues: Queue[];
  downloads: Download[];
  initialId?: string;
  onClose: () => void;
  onQueues: (queues: Queue[]) => void;
  onToast: (text: string, tone?: "ok" | "error") => void;
}) {
  const [selectedId, setSelectedId] = useState(initialId && queues.some((q) => q.id === initialId) ? initialId : queues[0]?.id ?? "main");
  const queue = queues.find((item) => item.id === selectedId) ?? queues[0];
  const [draft, setDraft] = useState<Draft>(() => draftOf(queue));
  const [picking, setPicking] = useState(false);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [newName, setNewName] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => { if (queue) { setDraft(draftOf(queue)); setPicking(false); setPicked(new Set()); setError(""); } },
    // Reset the form only when another queue is selected, not on every live update.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [selectedId]);

  const byGid = useMemo(() => new Map(downloads.map((item) => [item.gid, item])), [downloads]);
  const inOther = useMemo(() => new Map(queues.flatMap((q) => q.gids.map((gid) => [gid, q.name] as const))), [queues]);
  const candidates = useMemo(() => downloads
    .filter((item) => item.status !== "complete" && !queue?.gids.includes(item.gid))
    .sort((a, b) => b.addedAt - a.addedAt), [downloads, queue]);

  if (!queue) return null;
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) => setDraft((current) => ({ ...current, [key]: value }));
  const run = async <T,>(task: () => Promise<T>, done?: (value: T) => void) => {
    setError("");
    try { const value = await task(); done?.(value); } catch (err) { setError(errorText(err)); }
  };

  const save = async () => {
    setBusy(true);
    await run(async () => {
      const startAtUnix = fromInput(draft.start);
      const stopAtUnix = draft.scheduleEnabled && draft.useStop ? fromInput(draft.stop) : 0;
      return api.updateQueue({
        id: queue.id, name: draft.name, concurrent: draft.concurrent, scheduleEnabled: draft.scheduleEnabled,
        startAtUnix, stopAtUnix, repeatDays: [...draft.days].sort(), afterComplete: draft.after,
      });
    }, async (saved) => {
      onQueues(await api.listQueues());
      onToast(saved.scheduleEnabled ? `${saved.name} starts ${fullDate(saved.startAtUnix)}` : `${saved.name} saved`);
    });
    setBusy(false);
  };

  const running = queue.state === "running" || queue.state === "power_pending";
  const members = queue.gids.map((gid) => byGid.get(gid)).filter(Boolean) as Download[];

  return (
    <Modal title="Scheduler" onClose={onClose} width={880} className="tall scheduler" footer={<>
      {error && <p className="form-error inline">{error}</p>}
      <span className="spacer" />
      <button onClick={onClose}>Close</button>
      <button className="primary" onClick={save} disabled={busy}>Save</button>
    </>}>
      <div className="scheduler-layout">
        <aside className="queue-list" aria-label="Queues">
          {queues.map((item) => (
            <button key={item.id} className={`queue-pick${item.id === queue.id ? " on" : ""}`} onClick={() => setSelectedId(item.id)}>
              <span className="truncate">{item.name}</span>
              <span className={`queue-dot ${item.state}`} />
              <span className="num muted">{item.gids.length}</span>
            </button>
          ))}
          <form className="queue-new" onSubmit={(event) => {
            event.preventDefault();
            if (!newName.trim()) return;
            void run(() => api.createQueue(newName.trim()), async (created) => {
              setNewName(""); onQueues(await api.listQueues()); setSelectedId(created.id);
            });
          }}>
            <input value={newName} onChange={(event) => setNewName(event.target.value)} placeholder="New queue" maxLength={40} aria-label="New queue name" />
            <button type="submit" className="icon-button" aria-label="Create queue" disabled={!newName.trim()}><Plus size={15} /></button>
          </form>
        </aside>

        <div className="queue-editor">
          <div className="queue-head">
            <input className="queue-name" value={draft.name} onChange={(event) => set("name", event.target.value)} aria-label="Queue name" maxLength={40} />
            <div className="button-row">
              {running
                ? <button onClick={() => run(() => api.stopQueue(queue.id), onQueues)}><Square size={13} />Stop</button>
                : <button onClick={() => run(() => api.startQueue(queue.id), onQueues)} disabled={!queue.gids.length}><Play size={14} />Start now</button>}
              {queue.id !== "main" && (
                <button className="icon-button" data-tip="Delete queue" aria-label="Delete queue"
                  onClick={() => run(() => api.deleteQueue(queue.id), async () => { onQueues(await api.listQueues()); setSelectedId("main"); })}><Trash2 size={15} /></button>
              )}
            </div>
          </div>
          {queue.message && <p className={`form-note${queue.state === "running" ? " good" : ""}`}><CalendarClock size={14} />{queue.message}</p>}

          <section className="queue-section">
            <Toggle checked={draft.scheduleEnabled} onChange={(value) => set("scheduleEnabled", value)}
              label="Start on a schedule" hint="Downloads in this queue wait until the start time, then run in order." />
            {draft.scheduleEnabled && (
              <div className="schedule-grid">
                <Field label="Start at"><input type="datetime-local" value={draft.start} onChange={(event) => set("start", event.target.value)} /></Field>
                <Field label={<span className="inline-toggle"><input type="checkbox" checked={draft.useStop} onChange={(event) => set("useStop", event.target.checked)} />Pause at</span>}>
                  <input type="datetime-local" value={draft.stop} disabled={!draft.useStop} onChange={(event) => set("stop", event.target.value)} />
                </Field>
                <Field label="Repeat" wide hint={draft.days.length ? "Runs at the start time on every selected day." : "Runs once. Pick days to repeat it every week."}>
                  <div className="day-picker" role="group" aria-label="Repeat days">
                    {DAYS.map((day, index) => (
                      <button key={day} type="button" aria-pressed={draft.days.includes(index)} className={draft.days.includes(index) ? "on" : ""}
                        onClick={() => set("days", draft.days.includes(index) ? draft.days.filter((d) => d !== index) : [...draft.days, index])}>{day}</button>
                    ))}
                    <button type="button" className="ghost" onClick={() => set("days", draft.days.length === 7 ? [] : [0, 1, 2, 3, 4, 5, 6])}>
                      {draft.days.length === 7 ? "Once" : "Every day"}
                    </button>
                  </div>
                </Field>
              </div>
            )}
          </section>

          <section className="queue-section schedule-grid">
            <Field label="Download at the same time">
              <div className="stepper">
                <button type="button" onClick={() => set("concurrent", Math.max(1, draft.concurrent - 1))} aria-label="Fewer">−</button>
                <span className="num">{draft.concurrent}</span>
                <button type="button" onClick={() => set("concurrent", Math.min(20, draft.concurrent + 1))} aria-label="More">+</button>
              </div>
            </Field>
            <Field label="When the queue finishes" hint={["sleep", "hibernate", "shutdown"].includes(draft.after) ? "You get 60 seconds to cancel by stopping the queue." : undefined}>
              <select value={draft.after} onChange={(event) => set("after", event.target.value)}>
                {AFTER.map((item) => <option key={item.value} value={item.value}>{item.label}</option>)}
              </select>
            </Field>
          </section>

          <section className="queue-section">
            <div className="list-actions">
              <strong>Downloads in this queue</strong>
              <span className="muted num">{members.length}</span>
              <span className="spacer" />
              <button onClick={() => { setPicking(!picking); setPicked(new Set()); }}>{picking ? <X size={14} /> : <ListPlus size={14} />}{picking ? "Cancel" : "Add downloads"}</button>
            </div>
            {picking ? (
              <div className="pick-list">
                <ul>
                  {candidates.length === 0 && <li className="muted pad">Every unfinished download is already in this queue.</li>}
                  {candidates.map((item) => (
                    <li key={item.gid}>
                      <label>
                        <input type="checkbox" checked={picked.has(item.gid)} onChange={(event) => {
                          const next = new Set(picked);
                          if (event.target.checked) next.add(item.gid); else next.delete(item.gid);
                          setPicked(next);
                        }} />
                        <FileIcon category={item.category} torrent={item.isTorrent} size={14} />
                        <span className="truncate">{item.name}</span>
                        <span className="muted small">{inOther.get(item.gid) ? `in ${inOther.get(item.gid)}` : STATUS_LABEL[item.status] ?? item.status}</span>
                      </label>
                    </li>
                  ))}
                </ul>
                <div className="list-actions end">
                  <button className="primary" disabled={!picked.size}
                    onClick={() => run(() => api.addToQueue(queue.id, [...picked]), (next) => { onQueues(next); setPicking(false); setPicked(new Set()); })}>
                    Add {picked.size || ""} to {queue.name}
                  </button>
                </div>
              </div>
            ) : (
              <ol className="queue-members">
                {members.length === 0 && <li className="muted pad">Empty. Add downloads here, or choose this queue when you add a link with "Download later".</li>}
                {members.map((item, index) => (
                  <li key={item.gid}>
                    <span className="num muted">{index + 1}</span>
                    <FileIcon category={item.category} torrent={item.isTorrent} size={14} />
                    <span className="truncate">{item.name}</span>
                    <span className="num muted">{bytes(item.totalLength)}</span>
                    <span className={`pill st-${item.status}`}>{STATUS_LABEL[item.status] ?? item.status}</span>
                    <span className="row-buttons">
                      <button className="icon-button" aria-label="Move up" disabled={index === 0} onClick={() => run(() => api.moveInQueue(queue.id, item.gid, "up"), onQueues)}><ArrowUp size={13} /></button>
                      <button className="icon-button" aria-label="Move down" disabled={index === members.length - 1} onClick={() => run(() => api.moveInQueue(queue.id, item.gid, "down"), onQueues)}><ArrowDown size={13} /></button>
                      <button className="icon-button" aria-label="Remove from queue" onClick={() => run(() => api.removeFromQueue([item.gid]), onQueues)}><X size={13} /></button>
                    </span>
                  </li>
                ))}
              </ol>
            )}
          </section>
        </div>
      </div>
    </Modal>
  );
}
