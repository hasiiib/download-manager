import { ArrowUp, Gauge } from "lucide-react";
import { useEffect, useRef } from "react";
import type { Stats } from "../api";
import { bytes, duration } from "../format";

const SAMPLES = 90;

function cssVar(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

function splitSpeed(value: number): [string, string] {
  if (value <= 0) return ["0", "B/s"];
  const text = bytes(value);
  const [number, unit] = text.split(" ");
  return [number, `${unit}/s`];
}

/** Live total download speed, drawn as a slowly flowing river. */
export function SpeedRiver({ stats, remaining, limiter, onLimiter }: {
  stats: Stats;
  remaining: number;
  limiter: string | null;
  onLimiter: () => void;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const samples = useRef<number[]>(Array(SAMPLES).fill(0));
  const lastSample = useRef(performance.now());
  const latest = useRef(stats.downloadSpeed);
  latest.current = stats.downloadSpeed;

  useEffect(() => {
    const timer = window.setInterval(() => {
      samples.current.push(latest.current);
      if (samples.current.length > SAMPLES) samples.current.shift();
      lastSample.current = performance.now();
    }, 1000);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    let frame = 0;
    let idleTimer = 0;
    let peak = 1;
    let colors = { flow: "#3b8cff", dim: "rgba(59, 140, 255, 0.35)", at: -Infinity };
    const schedule = (idle: boolean) => {
      if (reduced || document.hidden) return;
      // Nothing is moving: redraw once a second instead of every frame.
      if (idle) idleTimer = window.setTimeout(() => { frame = requestAnimationFrame(draw); }, 1000);
      // About 30 frames a second is smooth for a slow-moving chart and half the work.
      else idleTimer = window.setTimeout(() => { frame = requestAnimationFrame(draw); }, 33);
    };
    const draw = () => {
      const ratio = window.devicePixelRatio || 1;
      const width = canvas.clientWidth, height = canvas.clientHeight;
      if (canvas.width !== Math.round(width * ratio) || canvas.height !== Math.round(height * ratio)) {
        canvas.width = Math.round(width * ratio); canvas.height = Math.round(height * ratio);
      }
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
      ctx.clearRect(0, 0, width, height);
      const values = samples.current;
      const target = Math.max(1, ...values) * 1.15;
      peak += (target - peak) * 0.08;
      const step = width / (SAMPLES - 2);
      const shift = reduced ? 0 : Math.min(1, (performance.now() - lastSample.current) / 1000) * step;
      const y = (value: number) => height - 3 - (value / peak) * (height - 10);
      const now = performance.now();
      if (now - colors.at > 1000) {
        colors = { flow: cssVar("--flow") || colors.flow, dim: cssVar("--flow-dim") || colors.dim, at: now };
      }
      const flow = colors.flow;
      ctx.beginPath();
      values.forEach((value, index) => {
        const x = index * step - shift;
        if (index === 0) { ctx.moveTo(x, y(value)); return; }
        const px = (index - 1) * step - shift;
        const mid = (px + x) / 2;
        ctx.bezierCurveTo(mid, y(values[index - 1]), mid, y(value), x, y(value));
      });
      ctx.strokeStyle = flow;
      ctx.lineWidth = 1.75;
      ctx.stroke();
      ctx.lineTo(width + step, height);
      ctx.lineTo(-step, height);
      ctx.closePath();
      try {
        const fill = ctx.createLinearGradient(0, 0, 0, height);
        fill.addColorStop(0, colors.dim);
        fill.addColorStop(1, "transparent");
        ctx.fillStyle = fill;
      } catch {
        ctx.fillStyle = "transparent";
      }
      ctx.fill();
      schedule(values.every((value) => value === 0) && latest.current === 0 && Math.abs(peak - target) < 0.05);
    };
    draw();
    const onVisible = () => {
      if (document.hidden || reduced) return;
      cancelAnimationFrame(frame); window.clearTimeout(idleTimer);
      frame = requestAnimationFrame(draw);
    };
    const slow = reduced ? window.setInterval(draw, 1000) : 0;
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      cancelAnimationFrame(frame); window.clearTimeout(idleTimer); window.clearInterval(slow);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, []);

  const [value, unit] = splitSpeed(stats.downloadSpeed);
  const busy = stats.active > 0;
  const left = busy && stats.downloadSpeed > 0 && remaining > 0 ? duration(remaining / stats.downloadSpeed) : "";
  return (
    <section className={`river${busy ? " busy" : ""}`} aria-label="Download speed">
      <canvas ref={canvasRef} aria-hidden="true" />
      <div className="river-figure">
        <span className="river-speed num">{value}<small>{unit}</small></span>
        <span className="river-meta">
          {busy
            ? <>{stats.active} downloading{remaining > 0 && <>, {bytes(remaining)} left</>}{left && <>, about {left}</>}</>
            : "Nothing downloading right now"}
        </span>
      </div>
      <div className="river-side">
        {stats.uploadSpeed > 0 && <span className="num"><ArrowUp size={12} />{bytes(stats.uploadSpeed)}/s</span>}
        <button className={`river-limiter${limiter ? " on" : ""}`} onClick={onLimiter}
          title={limiter ? "Speed limit is on. Click to turn it off." : "Turn on the speed limit"}>
          <Gauge size={13} />{limiter ? `Limited to ${limiter}` : "No speed limit"}
        </button>
      </div>
    </section>
  );
}
