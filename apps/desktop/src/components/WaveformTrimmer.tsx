import { CopyCheck, Play, Scissors, Sparkles, Square } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../api";
import { useConverterStore } from "../store";
import { formatTimestampMs, type QueueTrack, type WaveformData } from "../types";
import styles from "./WaveformTrimmer.module.css";

type ZoomWindow = "5s" | "15s" | "full";

export function WaveformTrimmer({ track }: { track: QueueTrack }) {
  const updateTrim = useConverterStore((s) => s.updateTrackTrim);
  const applyTrimToAll = useConverterStore((s) => s.applyTrimSettingsToAll);
  const notify = useConverterStore((s) => s.notify);
  const theme = useConverterStore((s) => s.theme);

  const [zoom, setZoom] = useState<ZoomWindow>("15s");
  const [waveform, setWaveform] = useState<WaveformData | null>(null);
  const [loading, setLoading] = useState(false);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [playheadMs, setPlayheadMs] = useState<number | null>(null);
  const [dragging, setDragging] = useState(false);

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const rafRef = useRef<number | null>(null);
  const previewStartRef = useRef<number>(0);

  const { trim, source } = track;
  const totalMs = Math.max(source.duration_ms, 100);

  const windowEndMs =
    zoom === "5s"
      ? Math.min(5000, totalMs)
      : zoom === "15s"
        ? Math.min(15000, totalMs)
        : totalMs;

  const stopPreview = useCallback(() => {
    if (audioRef.current) {
      audioRef.current.pause();
      audioRef.current = null;
    }
    if (rafRef.current !== null) {
      cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
    setPlaying(false);
    setPlayheadMs(null);
  }, []);

  useEffect(() => {
    return () => stopPreview();
  }, [source.id, stopPreview]);

  // Cargar forma de onda para la pista activa y ventana de zoom
  useEffect(() => {
    let alive = true;
    setLoading(true);
    api
      .analyzeWaveform(
        source,
        0,
        windowEndMs,
        360,
        trim.threshold_db,
        trim.pre_roll_ms,
      )
      .then((wf) => {
        if (!alive) return;
        setWaveform(wf);
        if (trim.enabled && trim.mode === "auto") {
          updateTrim(source.id, {
            start_ms: Math.round(wf.auto_start_ms),
            ...(trim.trim_end ? { end_ms: Math.round(wf.auto_end_ms) } : {}),
          });
        }
      })
      .catch((e) => {
        if (alive) notify("error", `No se pudo analizar la forma de onda: ${String(e)}`);
      })
      .finally(() => {
        if (alive) setLoading(false);
      });

    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source.id, zoom, trim.threshold_db, trim.pre_roll_ms]);

  // Dibujar forma de onda monocroma en alta resolución (Retina / HiDPI)
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !waveform) return;

    const dpr = window.devicePixelRatio || 1;
    const rect = canvas.getBoundingClientRect();
    const w = Math.max(100, Math.floor(rect.width));
    const h = Math.max(80, Math.floor(rect.height));

    if (canvas.width !== w * dpr || canvas.height !== h * dpr) {
      canvas.width = w * dpr;
      canvas.height = h * dpr;
    }

    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    ctx.save();
    ctx.scale(dpr, dpr);
    ctx.clearRect(0, 0, w, h);

    const isDark = theme === "dark";
    const fgStrong = isDark ? "#f3f3f0" : "#0a0a0a";
    const fgMuted = isDark ? "rgba(243,243,240,0.22)" : "rgba(10,10,10,0.22)";
    const cutFill = isDark ? "rgba(255,255,255,0.06)" : "rgba(10,10,10,0.065)";
    const gridColor = isDark ? "rgba(255,255,255,0.08)" : "rgba(10,10,10,0.08)";
    const accent = isDark ? "#b9a6ff" : "#6b4fe0";

    const span = Math.max(waveform.window_end_ms - waveform.window_start_ms, 1);
    const msToX = (ms: number) => ((ms - waveform.window_start_ms) / span) * w;

    const midY = h / 2;

    // Línea central
    ctx.strokeStyle = gridColor;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(0, midY);
    ctx.lineTo(w, midY);
    ctx.stroke();

    // Zona recortada izquierda (silencio inicial eliminado)
    const cutX = Math.max(0, Math.min(w, msToX(trim.start_ms)));
    if (trim.enabled && cutX > 0) {
      ctx.fillStyle = cutFill;
      ctx.fillRect(0, 0, cutX, h);
    }

    // Barras de forma de onda
    const bins = waveform.peaks.length;
    const barStep = w / Math.max(bins, 1);
    const barW = Math.max(1, barStep * 0.72);

    for (let i = 0; i < bins; i++) {
      const x = i * barStep;
      const peak = Math.min(1, Math.max(0.015, waveform.peaks[i] ?? 0));
      // Curva perceptual suave para distinguir silencios y ataques bajos
      const visualH = Math.pow(peak, 0.72) * (h * 0.44);
      const isTrimmedOut = trim.enabled && x < cutX;
      ctx.fillStyle = isTrimmedOut ? fgMuted : fgStrong;
      ctx.fillRect(x, midY - visualH, barW, visualH * 2);
    }

    // Guía visual del umbral automático (dBFS)
    const threshAmp = Math.pow(10, trim.threshold_db / 20);
    const threshH = Math.pow(Math.min(1, threshAmp), 0.72) * (h * 0.44);
    ctx.strokeStyle = isDark ? "rgba(243,243,240,0.22)" : "rgba(10,10,10,0.24)";
    ctx.setLineDash([3, 3]);
    ctx.beginPath();
    ctx.moveTo(0, midY - threshH);
    ctx.lineTo(w, midY - threshH);
    ctx.moveTo(0, midY + threshH);
    ctx.lineTo(w, midY + threshH);
    ctx.stroke();
    ctx.setLineDash([]);

    // Marcador de inicio de recorte
    if (trim.enabled || trim.start_ms > 0) {
      ctx.strokeStyle = trim.enabled ? fgStrong : fgMuted;
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(cutX, 0);
      ctx.lineTo(cutX, h);
      ctx.stroke();

      // Tirador triangular superior
      ctx.fillStyle = trim.enabled ? fgStrong : fgMuted;
      ctx.beginPath();
      ctx.moveTo(cutX - 6, 0);
      ctx.lineTo(cutX + 6, 0);
      ctx.lineTo(cutX, 9);
      ctx.closePath();
      ctx.fill();
    }

    // Cabezal de preescucha en vivo
    if (playheadMs !== null) {
      const px = msToX(playheadMs);
      if (px >= 0 && px <= w) {
        ctx.strokeStyle = accent;
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.moveTo(px, 0);
        ctx.lineTo(px, h);
        ctx.stroke();
      }
    }

    ctx.restore();
  }, [waveform, trim, theme, playheadMs]);

  const updateStartFromClientX = useCallback(
    (clientX: number) => {
      const canvas = canvasRef.current;
      if (!canvas || !waveform) return;
      const rect = canvas.getBoundingClientRect();
      const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
      const ms = Math.round(
        waveform.window_start_ms + ratio * (waveform.window_end_ms - waveform.window_start_ms),
      );
      updateTrim(source.id, {
        enabled: true,
        mode: "manual",
        start_ms: ms,
      });
    },
    [waveform, source.id, updateTrim],
  );

  const handleAutoDetect = () => {
    if (!waveform) return;
    const detected = Math.round(waveform.auto_start_ms);
    updateTrim(source.id, {
      enabled: true,
      mode: "auto",
      start_ms: detected,
      ...(trim.trim_end ? { end_ms: Math.round(waveform.auto_end_ms) } : {}),
    });
    notify("info", `Silencio inicial detectado en ${formatTimestampMs(detected)}`);
  };

  const handleTogglePreview = async () => {
    if (playing) {
      stopPreview();
      return;
    }
    setPreviewLoading(true);
    try {
      const startAt = trim.enabled ? trim.start_ms : 0;
      const b64 = await api.previewAudio(source, startAt, 5000);
      const audio = new Audio(`data:audio/wav;base64,${b64}`);
      audioRef.current = audio;
      previewStartRef.current = startAt;

      audio.onended = () => stopPreview();
      await audio.play();
      setPlaying(true);

      const tick = () => {
        if (!audioRef.current) return;
        setPlayheadMs(previewStartRef.current + audioRef.current.currentTime * 1000);
        rafRef.current = requestAnimationFrame(tick);
      };
      rafRef.current = requestAnimationFrame(tick);
    } catch (e) {
      notify("error", `Error al preescuchar: ${String(e)}`);
    } finally {
      setPreviewLoading(false);
    }
  };

  return (
    <div className={styles.wrap}>
      <div className={styles.rowHeader}>
        <label className={styles.toggle}>
          <input
            type="checkbox"
            checked={trim.enabled}
            onChange={(e) => updateTrim(source.id, { enabled: e.target.checked })}
          />
          <span>Recortar silencio inicial</span>
        </label>

        <div className={styles.segmented}>
          <button
            type="button"
            className={trim.mode === "auto" ? styles.segActive : ""}
            onClick={() => updateTrim(source.id, { enabled: true, mode: "auto" })}
          >
            Automático
          </button>
          <button
            type="button"
            className={trim.mode === "manual" ? styles.segActive : ""}
            onClick={() => updateTrim(source.id, { enabled: true, mode: "manual" })}
          >
            Manual
          </button>
        </div>
      </div>

      {/* Lienzo interactivo de forma de onda */}
      <div className={styles.waveBox}>
        <div className={styles.waveTop}>
          <span className="eyebrow">Forma de onda · arrastra para fijar el inicio</span>
          <div className={styles.zoomBar}>
            {(["5s", "15s", "full"] as ZoomWindow[]).map((z) => (
              <button
                key={z}
                type="button"
                className={`${styles.zoomBtn} ${zoom === z ? styles.zoomOn : ""}`}
                onClick={() => setZoom(z)}
              >
                {z === "5s" ? "5 s" : z === "15s" ? "15 s" : "Completa"}
              </button>
            ))}
          </div>
        </div>

        <div className={styles.canvasWrap}>
          <canvas
            ref={canvasRef}
            className={styles.canvas}
            onPointerDown={(e) => {
              e.currentTarget.setPointerCapture(e.pointerId);
              setDragging(true);
              updateStartFromClientX(e.clientX);
            }}
            onPointerMove={(e) => {
              if (dragging) updateStartFromClientX(e.clientX);
            }}
            onPointerUp={() => setDragging(false)}
          />
          {loading && <div className={styles.loadingOverlay}>Analizando señal…</div>}
        </div>

        <div className={`${styles.ruler} num`}>
          <span>00:00.000</span>
          <span>{formatTimestampMs(windowEndMs / 2)}</span>
          <span>{formatTimestampMs(windowEndMs)}</span>
        </div>
      </div>

      {/* Controles de precisión y preescucha */}
      <div className={styles.actionsBar}>
        <button
          type="button"
          className={styles.actionBtn}
          onClick={() => void handleTogglePreview()}
          disabled={previewLoading}
        >
          {playing ? <Square size={14} /> : <Play size={14} />}
          <span>
            {previewLoading
              ? "Decodificando…"
              : playing
                ? "Detener"
                : "Escuchar desde el corte"}
          </span>
        </button>

        <button
          type="button"
          className={styles.actionBtn}
          onClick={handleAutoDetect}
          disabled={!waveform}
        >
          <Sparkles size={14} />
          <span>Auto-detectar</span>
        </button>
      </div>

      {/* Punto exacto en ms */}
      <div className={styles.fieldGrid}>
        <label className={styles.field}>
          <span className="eyebrow">Inicio del corte (ms)</span>
          <div className={styles.inputWithUnit}>
            <input
              type="number"
              min={0}
              max={Math.floor(totalMs)}
              step={10}
              value={Math.round(trim.start_ms)}
              onChange={(e) =>
                updateTrim(source.id, {
                  enabled: true,
                  mode: "manual",
                  start_ms: Math.max(0, Number(e.target.value) || 0),
                })
              }
              className="num"
            />
            <span className={`${styles.timeBadge} num`}>
              {formatTimestampMs(trim.start_ms)}
            </span>
          </div>
        </label>

        <label className={styles.field}>
          <span className="eyebrow">Margen de seguridad (pre-roll)</span>
          <div className={styles.sliderRow}>
            <input
              type="range"
              min={0}
              max={200}
              step={5}
              value={trim.pre_roll_ms}
              onChange={(e) => updateTrim(source.id, { pre_roll_ms: Number(e.target.value) })}
            />
            <span className="num">{trim.pre_roll_ms} ms</span>
          </div>
        </label>
      </div>

      <label className={styles.field}>
        <div className={styles.labelSpread}>
          <span className="eyebrow">Umbral de detección automática</span>
          <span className="num">{trim.threshold_db} dBFS</span>
        </div>
        <input
          type="range"
          min={-90}
          max={-30}
          step={1}
          value={trim.threshold_db}
          onChange={(e) => updateTrim(source.id, { threshold_db: Number(e.target.value) })}
        />
      </label>

      <div className={styles.footerRow}>
        <label className={styles.subToggle}>
          <input
            type="checkbox"
            checked={trim.trim_end}
            onChange={(e) => updateTrim(source.id, { trim_end: e.target.checked })}
          />
          <span>Recortar también silencio final</span>
        </label>

        <button
          type="button"
          className={styles.ghostBtn}
          onClick={() => {
            applyTrimToAll(trim);
            notify("info", "Configuración de recorte aplicada a todas las pistas");
          }}
        >
          <CopyCheck size={14} />
          <span>Aplicar a todas</span>
        </button>
      </div>

      {waveform && (
        <div className={styles.hintBox}>
          <Scissors size={13} />
          <span className="num">
            Silencio inicial sugerido: {formatTimestampMs(waveform.auto_start_ms)} · Duración
            resultante: {formatTimestampMs(Math.max(0, totalMs - (trim.enabled ? trim.start_ms : 0)))}
          </span>
        </div>
      )}
    </div>
  );
}
