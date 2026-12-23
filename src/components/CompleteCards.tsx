import { CheckCircle2, ExternalLink, FolderOpen, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { bytes } from "../format";
import { FileIcon } from "../ui";

export interface CompleteCard {
  id: string;
  kind: "file" | "media";
  /** The download's gid, or the media job's id. */
  target: string;
  name: string;
  size: number;
  category: string;
  torrent: boolean;
  folder: string;
}

const LIFETIME = 12_000;

function Card({ card, onOpen, onFolder, onDismiss }: {
  card: CompleteCard; onOpen: () => void; onFolder: () => void; onDismiss: () => void;
}) {
  const [hover, setHover] = useState(false);
  const left = useRef(LIFETIME);
  const dismiss = useRef(onDismiss);
  dismiss.current = onDismiss;

  useEffect(() => {
    if (hover) return;
    const started = performance.now();
    const timer = window.setTimeout(() => dismiss.current(), left.current);
    return () => { window.clearTimeout(timer); left.current = Math.max(2000, left.current - (performance.now() - started)); };
  }, [hover]);

  return (
    <div className="done-card" role="status" onMouseEnter={() => setHover(true)} onMouseLeave={() => setHover(false)}>
      <div className="done-card-icon"><FileIcon category={card.category} torrent={card.torrent} size={20} /><CheckCircle2 size={14} className="done-check" /></div>
      <div className="done-card-text">
        <strong className="truncate" title={card.name}>{card.name}</strong>
        <span className="muted truncate" title={card.folder}>{card.size > 0 ? `${bytes(card.size)} saved` : "Saved"}{card.folder ? ` in ${card.folder.split(/[\\/]/).filter(Boolean).pop()}` : ""}</span>
      </div>
      <div className="done-card-actions">
        <button className="primary" onClick={onOpen}><ExternalLink size={13} />Open</button>
        <button onClick={onFolder}><FolderOpen size={13} />Folder</button>
      </div>
      <button className="icon-button done-close" aria-label="Dismiss" onClick={onDismiss}><X size={13} /></button>
      {!hover && <i className="done-timer" style={{ animationDuration: `${left.current}ms` }} />}
    </div>
  );
}

export function CompleteCards({ cards, onOpen, onFolder, onDismiss }: {
  cards: CompleteCard[];
  onOpen: (card: CompleteCard) => void;
  onFolder: (card: CompleteCard) => void;
  onDismiss: (id: string) => void;
}) {
  if (!cards.length) return null;
  return (
    <div className="done-cards">
      {cards.map((card) => (
        <Card key={card.id} card={card}
          onOpen={() => { onOpen(card); onDismiss(card.id); }}
          onFolder={() => { onFolder(card); onDismiss(card.id); }}
          onDismiss={() => onDismiss(card.id)} />
      ))}
    </div>
  );
}
