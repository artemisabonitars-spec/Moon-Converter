import { FolderOpen, Radio, X } from "lucide-react";
import { api } from "../api";
import { useConverterStore } from "../store";
import type { DsdRate, FilterPhase, ModulatorType, OutputFormat, QueueTrack } from "../types";
import styles from "./DspSettings.module.css";

const DSD_RATES: { value: DsdRate; label: string; sub: string }[] = [
  { value: "direct", label: "Directo", sub: "Sin pérdida" },
  { value: "dsd64", label: "DSD64", sub: "2.8 MHz" },
  { value: "dsd128", label: "DSD128", sub: "5.6 MHz" },
  { value: "dsd256", label: "DSD256", sub: "11.2 MHz" },
  { value: "dsd512", label: "DSD512", sub: "22.5 MHz" },
];

export function DspSettings({ activeTrack }: { activeTrack: QueueTrack | null }) {
  const config = useConverterStore((s) => s.config);
  const updateConfig = useConverterStore((s) => s.updateConfig);

  const pickDir = async () => {
    const dir = await api.pickOutputFolder();
    if (dir) updateConfig({ output_dir: dir });
  };

  const isDsdOutput = config.output_format === "dsf" || config.output_format === "dff";

  // Resumen en vivo de la ruta de señal (inspirado en Moon Player)
  const signalSummary = (() => {
    if (!activeTrack) return "Añade pistas para ver la ruta de señal exacta.";
    const src = activeTrack.source;
    const srcIsDsd = src.format === "dsf" || src.format === "dff" || src.format === "sacdiso";
    const outLabel = config.output_format.toUpperCase();

    if (srcIsDsd && isDsdOutput && config.dsd_rate === "direct") {
      return `${src.format_badge} → Transferencia directa 1-bit sin pérdida → ${outLabel}`;
    }
    if (config.output_format === "wav") {
      return `${src.format_badge} → DSP 64-bit → WAV ${config.pcm_bit_depth} bit / ${(
        config.pcm_sample_rate / 1000
      ).toFixed(1)} kHz`;
    }
    const rateLabel = config.dsd_rate === "direct" ? "DSD64" : config.dsd_rate.toUpperCase();
    const phaseLabel = config.filter_phase === "linear" ? "Fase lineal" : "Fase mínima";
    const modLabel =
      config.modulator === "clans5th"
        ? "SDM 5.º CLANS"
        : config.modulator === "crfb7th"
          ? "SDM 7.º CRFB"
          : "SDM 3.º rápido";
    return `${src.format_badge} → Filtro 64-bit (${phaseLabel}) → ${modLabel} → ${outLabel} ${rateLabel}`;
  })();

  return (
    <div className={styles.wrap}>
      {/* Ruta de señal */}
      <div className={styles.signalCard}>
        <div className={styles.signalHeader}>
          <Radio size={13} />
          <span className="eyebrow">Ruta de señal</span>
        </div>
        <p className={`${styles.signalText} num`}>{signalSummary}</p>
      </div>

      {/* Formato de salida */}
      <section className={styles.group}>
        <span className="eyebrow">Formato de salida</span>
        <div className={styles.grid3}>
          {(
            [
              { id: "dsf", label: "DSF", desc: "Sony DSD + ID3v2" },
              { id: "dff", label: "DFF", desc: "Philips DSDIFF" },
              { id: "wav", label: "WAV", desc: "PCM sin compresión" },
            ] as { id: OutputFormat; label: string; desc: string }[]
          ).map((f) => (
            <button
              key={f.id}
              type="button"
              className={`${styles.cardBtn} ${config.output_format === f.id ? styles.cardOn : ""}`}
              onClick={() => updateConfig({ output_format: f.id })}
            >
              <strong>{f.label}</strong>
              <span>{f.desc}</span>
            </button>
          ))}
        </div>
      </section>

      {isDsdOutput ? (
        <>
          <section className={styles.group}>
            <span className="eyebrow">Frecuencia DSD objetivo</span>
            <div className={styles.rateRow}>
              {DSD_RATES.map((r) => (
                <button
                  key={r.value}
                  type="button"
                  className={`${styles.rateBtn} ${config.dsd_rate === r.value ? styles.cardOn : ""}`}
                  onClick={() => updateConfig({ dsd_rate: r.value })}
                >
                  <strong>{r.label}</strong>
                  <span className="num">{r.sub}</span>
                </button>
              ))}
            </div>
          </section>

          <section className={styles.group}>
            <span className="eyebrow">Filtro de sobremuestreo (64-bit)</span>
            <div className={styles.grid2}>
              {(
                [
                  {
                    id: "linear",
                    label: "Fase lineal",
                    desc: "Sin distorsión de fase · simétrico",
                  },
                  {
                    id: "minimum",
                    label: "Fase mínima",
                    desc: "Sin pre-ringing · transitorios rápidos",
                  },
                ] as { id: FilterPhase; label: string; desc: string }[]
              ).map((p) => (
                <button
                  key={p.id}
                  type="button"
                  className={`${styles.cardBtn} ${config.filter_phase === p.id ? styles.cardOn : ""}`}
                  onClick={() => updateConfig({ filter_phase: p.id })}
                >
                  <strong>{p.label}</strong>
                  <span>{p.desc}</span>
                </button>
              ))}
            </div>
          </section>

          <section className={styles.group}>
            <span className="eyebrow">Modulador Sigma-Delta (PCM → DSD)</span>
            <div className={styles.grid3}>
              {(
                [
                  { id: "clans5th", label: "5.º CLANS", desc: "114 dB SNR · Maestro" },
                  { id: "crfb7th", label: "7.º CRFB", desc: "126 dB SNR · Ultra" },
                  { id: "fast3rd", label: "3.º Rápido", desc: "89 dB SNR · Veloz" },
                ] as { id: ModulatorType; label: string; desc: string }[]
              ).map((m) => (
                <button
                  key={m.id}
                  type="button"
                  className={`${styles.cardBtn} ${config.modulator === m.id ? styles.cardOn : ""}`}
                  onClick={() => updateConfig({ modulator: m.id })}
                >
                  <strong>{m.label}</strong>
                  <span>{m.desc}</span>
                </button>
              ))}
            </div>
          </section>

          <section className={styles.group}>
            <div className={styles.labelSpread}>
              <span className="eyebrow">Nivel 0 dB SACD (headroom SDM)</span>
              <span className="num">{config.gain_db.toFixed(1)} dB</span>
            </div>
            <div className={styles.grid3}>
              {[
                { val: -6.0, label: "-6.0 dB", desc: "Estándar SACD (50%)" },
                { val: -3.0, label: "-3.0 dB", desc: "Más volumen" },
                { val: 0.0, label: "0.0 dB", desc: "Nivel directo" },
              ].map((g) => (
                <button
                  key={g.val}
                  type="button"
                  className={`${styles.cardBtn} ${Math.abs(config.gain_db - g.val) < 0.05 ? styles.cardOn : ""}`}
                  onClick={() => updateConfig({ gain_db: g.val })}
                >
                  <strong className="num">{g.label}</strong>
                  <span>{g.desc}</span>
                </button>
              ))}
            </div>
            <label className={styles.checkRow}>
              <input
                type="checkbox"
                checked={config.dc_blocker}
                onChange={(e) => updateConfig({ dc_blocker: e.target.checked })}
              />
              <span>Filtro de bloqueo DC (5 Hz) antes de modular</span>
            </label>
          </section>
        </>
      ) : (
        <section className={styles.group}>
          <span className="eyebrow">Parámetros PCM WAV</span>
          <div className={styles.grid2}>
            <label className={styles.selectField}>
              <span className="eyebrow">Frecuencia</span>
              <select
                value={config.pcm_sample_rate}
                onChange={(e) => updateConfig({ pcm_sample_rate: Number(e.target.value) })}
              >
                <option value={44100}>44.1 kHz</option>
                <option value={48000}>48.0 kHz</option>
                <option value={88200}>88.2 kHz</option>
                <option value={96000}>96.0 kHz</option>
                <option value={176400}>176.4 kHz</option>
                <option value={192000}>192.0 kHz</option>
              </select>
            </label>
            <label className={styles.selectField}>
              <span className="eyebrow">Profundidad</span>
              <select
                value={config.pcm_bit_depth}
                onChange={(e) => updateConfig({ pcm_bit_depth: Number(e.target.value) })}
              >
                <option value={16}>16 bit PCM</option>
                <option value={24}>24 bit PCM</option>
                <option value={32}>32 bit Float</option>
              </select>
            </label>
          </div>
        </section>
      )}

      {/* Carpeta de salida */}
      <section className={styles.group}>
        <span className="eyebrow">Destino</span>
        <div className={styles.folderRow}>
          <button type="button" className={styles.folderBtn} onClick={() => void pickDir()}>
            <FolderOpen size={14} />
            <span className={styles.folderPath}>
              {config.output_dir ?? "Junto al archivo original"}
            </span>
          </button>
          {config.output_dir && (
            <button
              type="button"
              className={styles.clearDir}
              title="Usar carpeta del archivo original"
              onClick={() => updateConfig({ output_dir: null })}
            >
              <X size={14} />
            </button>
          )}
        </div>
        <label className={styles.checkRow}>
          <input
            type="checkbox"
            checked={config.create_album_subfolder}
            onChange={(e) => updateConfig({ create_album_subfolder: e.target.checked })}
          />
          <span>Crear subcarpeta con el nombre del álbum al extraer SACD ISO</span>
        </label>
      </section>
    </div>
  );
}
